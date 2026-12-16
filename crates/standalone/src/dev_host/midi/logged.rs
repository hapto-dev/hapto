//! A format's render, with the MIDI-CI tab's SysEx put in first and each
//! MIDI message in and out logged. For a plugin that replies to MIDI-CI
//! in-band, its MIDI-CI and the channel messages of its MIDI Message Report
//! go to the tab, and the rest of its MIDI to the devices.

use std::sync::atomic::Ordering;

use hapto_host::standalone::StandaloneBlock;
use hapto_host::{Event, MAX_EVENTS};
use hapto_midi_devices::{Direction, Instant};

use super::{INJECT_ROOM, Injection, MIDI_CI_EVENTS, MidiLog};
use crate::block::Render;
use crate::keyboard::first_group_sysex;
use crate::ring::Entry;

/// A format's render, with the MIDI-CI tab's SysEx put in first and each
/// MIDI message in and out logged.
pub(super) struct Logged {
    inner: Box<dyn Render>,
    log: MidiLog,
    injection: Injection,
    /// The tab's packets followed by the block's own, with capacity for both
    /// from the start, so a block allocates nothing.
    merged: Vec<Event>,
    /// Whether the plugin replies to MIDI-CI in-band, so its MIDI-CI goes to
    /// the tab and not to the devices.
    in_band: bool,
    /// What the plugin sent, without its MIDI-CI, for the devices, with
    /// capacity for a block's packets out from the start.
    outgoing: Vec<Event>,
    /// Whether a device's SysEx on the first group is under way at the end
    /// of the last block, so the tab's packets wait.
    device_sysex: bool,
    /// Whether the plugin's MIDI-CI on the first group is under way, so its
    /// packets stay off the devices.
    plugin_ci: bool,
    /// Whether the plugin's MIDI Message Report is under way, from its
    /// beginning to its end, so its channel messages go to the tab and stay
    /// off the devices. The engine sends a report whole in one block, so
    /// this goes back to false when the block's packets have been sent.
    plugin_report: bool,
    rate: f64,
    /// When the next block starts.
    start: Instant,
}

impl Logged {
    /// Returns `inner`, logged in `log`, with `injection`'s packets put in
    /// first, for a plugin that replies to MIDI-CI in-band or not, at
    /// `rate`. Allocates.
    pub(super) fn new(
        inner: Box<dyn Render>,
        log: &MidiLog,
        injection: &Injection,
        in_band: bool,
        rate: f64,
    ) -> Logged {
        Logged {
            inner,
            log: log.clone(),
            injection: injection.clone(),
            merged: Vec::with_capacity(INJECT_ROOM + MAX_EVENTS),
            in_band,
            outgoing: Vec::with_capacity(MAX_EVENTS + MIDI_CI_EVENTS),
            device_sysex: false,
            plugin_ci: false,
            plugin_report: false,
            rate,
            start: Instant::now(),
        }
    }
}

impl Render for Logged {
    fn starts_at(&mut self, start: Instant) {
        self.start = start;
    }

    fn render(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        let Logged {
            inner,
            log,
            injection,
            merged,
            in_band,
            outgoing,
            device_sysex,
            plugin_ci,
            plugin_report,
            rate,
            start,
        } = self;
        let (rate, start) = (*rate, *start);
        // The tab's packets wait while a device's SysEx on the first group is
        // under way, which they would cut, and while the block has no room
        // for them beside the devices' MIDI.
        let waiting = injection.ring.waiting();
        let room = MAX_EVENTS.saturating_sub(block.midi.len());
        let own = block.midi;
        let block = if waiting > 0 && !*device_sysex && waiting <= room {
            merged.clear();
            while let Some(entry) = injection.ring.pop() {
                merged.push(Event::new(0, entry.words));
            }
            merged.extend(own.iter().copied());
            let frames = block.frames;
            block.with_midi(frames, merged)
        } else {
            block
        };
        *device_sysex = first_group_sysex(*device_sysex, own);
        let incoming = block.midi;
        let mut next = 0;
        let mut see_incoming_up_to = |frame: u32| {
            while let Some(event) = incoming.get(next).filter(|event| event.offset <= frame) {
                log.see(Direction::Input, start, rate, event);
                next += 1;
            }
        };
        inner.render(block, &mut |events| {
            outgoing.clear();
            for event in events {
                // What went in at or before this message's frame goes first,
                // so the log keeps the block's order.
                see_incoming_up_to(event.offset);
                log.see(Direction::Output, start, rate, event);
                if !*in_band {
                    continue;
                }
                let Some(packet) = event.sysex7().filter(|_| event.group() == 0) else {
                    if *plugin_report {
                        to_tab(injection, event);
                        continue;
                    }
                    let cuts = event.group() == 0
                        && event.message_type().has_group()
                        && !event.is_real_time();
                    *plugin_ci &= !cuts;
                    outgoing.push(*event);
                    continue;
                };
                to_tab(injection, event);
                if packet.form.begins() {
                    *plugin_ci = matches!(packet.data(), [0x7E, _, 0x0D, ..]);
                    // A Reply to MIDI Message Report begins a report, and
                    // its end or a NAK ends it.
                    match packet.data() {
                        [0x7E, _, 0x0D, 0x43, ..] => *plugin_report = true,
                        [0x7E, _, 0x0D, 0x44 | 0x7F, ..] => *plugin_report = false,
                        _ => {}
                    }
                }
                if !*plugin_ci {
                    outgoing.push(*event);
                }
                if packet.form.ends() {
                    *plugin_ci = false;
                }
            }
            sent(if *in_band { outgoing } else { events });
            // A beginning with no end, which the processor's own SysEx
            // could send, keeps no later block's messages off the devices.
            *plugin_report = false;
        });
        see_incoming_up_to(u32::MAX);
        // After the log, so a block that counts has logged what it sent.
        injection.blocks.fetch_add(1, Ordering::Release);
    }
}

/// Puts a packet that the plugin sent in the MIDI-CI tab's ring, or counts
/// it as missed when the ring is full. Thread: audio.
fn to_tab(injection: &Injection, event: &Event) {
    let entry = Entry {
        at: 0,
        frame: event.offset,
        incoming: false,
        words: event.words,
    };
    if !injection.replies.push(entry) {
        injection.missed.fetch_add(1, Ordering::Relaxed);
    }
}
