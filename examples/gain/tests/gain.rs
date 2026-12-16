//! The plugin through the VST3 test host where a host can reach it (audio,
//! parameters, the saved block), played with no host through `Play`, and
//! driven directly where only the plugin's own code can (the label, the level
//! meter, undo, MIDI learn).

use std::sync::Arc;

use hapto_example_gain::Gain;
use hapto_host::layout::Width;
use hapto_host::midi::MidiList;
use hapto_host::play::Play;
use hapto_host::vst3::TestHost;
use hapto_host::{
    AuCodes, Audio, Block, Category, Driver, EditorParts, EventList, MidiOut, Parts, Plugin,
    PluginInfo, ProcessSetup, Processor, SavedState, db_to_gain,
};
use hapto_learn::Takes;
use hapto_params::{ParamId, host_id};
use hapto_ump::{Midi1Message, Midi1Voice, Upgrade};

const GAIN: &str = "gain";
const MODE: &str = "mode";
const BYPASS: &str = "bypass";

/// The plugin, built as an exporter builds it, the driver that ticks its
/// parts as the exporter's engine would, and the saved state the host's save
/// and load would go through.
fn built() -> (Gain, Driver, Arc<SavedState>) {
    let (params, parts) = Parts::for_plugin::<Gain>().expect("valid declarations");
    let driver = Driver::of(&parts);
    let saved = Arc::clone(parts.saved());
    (Gain::new(params, parts), driver, saved)
}

/// The gain's id.
fn gain_id() -> ParamId {
    let (_, parts) = Parts::for_plugin::<Gain>().expect("valid declarations");
    parts.set().id(GAIN).expect("declared")
}

/// Arms learn on the gain, as the page's Learn does.
fn learn_gain(driver: &Driver) {
    let armed = driver.with_learn(|learn| learn.arm(gain_id(), Takes::CONTROLLER));
    assert_eq!(armed, Some(Ok(())));
}

/// Whether a controller drives the gain.
fn gain_is_learned(driver: &Driver) -> bool {
    driver.with_learn(|learn| learn.mapping(gain_id()).is_some()) == Some(true)
}

fn running() -> TestHost<Gain> {
    let host = TestHost::<Gain>::new();
    assert_eq!(host.setup(48_000.0, 64), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    host
}

/// The frames that the gain takes to arrive at a new value: 20 ms at 48 kHz.
const MOVE: usize = 960;

/// Plays `host` for as long as the gain's move takes, in its blocks of 64.
fn play_out_the_move(host: &mut TestHost<Gain>) {
    for _ in 0..MOVE / 64 {
        let (mut left, mut right) = ([0.0_f32; 64], [0.0_f32; 64]);
        let played = host.process_in_place(&mut [&mut left, &mut right], 64, &[]);
        assert_eq!(played, Ok(()));
    }
}

#[test]
fn a_mapping_that_a_project_saved_drives_the_gain_in_a_host() {
    let (_plugin, driver, saved) = built();
    let mut learn = driver.learn_audio().expect("learn is on");
    learn_gain(&driver);
    let mut events = EventList::with_capacity(1);
    let message = Midi1Message::ControlChange {
        controller: 7,
        value: 64,
    };
    let sent = Midi1Voice {
        group: 0,
        channel: 0,
        message,
    }
    .event(0);
    Upgrade::new().block(&[sent], &mut events);
    learn.process(&mut events);
    driver.tick();
    let block = saved.save();

    // A host opens the project, and the engine's tick applies the mapping.
    let mut host = running();
    assert_eq!(host.load(&block), Ok(()));
    host.tick();
    // Controller 7 at 0, through the proxy the host routes it to: -60 dB.
    let proxy = host
        .midi_mapping(0, 7)
        .expect("every controller has a proxy");
    let (mut left, mut right) = ([0.5_f32; 8], [0.5_f32; 8]);
    assert_eq!(
        host.process_in_place(&mut [&mut left, &mut right], 8, &[(proxy, 0.0)]),
        Ok(())
    );
    play_out_the_move(&mut host);
    let (mut left, mut right) = ([0.5_f32; 8], [0.5_f32; 8]);
    assert_eq!(
        host.process_in_place(&mut [&mut left, &mut right], 8, &[]),
        Ok(())
    );
    assert!(
        (left[7] - 0.0005).abs() < 1e-6,
        "the mapping drove the gain: {}",
        left[7]
    );
}

#[test]
fn the_manifest_gives_the_identity_hosts_know_the_gain_by() {
    // A host takes a plugin whose ids change for another plugin, and its
    // sessions lose this one.
    let expected = PluginInfo {
        name: "Hapto Example Gain",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "A gain with three modes, a label and MIDI learn",
        version: env!("CARGO_PKG_VERSION"),
        id: "dev.hapto.example-gain",
        vst3_class_id: 0x5b0a_d271_3e96_4c18_a37f_e024_8db5_6a19_u128.to_be_bytes(),
        au_codes: AuCodes {
            subtype: *b"SmGn",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[],
        // Its processor is in `Stereo`, which runs at its own width.
        layouts: &[],
        midi_input: true,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    assert_eq!(Gain::INFO, expected);
}

#[test]
fn the_gain_applies_through_the_exporter() {
    let mut host = running();
    let gain = host_id(GAIN);
    let plus_six = host.normalize(gain, 6.0);
    let (mut left, mut right) = ([0.5_f32; 8], [-0.25_f32; 8]);
    assert_eq!(
        host.process_in_place(&mut [&mut left, &mut right], 8, &[(gain, plus_six)]),
        Ok(())
    );
    play_out_the_move(&mut host);
    let (mut left, mut right) = ([0.5_f32; 8], [-0.25_f32; 8]);
    assert_eq!(
        host.process_in_place(&mut [&mut left, &mut right], 8, &[]),
        Ok(())
    );
    let factor = db_to_gain(6.0);
    assert!((left[7] - 0.5 * factor).abs() < 1e-6, "{}", left[7]);
    assert!((right[0] + 0.25 * factor).abs() < 1e-6, "{}", right[0]);
}

#[test]
fn the_gain_applies_to_audio_played_through_it() {
    let mut play = Play::<Gain>::new(48_000.0);
    let params = play.app().params();
    let gain = params.id(GAIN).expect("declared");
    // +6 dB, as a host's automation writes it, in the host's 0 to 1.
    let plus_six = params.decl(gain).kind.normalize(6.0);
    params.audio().host_write(gain, plus_six);
    let (left, right) = ([0.5_f32; 2048], [-0.25_f32; 2048]);
    let sound = play.render_through(&[&left, &right]);
    // The gain takes 20 ms to arrive, which is 960 frames at 48 kHz.
    let factor = db_to_gain(6.0);
    assert!(sound.rms(0..960) < 0.5 * factor);
    assert!((sound.rms(960..2048) - 0.5 * factor).abs() < 1e-6);
}

#[test]
fn a_change_of_gain_moves_in_small_steps_and_a_reset_ends_the_move() {
    let mut host = running();
    let gain = host_id(GAIN);
    let plus_six = host.normalize(gain, 6.0);
    let (mut left, mut right) = ([0.5_f32; 64], [0.5_f32; 64]);
    let played = host.process_in_place(&mut [&mut left, &mut right], 64, &[(gain, plus_six)]);
    assert_eq!(played, Ok(()));
    // 6 dB in one frame would be a step of 0.5. Each of the 960 is far less.
    let largest = left
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .fold(0.0, f32::max);
    assert!(left[0] > 0.5 && left[0] < 0.501, "{}", left[0]);
    assert!(largest > 0.0 && largest < 0.001, "{largest}");

    // A host that stops and starts processing has the processor reset.
    assert_eq!(host.stop(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    let (mut left, mut right) = ([0.5_f32; 64], [0.5_f32; 64]);
    let played = host.process_in_place(&mut [&mut left, &mut right], 64, &[]);
    assert_eq!(played, Ok(()));
    assert_eq!(left, [0.5 * db_to_gain(6.0); 64]);
}

#[test]
fn bypass_passes_the_input_through() {
    let mut host = running();
    let changes = [
        (host_id(GAIN), host.normalize(host_id(GAIN), 12.0)),
        (host_id(MODE), 1.0),
        (host_id(BYPASS), 1.0),
    ];
    let (mut left, mut right) = ([0.5_f32; 8], [-0.25_f32; 8]);
    assert_eq!(
        host.process_in_place(&mut [&mut left, &mut right], 8, &changes),
        Ok(())
    );
    assert_eq!((left, right), ([0.5; 8], [-0.25; 8]));
}

#[test]
fn the_host_sees_three_named_modes_and_one_bypass() {
    let host = TestHost::<Gain>::new();
    let mode = host.parameter(1).expect("listed");
    assert_eq!(mode.id, host_id(MODE));
    assert!(mode.is_list);
    assert_eq!(mode.step_count, 2);
    let names: Vec<_> = [0.0, 0.5, 1.0]
        .iter()
        .map(|&normalized| host.text(mode.id, normalized).expect("a name"))
        .collect();
    assert_eq!(names, ["Clean", "Warm", "Hot"]);
    let bypass = host.parameter(2).expect("listed");
    assert!(bypass.is_bypass && !mode.is_bypass);
}

#[test]
fn the_label_saves_and_loads_back() {
    let (plugin, driver, saved) = built();
    plugin.set_label("Drum bus");
    // The label is captured for the save at the next tick.
    driver.tick();
    let block = saved.save();

    // Through the exporter, as a host reopening the project.
    let host = TestHost::<Gain>::new();
    assert_eq!(host.load(&block), Ok(()));
    assert_eq!(host.save().as_ref(), Ok(&block));

    // Into a new instance: the label applies on its next tick.
    let (reopened, driver, saved) = built();
    saved.load(&block).expect("a saved block");
    assert_eq!(reopened.label(), "Untitled");
    driver.tick();
    assert_eq!(reopened.label(), "Drum bus");
    assert_eq!(
        reopened.history().undo(),
        Ok(false),
        "a load leaves nothing to undo"
    );
}

#[test]
fn undo_and_redo_restore_the_label_and_its_saved_state() {
    let (plugin, driver, saved) = built();
    plugin.set_label("Vocals");
    driver.tick();
    plugin.set_label("Lead vocals");

    assert_eq!(plugin.history().undo(), Ok(true));
    assert_eq!(plugin.label(), "Vocals");
    driver.tick();
    let saved = String::from_utf8(saved.save()).expect("UTF-8");
    assert!(saved.contains(r#""label":"Vocals""#), "{saved}");

    assert_eq!(plugin.history().undo(), Ok(true));
    assert_eq!(plugin.label(), "Untitled");
    assert_eq!(plugin.history().redo(), Ok(true));
    assert_eq!(plugin.label(), "Vocals");
}

#[test]
fn two_lone_writes_are_two_steps_and_the_labels_sets_between_ticks_are_one() {
    let (params, parts) = Parts::for_plugin::<Gain>().expect("valid declarations");
    // The handle that the page writes through, as an exporter hands it out.
    let ui = EditorParts::of(&parts).ui().clone();
    let plugin = Gain::new(params, parts);
    let gain = ui.set().id(GAIN).expect("declared");

    // Each lone write is a gesture of its own, so each is a step. Undo
    // records what changed since the last tick before it undoes.
    assert!(ui.write(gain, -6.0));
    assert!(ui.write(gain, -12.0));
    assert_eq!(plugin.history().undo(), Ok(true));
    assert_eq!(ui.value(gain), -6.0);

    // The label's sets between two ticks are one step, the latest winning.
    plugin.set_label("Vocals");
    plugin.set_label("Lead vocals");
    assert_eq!(plugin.history().undo(), Ok(true));
    assert_eq!(plugin.label(), "Untitled");
    assert_eq!(plugin.history().undo(), Ok(true));
    assert_eq!(ui.value(gain), 0.0);
}

#[test]
fn the_meter_shows_the_peak_of_the_output_since_the_last_tick() {
    let (params, parts) = Parts::for_plugin::<Gain>().expect("valid declarations");
    let driver = Driver::of(&parts);
    let ui = EditorParts::of(&parts).ui().clone();
    let mut plugin = Gain::new(params, parts);
    let mut processor = plugin.activate(&ProcessSetup::new(48_000.0, 4, Width::STEREO));
    let mut midi = MidiList::new();
    let mut play = |level: f32| {
        let (mut left, mut right) = ([level; 4], [-level / 2.0; 4]);
        let mut channels = [&mut left[..], &mut right[..]];
        let mut out = EventList::with_capacity(0);
        midi.read(&EventList::with_capacity(0), 4);
        let audio = Audio::new(&mut channels, 4);
        processor.process(Block::new(audio, midi.midi(), MidiOut::new(&mut out)));
    };

    // A peak in an earlier block than the tick's last.
    play(0.5);
    play(0.125);
    driver.tick();
    assert_eq!(plugin.level(), [0.5, 0.25]);
    play(0.125);
    driver.tick();
    assert_eq!(plugin.level(), [0.125, 0.0625]);

    // The meter shows the output, which the gain has changed.
    let [gain, bypass] = [GAIN, BYPASS].map(|key| ui.set().id(key).expect("declared"));
    assert!(ui.write(gain, 6.0));
    // The gain takes 20 ms to arrive, which is 240 of these blocks.
    for _ in 0..240 {
        play(0.25);
    }
    driver.tick();
    play(0.25);
    driver.tick();
    let factor = db_to_gain(6.0);
    assert_eq!(plugin.level(), [0.25 * factor, 0.125 * factor]);

    // The bypass plays its input, which the meter shows too.
    assert!(ui.write(bypass, 1.0));
    play(0.25);
    driver.tick();
    assert_eq!(plugin.level(), [0.25, 0.125]);

    plugin.deactivate(processor);
    driver.tick();
    assert_eq!(plugin.level(), [0.0, 0.0]);
}

#[test]
fn a_learned_controller_drives_the_gain() {
    let (mut plugin, driver, saved) = built();
    let mut setup = ProcessSetup::new(48_000.0, 8, Width::STEREO);
    setup.max_events = 4;
    let mut processor = plugin.activate(&setup);
    // As an activation takes it, and as each block runs it.
    let mut learn = driver.learn_audio().expect("learn is on");
    let cc = |controller, value| {
        let mut events = EventList::with_capacity(1);
        let message = Midi1Message::ControlChange { controller, value };
        let sent = Midi1Voice {
            group: 0,
            channel: 0,
            message,
        }
        .event(0);
        Upgrade::new().block(&[sent], &mut events);
        events
    };
    let mut midi = MidiList::new();
    let mut run = |processor: &mut _, mut events: EventList| {
        learn.process(&mut events);
        midi.read(&events, 8);
        let (mut left, mut right) = ([0.5_f32; 8], [0.5_f32; 8]);
        let mut out = EventList::with_capacity(0);
        let mut channels = [&mut left[..], &mut right[..]];
        Processor::process(
            processor,
            Block::new(
                Audio::new(&mut channels, 8),
                midi.midi(),
                MidiOut::new(&mut out),
            ),
        );
        left[0]
    };

    learn_gain(&driver);
    run(&mut processor, cc(7, 64));
    driver.tick(); // The tick commits what the block staged.
    assert!(gain_is_learned(&driver));

    // Controller 7 at 0 is the bottom of the range, -60 dB, where the gain
    // arrives 20 ms later, after 120 of these blocks.
    run(&mut processor, cc(7, 0));
    for _ in 0..120 {
        run(&mut processor, EventList::with_capacity(0));
    }
    let level = run(&mut processor, EventList::with_capacity(0));
    assert!((level - 0.0005).abs() < 1e-6, "{level}");

    // The mapping is saved with the plugin.
    let block = saved.save();
    let (_reopened, driver, saved) = built();
    saved.load(&block).expect("a saved block");
    driver.tick();
    assert!(gain_is_learned(&driver));
    plugin.deactivate(processor);
}
