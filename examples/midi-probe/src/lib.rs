//! The MIDI probe, which makes a host's MIDI audible and sends it back out,
//! for checking MIDI through a real host by hand.
//!
//! Each note plays a sine at its pitch.
//!
//! - Its level follows its velocity and its volume (controller 7). The
//!   volume is the note's own where MIDI 2.0 or a VST3 host sets one, and
//!   otherwise the channel's.
//! - Its pressure adds the octave above, and its pan places it.
//! - Its modulation (controller 1) adds vibrato, up to half a semitone either
//!   way. The modulation is the note's own where MIDI 2.0 or a VST3 host sets
//!   one, and otherwise the channel's. The probe declares it as a per-note
//!   controller, so a VST3 host lists it as a note expression. VST3's own
//!   vibrato expression doesn't move it.
//! - Its pitch follows the note's own bend, MIDI 2.0's per-note pitch, a
//!   VST3 host's tuning expression, and the channel's pitch bend, scaled by
//!   the channel's bend range (two semitones until a host sets another).
//! - A note's own message that names no note moves every note on its key,
//!   as a keyboard's poly aftertouch does.
//! - Its one parameter picks which of two sets of orchestral articulations
//!   it plays on every channel, so a check by hand can watch a host read
//!   them again when they change. Cubase 16.0.10 does so only for a new
//!   track or a reopened project.
//! - It offers MIDI-CI's Orchestral Articulation Profile on channel 1, on
//!   until an initiator turns it off, under the identity that its manifest's
//!   `midi-ci` key names. So a VST3 host reads the articulations on channel
//!   1 of the first event bus alone, with a note expression for the note-on
//!   attribute type of each classification that the set plays, while the
//!   profile is on. Through the C interface, with a caller that sets
//!   `HAPTO_MIDI_CI`, the engine replies to MIDI-CI for it, so a MIDI-CI
//!   initiator can discover it and turn the profile off and on. The probe
//!   offers the profile to exercise MIDI-CI and plays none of it, so it
//!   writes no details beyond the engine's reply to target `0x00`, and
//!   offers no Default Control Change Mapping Profile, which the profile asks
//!   a device to support beside it.
//! - It reports the control changes that it read on the first group and the
//!   notes held in a MIDI Message Report, so an initiator such as the dev
//!   host's MIDI-CI tab can ask for them. It reports what it read in either
//!   kind of report, because it keeps no defaults of its own. Of the mode
//!   messages, it keeps only the last of Omni Off and Omni On and the last
//!   of Mono On and Poly On, so it reports the current mode alone.
//! - The sustain pedal holds released notes, and all notes off and all sound
//!   off end the channel's notes.
//!
//! Every packet goes back out at its frame as it came, through
//! `MidiOut::thru`, so a host's MIDI monitor, or a track that records the
//! probe, shows what reached the plugin.
//!
//! - With the `vst3` feature, on by default, its `cdylib` is a VST3 module
//!   through Hapto's exporter.
//! - With the `au` feature, also on by default, its `cdylib` is an Audio Unit
//!   on macOS as well.
//! - With only `cabi`, it exports the C interface that the JUCE adapter
//!   builds on.
//! - With `standalone`, it is an app of its own, which plays the computer's
//!   MIDI inputs.

#[cfg(feature = "vst3")]
hapto_host::export_vst3!(MidiProbe);
#[cfg(feature = "au")]
hapto_host::export_au!(MidiProbe);
#[cfg(feature = "cabi")]
hapto_host::export_cabi!(MidiProbe);

use std::f32::consts::TAU;

use hapto_host::ci::profiles::orchestral;
use hapto_host::ci::{Identity, Offer, ProfileChange, ReportKinds};
use hapto_host::layout::StereoOut;
use hapto_host::midi::controller::{MOD_WHEEL, VOLUME, number};
use hapto_host::midi::{
    Articulations, Channel, Classification, Expression, Group, Message, NoteOff, NoteOn, Poly,
    Voice, VoiceAudio,
};
use hapto_host::{
    Block, ListedController, MidiReport, NoteController, Parts, Plugin, PluginInfo, ProcessSetup,
    Processor, Status,
};
use hapto_params::{Choice, Choices, Params};

/// How many notes sound at once.
const VOICES: usize = 16;
/// How long a note takes to reach its level, in seconds.
const ATTACK: f32 = 0.005;
/// How long a released note takes to fall 60 dB, in seconds.
const RELEASE: f32 = 0.2;
/// The level at which a released note stops, 60 dB down.
const SILENT: f32 = 1e-3;
/// The level of a note at velocity 1 and full volume.
const LEVEL: f32 = 0.25;
/// How fast the vibrato swings, in hertz.
const VIBRATO_RATE: f32 = 5.5;
/// How far the vibrato swings either way at full modulation, in semitones.
const VIBRATO_DEPTH: f32 = 0.5;

/// One set of articulations that the probe plays, sustains in two
/// variations and a spiccato.
const STRINGS: Articulations =
    Articulations::NONE
        .with(Classification::CORE, 0x0, 2)
        .with(Classification::SHORTS, 0x5, 1);
/// The other set of articulations that the probe plays, sustains, a
/// marcato, gestures in two variations and a library's own sound.
const BRASS: Articulations = Articulations::NONE
    .with(Classification::CORE, 0x0, 1)
    .with(Classification::CORE, 0x6, 1)
    .with(Classification::GESTURES, 0x4, 2)
    .with(Classification::custom(1), 0x0, 1);

/// Which set of articulations the probe plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choices)]
enum Set {
    /// [`STRINGS`].
    Strings,
    /// [`BRASS`].
    Brass,
}

/// The probe's one parameter.
#[derive(Debug, Clone, Params)]
pub struct ProbeParams {
    #[param("articulations", "Articulations", Set::Strings)]
    articulations: Choice<Set>,
}

/// The main-thread half of the plugin, which holds its parameter and whether
/// its profile is on.
#[derive(Debug)]
pub struct MidiProbe {
    params: ProbeParams,
    orchestral: bool,
}

impl Plugin for MidiProbe {
    const INFO: PluginInfo = hapto_host::manifest_info! {
        midi_input: true,
        midi_output: true,
        note_controllers: &[NoteController::registered(number::MOD_WHEEL)],
    };

    const MIDI_CI: Option<Identity> = hapto_host::midi_ci!();

    const MIDI_REPORT: ReportKinds = ReportKinds::CONTROL_CHANGE.union(ReportKinds::NOTES);

    // The two control changes that the voices read, which MIDI-CI's
    // controller lists name for a DAW.
    const CONTROLLERS: &'static [ListedController] = &[
        ListedController::control_change(number::MOD_WHEEL, "Vibrato").with_priority(1),
        ListedController::control_change(number::VOLUME, "Volume")
            .with_default(100.0 / 127.0)
            .with_priority(2),
    ];

    type Params = ProbeParams;

    type Processor = Probe;

    fn new(params: ProbeParams, _parts: Parts) -> Self {
        MidiProbe {
            params,
            orchestral: true,
        }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Probe {
        let sample_rate = setup.sample_rate as f32;
        Probe {
            voices: Poly::new(VOICES, || Tone::new(sample_rate)),
            controls: Box::new([[None; 128]; 16]),
        }
    }

    fn articulations(&self, _group: Group, _channel: Channel) -> Articulations {
        match self.params.articulations.get() {
            Set::Strings => STRINGS,
            Set::Brass => BRASS,
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(orchestral::ID, 0, 0, self.orchestral));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.orchestral = change.on;
    }
}

/// The audio-thread half, which plays sixteen sines from the block's MIDI
/// and sends that MIDI back out.
#[derive(Debug)]
pub struct Probe {
    voices: Poly<Tone>,
    /// The last value of each control change on each channel of the first
    /// group, for the report.
    controls: Box<[[Option<f32>; 128]; 16]>,
}

impl Processor for Probe {
    type Layout = StereoOut;

    fn process(&mut self, block: Block<'_, StereoOut>) -> Status {
        for (_, message) in block.midi {
            if let Message::Control {
                group: Group::FIRST,
                channel,
                controller,
                value,
            } = message
                && let Some(controls) = self.controls.get_mut(usize::from(channel.wire()))
            {
                if let Some(slot) = controls.get_mut(usize::from(controller)) {
                    *slot = Some(value);
                }
                // Omni Off (124) and Omni On (125) end each other, and so
                // do Mono On (126) and Poly On (127), so the other of the
                // pair is no longer the channel's mode.
                if (124..=127).contains(&controller)
                    && let Some(other) = controls.get_mut(usize::from(controller ^ 1))
                {
                    *other = None;
                }
            }
        }
        // Every packet goes back out at its frame, as it came.
        let mut midi_out = block.midi_out;
        midi_out.thru(block.midi);
        self.voices.play(block.audio, block.midi)
    }

    fn reset(&mut self) {
        // A note or pedal held when the host stopped processing doesn't
        // sound on when it starts again.
        self.voices.reset();
    }

    fn report(&self, report: &mut MidiReport<'_>) {
        let group = Group::FIRST;
        for (number, controls) in (1..).zip(self.controls.iter()) {
            let channel = Channel::number(number);
            if !report.covers(group, channel) {
                continue;
            }
            for (controller, value) in (0..).zip(controls) {
                if let Some(value) = *value {
                    report.send(Message::Control {
                        group,
                        channel,
                        controller,
                        value,
                    });
                }
            }
        }
        for note in self.voices.tracker().held() {
            report.send(*note.on);
        }
    }
}

/// One sine and its envelope.
#[derive(Debug)]
pub struct Tone {
    sample_rate: f32,
    /// What a held note's level gains each frame until it reaches 1.
    attack: f32,
    /// What a released note's level is multiplied by each frame.
    fade: f32,
    velocity: f32,
    /// Its envelope's level, from 0 to 1.
    level: f32,
    released: bool,
    phase: f32,
    /// Where the vibrato is in its swing, from 0 to 1.
    vibrato: f32,
}

impl Tone {
    fn new(sample_rate: f32) -> Self {
        Tone {
            sample_rate,
            attack: 1.0 / (ATTACK * sample_rate).max(1.0),
            fade: (SILENT.ln() / (RELEASE * sample_rate).max(1.0)).exp(),
            velocity: 0.0,
            level: 0.0,
            released: true,
            phase: 0.0,
            vibrato: 0.0,
        }
    }
}

impl Voice for Tone {
    fn start(&mut self, note: &NoteOn) {
        (self.velocity, self.level, self.released) = (note.velocity, 0.0, false);
        (self.phase, self.vibrato) = (0.0, 0.0);
    }

    fn release(&mut self, _: &NoteOff) {
        self.released = true;
    }

    fn render(&mut self, expression: &Expression<'_>, out: &mut VoiceAudio<'_>) {
        let step = expression.pitch.hz() / self.sample_rate;
        let gain = LEVEL * self.velocity * expression.get(VOLUME);
        let octave = 0.5 * expression.pressure;
        let depth = VIBRATO_DEPTH * expression.get(MOD_WHEEL);
        let swing = VIBRATO_RATE / self.sample_rate;
        for frame in out.frames_mut() {
            if self.released {
                self.level *= self.fade;
                // Silent from the frame where it fades out, so the sound
                // doesn't depend on the block size.
                if self.level < SILENT {
                    self.level = 0.0;
                }
            } else {
                self.level = (self.level + self.attack).min(1.0);
            }
            let angle = self.phase * TAU;
            frame.add((angle.sin() + octave * (2.0 * angle).sin()) * gain * self.level);
            let bend = (depth * (self.vibrato * TAU).sin() / 12.0).exp2();
            self.phase = (self.phase + step * bend).fract();
            self.vibrato = (self.vibrato + swing).fract();
        }
    }

    fn is_done(&self) -> bool {
        self.released && self.level == 0.0
    }
}
