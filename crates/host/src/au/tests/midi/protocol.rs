//! The protocol that the component reports for each value that a host sets,
//! while it is uninitialized and latched at `Initialize`, the notifications of
//! its changes, the calls that a listener makes from inside them, and the
//! component's own handling of the host's protocol, past AudioToolbox.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};

use hapto_ump::Event;
use objc2_audio_toolbox::{
    AudioComponentInstance, AudioUnitAddPropertyListener, AudioUnitAddRenderNotify,
    AudioUnitGetProperty, AudioUnitInitialize, AudioUnitRenderActionFlags, AudioUnitUninitialize,
    kAudioUnitErr_InvalidProperty, kAudioUnitErr_InvalidScope,
    kAudioUnitProperty_AudioUnitMIDIProtocol, kAudioUnitProperty_HostMIDIProtocol,
};
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};

use super::super::listeners::PRE_RENDER;
use super::super::{Effect, GLOBAL, INPUT, OK, Synth, Table, TestHost, during_activate, listen};
use super::{
    NOTE_ON_2, PER_NOTE, Relay, Relaying, own_get, own_info, own_set, relaying, reported, send,
    set_host_id, ump_out,
};
use crate::au::Handle;
use crate::au::instance::Instance;
use crate::au::protocol::MidiProtocol;
use crate::au::test_host::MidiOutCallback;
use crate::layout::Width;
use crate::{AuCodes, Parts, Plugin, PluginInfo, ProcessSetup};

const OWN: u32 = kAudioUnitProperty_AudioUnitMIDIProtocol;
const HOST: u32 = kAudioUnitProperty_HostMIDIProtocol;

#[test]
fn an_uninitialized_component_reports_midi_2_unless_the_host_set_midi_1() {
    let synth = TestHost::<Synth>::new();
    // AudioToolbox reads the protocol here for a host that opens the component
    // out of process, before that host can set its own.
    assert_eq!(reported(&synth), MidiProtocol::Midi2, "no host protocol");
    // Each value that a host sets, with the protocol that the component
    // reports while uninitialized and while initialized. A value other than
    // MIDI 1.0 or MIDI 2.0 counts as no protocol.
    for (id, uninitialized, initialized) in [
        (0, MidiProtocol::Midi2, MidiProtocol::Midi1),
        (1, MidiProtocol::Midi1, MidiProtocol::Midi1),
        (2, MidiProtocol::Midi2, MidiProtocol::Midi2),
        (3, MidiProtocol::Midi2, MidiProtocol::Midi1),
        (-1, MidiProtocol::Midi2, MidiProtocol::Midi1),
    ] {
        set_host_id(&synth, id);
        assert_eq!(reported(&synth), uninitialized, "{id}, uninitialized");
        assert_eq!(synth.initialize(), Ok(()));
        assert_eq!(reported(&synth), initialized, "{id}, initialized");
        assert_eq!(synth.uninitialize(), Ok(()));
        assert_eq!(reported(&synth), uninitialized, "{id}, uninitialized again");
    }
}

#[test]
fn initialize_latches_the_host_s_protocol_until_uninitialize() {
    let synth = TestHost::<Synth>::new();
    set_host_id(&synth, 2);
    assert_eq!(synth.initialize(), Ok(()));
    set_host_id(&synth, 1);
    assert_eq!(reported(&synth), MidiProtocol::Midi2, "the value latched");
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(reported(&synth), MidiProtocol::Midi1, "the value set last");
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(reported(&synth), MidiProtocol::Midi1, "latched again");
}

#[test]
fn a_protocol_that_the_host_sets_while_the_processor_is_built_is_latched() {
    let synth = TestHost::<Synth>::new();
    // SAFETY: the instance stays open until the end of the test, and the
    // handle is used only inside `Initialize`.
    let handle = unsafe { Handle::of(synth.unit()) };
    during_activate(move || assert_eq!(handle.set(HOST, GLOBAL, 0, &2_i32), Ok(())));
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(reported(&synth), MidiProtocol::Midi2);
}

#[test]
fn the_component_takes_every_host_protocol_at_any_time_and_refuses_a_read_of_it() {
    // Past AudioToolbox, which hides from a host what the component returns.
    let synth = TestHost::<Synth>::new();
    assert_eq!(own_info(&synth, HOST, GLOBAL), Ok((4, true)));
    assert_eq!(
        own_info(&synth, HOST, INPUT),
        Err(kAudioUnitErr_InvalidScope)
    );
    set_host_id(&synth, 1);
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(own_set(&synth, HOST, GLOBAL, &3_i32), Ok(()));
    assert_eq!(own_set(&synth, HOST, GLOBAL, &2_i32), Ok(()));
    assert_eq!(
        own_get(&synth, HOST),
        Err(kAudioUnitErr_InvalidProperty),
        "a host only sets it"
    );
    // On macOS 26.3, AudioToolbox handles a host's read itself, with the
    // value that the host set through it last.
    assert_eq!(synth.handle().get::<i32>(HOST, GLOBAL, 0), Ok(1));
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(reported(&synth), MidiProtocol::Midi2, "the value set last");

    // An effect that neither takes nor sends MIDI has neither property.
    let effect = TestHost::<Effect>::new();
    for property in [HOST, OWN] {
        assert_eq!(
            own_info(&effect, property, GLOBAL),
            Err(kAudioUnitErr_InvalidProperty),
            "{property}"
        );
    }
}

#[test]
fn a_change_of_the_reported_protocol_notifies_its_listeners() {
    let changes = RefCell::new(Vec::new());
    let synth = TestHost::<Synth>::new();
    listen(&synth, HOST, &changes);
    listen(&synth, OWN, &changes);
    let heard = || -> Vec<u32> { changes.take().into_iter().map(|(id, ..)| id).collect() };
    set_host_id(&synth, 1);
    assert_eq!(heard(), [OWN, HOST], "both change");
    set_host_id(&synth, 1);
    assert_eq!(heard(), Vec::<u32>::new(), "neither changes");
    set_host_id(&synth, 3);
    assert_eq!(heard(), [OWN, HOST], "3 counts as no protocol");
    set_host_id(&synth, 2);
    assert_eq!(heard(), [HOST], "the reported protocol stays MIDI 2.0");

    assert_eq!(synth.initialize(), Ok(()));
    set_host_id(&synth, 1);
    assert_eq!(heard(), [HOST], "latched at Initialize");
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(heard(), [OWN], "the value set while initialized");
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(heard(), Vec::<u32>::new(), "no change");
}

#[test]
fn uninitialize_notifies_only_when_the_value_set_meanwhile_changes_the_reported_protocol() {
    let changes = RefCell::new(Vec::new());
    let synth = TestHost::<Synth>::new();
    listen(&synth, OWN, &changes);
    // The value latched, the value set after that, and whether the protocol
    // that the component reports changes at `Uninitialize`.
    for (latched, set, notified) in [
        (1, 2, true),
        (1, 3, true),
        (2, 1, true),
        (2, 0, false),
        (3, 1, false),
        (3, 2, true),
    ] {
        set_host_id(&synth, latched);
        assert_eq!(synth.initialize(), Ok(()));
        set_host_id(&synth, set);
        changes.take();
        assert_eq!(synth.uninitialize(), Ok(()));
        let heard = !changes.take().is_empty();
        assert_eq!(heard, notified, "{latched}, then {set}");
    }
}

/// A property listener's data: the protocols that the listener read, and what
/// it then does with the instance.
struct Reader {
    read: RefCell<Vec<i32>>,
    then: fn(AudioComponentInstance, i32),
}

/// Reads the protocol that `unit` reports into the [`Reader`] at `data`, as a
/// host that reads the property in its listener does, and then runs what the
/// reader does with it.
unsafe extern "C-unwind" fn read_protocol(
    data: NonNull<c_void>,
    unit: AudioComponentInstance,
    property: u32,
    scope: u32,
    element: u32,
) {
    let mut id = 0_i32;
    let mut size = 4;
    // SAFETY: the open instance that notified, and a value of the size given.
    let status = unsafe {
        AudioUnitGetProperty(
            unit,
            property,
            scope,
            element,
            NonNull::from(&mut id).cast(),
            NonNull::from(&mut size),
        )
    };
    assert_eq!(status, OK);
    // SAFETY: the test's own reader, which outlives the instance.
    let reader = unsafe { data.cast::<Reader>().as_ref() };
    reader.read.borrow_mut().push(id);
    (reader.then)(unit, id);
}

/// Adds [`read_protocol`] as a listener of the protocol that `unit` reports.
fn add_reader<P: Plugin>(unit: &TestHost<P>, reader: &Reader) {
    let data = NonNull::from(reader).cast::<c_void>().as_ptr();
    // SAFETY: an open instance, and a reader that outlives it.
    let status =
        unsafe { AudioUnitAddPropertyListener(unit.unit(), OWN, Some(read_protocol), data) };
    assert_eq!(status, OK);
}

#[test]
fn a_host_that_set_no_protocol_reads_the_new_one_in_its_listener_at_initialize_and_uninitialize() {
    let nothing = Vec::<i32>::new();
    for id in [None, Some(0), Some(3)] {
        let reader = Reader {
            read: RefCell::default(),
            then: |_, _| {},
        };
        let synth = TestHost::<Synth>::new();
        if let Some(id) = id {
            set_host_id(&synth, id);
        }
        add_reader(&synth, &reader);
        assert_eq!(synth.uninitialize(), Ok(()));
        assert_eq!(reader.read.take(), nothing, "{id:?}, never initialized");
        assert_eq!(synth.initialize(), Ok(()));
        assert_eq!(reader.read.take(), [1], "{id:?}, initialized");
        assert_eq!(synth.initialize(), Ok(()));
        assert_eq!(reader.read.take(), nothing, "{id:?}, initialized already");
        assert_eq!(synth.uninitialize(), Ok(()));
        assert_eq!(reader.read.take(), [2], "{id:?}, uninitialized");
        assert_eq!(synth.uninitialize(), Ok(()));
        assert_eq!(reader.read.take(), nothing, "{id:?}, uninitialized already");
    }
}

#[test]
fn an_instance_that_a_listener_initializes_again_at_uninitialize_renders() {
    thread_local! {
        static AGAIN: Cell<bool> = const { Cell::new(true) };
    }
    let reader = Reader {
        read: RefCell::default(),
        then: |unit, id| {
            if id == 2 && AGAIN.replace(false) {
                // SAFETY: the open instance that notified.
                assert_eq!(unsafe { AudioUnitInitialize(unit) }, OK);
            }
        },
    };
    let synth = TestHost::<Synth>::new();
    add_reader(&synth, &reader);
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(reader.read.take(), [1, 2, 1]);
    assert!(synth.render(64, 2).is_ok());
}

#[test]
fn an_instance_that_a_listener_uninitializes_at_initialize_can_be_initialized_again() {
    thread_local! {
        static AGAIN: Cell<bool> = const { Cell::new(true) };
    }
    let reader = Reader {
        read: RefCell::default(),
        then: |unit, id| {
            if id == 1 && AGAIN.replace(false) {
                // SAFETY: the open instance that notified.
                assert_eq!(unsafe { AudioUnitUninitialize(unit) }, OK);
            }
        },
    };
    let synth = TestHost::<Synth>::new();
    add_reader(&synth, &reader);
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(reader.read.take(), [1, 2]);
    assert!(synth.render(64, 2).is_err(), "uninitialized");
    assert_eq!(synth.initialize(), Ok(()));
    assert!(synth.render(64, 2).is_ok());
}

/// An effect that sends MIDI and takes none, so it has no protocol to report.
struct Sender;

impl Plugin for Sender {
    const INFO: PluginInfo = PluginInfo {
        name: "Sender",
        id: "dev.hapto.au.sender",
        au_codes: AuCodes {
            subtype: *b"sndr",
            manufacturer: *b"Hapt",
        },
        layouts: &[Width::STEREO],
        midi_output: true,
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Relay;

    fn new(_: Table, _: Parts) -> Self {
        Sender
    }

    fn activate(&mut self, _: &ProcessSetup) -> Relay {
        Relay
    }
}

#[test]
fn a_plugin_that_only_sends_midi_notifies_no_change_of_a_protocol_that_it_does_not_have() {
    let changes = RefCell::new(Vec::new());
    let sender = TestHost::<Sender>::new();
    let refused = Err(kAudioUnitErr_InvalidProperty);
    assert_eq!(own_info(&sender, OWN, GLOBAL), refused);
    listen(&sender, OWN, &changes);
    for id in [1, 2, 0] {
        set_host_id(&sender, id);
        assert_eq!(sender.initialize(), Ok(()));
        assert_eq!(sender.uninitialize(), Ok(()));
        assert_eq!(changes.take(), [], "{id}");
    }
}

/// What a render that `Uninitialize` waits for shares with the test.
struct UnderWay {
    instance: *const Instance<Relaying>,
    rendering: AtomicBool,
}

/// Holds a render before its block until another thread has marked the
/// instance as uninitialized.
unsafe extern "C-unwind" fn wait_for_uninitialize(
    data: NonNull<c_void>,
    flags: NonNull<AudioUnitRenderActionFlags>,
    _time: NonNull<AudioTimeStamp>,
    _bus: u32,
    _frames: u32,
    _list: *mut AudioBufferList,
) -> i32 {
    // SAFETY: the test's own data and the render's flags, valid for the call.
    let (under_way, flags) = unsafe { (data.cast::<UnderWay>().as_ref(), flags.read()) };
    if flags.0 & PRE_RENDER != 0 {
        under_way.rendering.store(true, Ordering::SeqCst);
        // SAFETY: the instance outlives its render.
        while unsafe { (*under_way.instance).is_initialized() } {
            std::thread::yield_now();
        }
    }
    OK
}

#[test]
fn a_render_under_way_at_uninitialize_sends_its_midi_in_the_latched_protocol() {
    let unit = relaying(None, &[]);
    let callback = MidiOutCallback::EventList;
    assert_eq!(unit.set_midi_out_in_component(callback, true), Ok(()));
    let under_way = UnderWay {
        instance: unit.instance(),
        rendering: AtomicBool::new(false),
    };
    let data = NonNull::from(&under_way).cast::<c_void>().as_ptr();
    // SAFETY: an open instance, and data that outlives its renders.
    let status =
        unsafe { AudioUnitAddRenderNotify(unit.unit(), Some(wait_for_uninitialize), data) };
    assert_eq!(status, OK);
    let handle = unit.handle();
    std::thread::scope(|scope| {
        let rendering = &under_way.rendering;
        let render = scope.spawn(move || {
            send([Event::new(0, NOTE_ON_2), Event::new(1, PER_NOTE)]);
            handle.render(64, 2).is_ok()
        });
        while !rendering.load(Ordering::SeqCst) {
            assert!(!render.is_finished(), "the render reached its notification");
            std::thread::yield_now();
        }
        assert_eq!(unit.uninitialize(), Ok(()));
        assert!(render.join().expect("the render"));
    });
    // The host set no protocol, so its MIDI is MIDI 1.0's, whatever the
    // component reports by now.
    let sent = ump_out(&unit.midi_out(), MidiProtocol::Midi1);
    assert_eq!(sent, [(0, [0x2090_3C40, 0, 0, 0])]);
}
