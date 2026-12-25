//! The audio-thread path of hapto-params does not allocate: the host write,
//! the learned write, the reads around them, the group check, the drain of
//! what the host hears and the writes of a live value. Off that thread,
//! neither does a plain value's second gesture outside undo.

#![cfg_attr(hapto_rtsan, feature(sanitize))]

hapto_testkit::install_alloc_gate!();

use hapto_params::{
    Bool, Changes, Choice, Choices, Float, HostEvent, HostEventDrain, Kind, Labels, LiveValue,
    ParamDecl, ParamSet, ParamSetBuilder, Range, Value,
};
use hapto_testkit::alloc::assert_no_allocations;

const LABELS: [&str; 4] = ["a", "b", "c", "d"];

#[test]
fn host_and_learned_writes_do_not_allocate() {
    let mut builder = ParamSetBuilder::new();
    let kinds = [
        Kind::continuous(20.0, 20_000.0, 0.0, Some(1_000.0)),
        Kind::continuous(0.0, 10.0, 3.0, None),
        Kind::Bool,
        Kind::choice(&LABELS),
    ];
    let keys = ["freq", "steps", "on", "mode"];
    for (key, kind) in keys.into_iter().zip(kinds) {
        builder
            .add(ParamDecl::new(key, key, kind, 0.0))
            .expect("valid");
    }
    let set = builder.build();
    let audio = set.audio();
    let ids: Vec<_> = set.ids().collect();
    // 0.95 on the 0..10 range in steps of 3 lies past its last lattice
    // point, 9, so it snaps to the end.
    let inputs = [
        0.0,
        0.25,
        0.5,
        0.95,
        1.0,
        -3.0,
        7.0,
        f64::NAN,
        f64::INFINITY,
    ];

    assert_no_allocations("host and learned writes over every kind", || {
        let mut sum = 0.0_f64;
        for _ in 0..64 {
            for &id in &ids {
                for &normalized in &inputs {
                    audio.host_write(id, normalized);
                    audio.learned_write(id, normalized);
                    sum += f64::from(audio.value(id)) + set.normalized(id);
                    sum += set.changes(id) as f64;
                }
            }
        }
        std::hint::black_box(sum);
    });
}

#[derive(Debug, Clone, Copy)]
struct Letter(usize);

impl Choices for Letter {
    const LABELS: Labels = Labels::new(&LABELS);

    fn from_index(index: usize) -> Self {
        Letter(index.min(LABELS.len() - 1))
    }

    fn index(self) -> usize {
        self.0
    }
}

/// A number of voices, whose labels a function writes.
#[derive(Debug, Clone, Copy)]
struct Voices(usize);

impl Choices for Voices {
    const LABELS: Labels = Labels::from_fn(8, |index| format!("{} voices", index + 1));

    fn from_index(index: usize) -> Self {
        Voices(index.min(7))
    }

    fn index(self) -> usize {
        self.0
    }
}

#[test]
fn typed_reads_and_the_group_check_do_not_allocate() {
    let set = ParamSet::from_decls([
        ParamDecl::new(
            "freq",
            "freq",
            Kind::continuous(20.0, 20_000.0, 0.0, None),
            20.0,
        ),
        ParamDecl::new("on", "on", Kind::Bool, 0.0),
        ParamDecl::new("mode", "mode", Kind::choice(&LABELS), 0.0),
        ParamDecl::new("voices", "voices", Kind::Choice(Voices::LABELS), 0.0),
    ])
    .expect("valid");
    let freq: Float = set.bind("freq").expect("continuous");
    let on: Bool = set.bind("on").expect("a bool");
    let mode: Choice<Letter> = set.bind("mode").expect("the same labels");
    let voices: Choice<Voices> = set.bind("voices").expect("the same labels");
    let audio = set.audio();
    let mut group = Changes::new();

    assert_no_allocations("typed reads behind the group check", || {
        let mut sum = 0.0_f32;
        for step in 0..64_u16 {
            audio.host_write(on.id(), f64::from(step % 2));
            audio.host_write(mode.id(), f64::from(step % 4) / 3.0);
            audio.host_write(voices.id(), f64::from(step % 8) / 7.0);
            for _ in 0..2 {
                if group.moved([&freq, &on, &mode, &voices]) {
                    sum += freq.get();
                    sum += f32::from(u8::from(on.get()));
                    sum += mode.get().index() as f32;
                    sum += voices.get().index() as f32;
                }
            }
        }
        std::hint::black_box(sum);
    });
}

/// Drains as the audio thread may, so that the real-time sanitizer checks
/// the drain too. The drain itself carries no mark, because the engine's
/// tick also calls it on the main thread, where telling the host may
/// allocate.
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
fn drain_on_the_audio_thread(host: &mut HostEventDrain, emit: impl FnMut(HostEvent)) {
    host.drain(emit);
}

#[test]
fn draining_host_events_does_not_allocate() {
    // CLAP lets a plugin drain on the audio thread, though Hapto has no CLAP
    // exporter yet. The UI writes happen outside the gate, because the UI
    // thread may allocate, and the drains happen inside it.
    let mut builder = ParamSetBuilder::new();
    for key in ["a", "b", "c", "d"] {
        builder
            .add(ParamDecl::new(
                key,
                key,
                Kind::Continuous(
                    Range::new(20.0, 20_000.0, 0.0, Some(1_000.0)).expect("a valid range"),
                ),
                1_000.0,
            ))
            .expect("valid");
    }
    let set = builder.build();
    let ui = set.take_ui().expect("UI");
    let mut host = set.take_host_event_drain().expect("drain");
    let ids: Vec<_> = set.ids().collect();
    let mut count = 0_u32;

    for round in 0..32_u16 {
        let gestures: Vec<_> = ids.iter().map(|&id| ui.begin(id)).collect();
        for gesture in &gestures {
            gesture.write(100.0 + f32::from(round));
        }
        assert_no_allocations("a drain with open gestures", || {
            drain_on_the_audio_thread(&mut host, |event| {
                count += u32::from(matches!(event, HostEvent::Value { .. }));
            });
        });
        drop(gestures);
        assert_no_allocations("a drain that closes them, then an idle drain", || {
            drain_on_the_audio_thread(&mut host, |_| count += 1);
            drain_on_the_audio_thread(&mut host, |_| count += 1);
        });
    }
    std::hint::black_box(count);
}

#[test]
fn writing_a_live_value_does_not_allocate() {
    let set = ParamSet::from_decls([]).expect("valid");
    let level = LiveValue::new([0.0_f32; 2], &set);
    let bins = LiveValue::new([0.0_f32; 1024], &set);
    let mut level_writer = level.writer();
    let mut bins_writer = bins.writer();
    // On macOS a lock allocates the first time that it's taken. The tick takes
    // each value's, and a write takes none.
    set.tick_live(true);
    for round in 0..32_u16 {
        let peak = f32::from(round) / 32.0;
        assert_no_allocations(
            "blocks that write, and a tick that takes what they wrote",
            || {
                for _ in 0..3 {
                    level_writer.write_max([peak, 1.0 - peak]);
                    bins_writer.write([peak; 1024]);
                    bins_writer.write_with(|bins| bins[0] = 1.0 - peak);
                }
                set.tick_live(true);
            },
        );
        assert_eq!(level.get(), [peak, 1.0 - peak]);
        assert_eq!(bins.get()[..2], [1.0 - peak, peak]);
        // The writers of the processor that an activation replaces, while the
        // new ones' values show.
        let (mut old_level, mut old_bins) = (level_writer, bins_writer);
        (level_writer, bins_writer) = (level.writer(), bins.writer());
        assert_no_allocations("blocks of a processor that was replaced", || {
            old_level.write_max([peak, peak]);
            old_bins.write([peak; 1024]);
            old_bins.write_with(|bins| bins.fill(peak));
        });
    }
}

#[test]
fn a_plain_values_second_gesture_outside_undo_does_not_allocate() {
    let set = ParamSet::from_decls([]).expect("valid");
    let zoom = Value::new(1.0_f32, &set);
    let drag = || {
        let drag = zoom.begin();
        drag.set(2.0);
        drag.set(3.0);
    };
    // The first makes room for the gesture's change.
    drag();
    assert_no_allocations("a second gesture", drag);
}

#[test]
fn relayed_edits_and_the_drains_that_tell_them_do_not_allocate() {
    // The audio thread edits. The drain tells the host, and the main thread's
    // tick ages the bursts and ends them, all inside the gate.
    let set = ParamSet::from_decls(
        ["a", "b", "c", "d"]
            .map(|key| ParamDecl::new(key, key, Kind::continuous(0.0, 100.0, 1.0, None), 0.0)),
    )
    .expect("valid");
    let audio = set.audio();
    let mut host = set.take_host_event_drain().expect("drain");
    let ids: Vec<_> = set.ids().collect();
    let mut count = 0_u32;

    for round in 0..32_u16 {
        assert_no_allocations("relayed edits from the audio thread", || {
            for &id in &ids {
                audio.edit(id, f32::from(round));
                audio.learned_edit(id, f64::from(round % 7) / 7.0);
            }
        });
        assert_no_allocations("a drain that tells them, then quiet ticks", || {
            drain_on_the_audio_thread(&mut host, |event| {
                count += u32::from(matches!(event, HostEvent::Value { .. }));
            });
            for _ in 0..=hapto_params::RELAY_IDLE_TICKS {
                drain_on_the_audio_thread(&mut host, |_| count += 1);
                host.tick(|_| count += 1);
            }
        });
    }
    assert!(count > 0, "the gate ran real relays");
    host.finish(|_| {});
}
