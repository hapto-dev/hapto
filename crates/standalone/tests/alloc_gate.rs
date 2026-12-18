//! The app's audio thread never allocates, from the first device buffer
//! after activation on.
//!
//! The gate covers the shipped app's callback, through the standalone
//! exporter with MIDI in from every input and out to every output, and with
//! MIDI-CI's replies routed to the output that pairs with each input, and
//! the dev host's, through the VST3 exporter and the C interface, with and
//! without MIDI. Each runs for
//! every way of cutting blocks, every test signal, and devices of fewer and
//! more channels than the plugin.
//!
//! The gate runs on the systems that the app runs on.

hapto_testkit::install_alloc_gate!();

#[cfg(hapto_app)]
mod where_the_app_runs {
    use hapto_host::layout::{AnyLayout, Width};
    use hapto_host::standalone::Standalone;
    use hapto_host::{
        AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    };
    use hapto_params::{Declarer, Float, FloatDecl, Params};
    use hapto_standalone::gate::{Blocks, Callback, Signal};
    use hapto_testkit::alloc::assert_no_allocations;

    const PLANS: [Blocks; 4] = [
        Blocks::Device,
        Blocks::Fixed,
        Blocks::Random,
        Blocks::Awkward,
    ];
    const SIGNALS: [Signal; 3] = [Signal::Sine, Signal::Noise, Signal::Silence];
    /// Device buffers' lengths in frames: a common one, a frame, more than
    /// a part, one short of a block, and one that ends a part.
    const BUFFERS: [usize; 5] = [480, 1, 4096, 1023, 512];

    #[derive(Clone)]
    struct Level {
        gain: Float,
    }

    impl Params for Level {
        fn declare(p: &mut Declarer) -> Self {
            Level {
                gain: p.add(FloatDecl::new("gain", "Gain", 0.0..=1.0, 0.5)),
            }
        }
    }

    /// Scales every channel by its gain.
    struct Scale(Level);

    impl Processor for Scale {
        type Layout = AnyLayout;

        fn process(&mut self, mut block: Block<'_, AnyLayout>) -> Status {
            block.audio.apply_gain(self.0.gain.get());
            Status::Continue
        }
    }

    struct Amp {
        params: Level,
    }

    impl Plugin for Amp {
        const INFO: PluginInfo = PluginInfo {
            name: "Amp",
            vendor: "Hapto",
            url: "",
            email: "",
            description: "",
            version: "0.1.0",
            id: "dev.hapto.amp",
            vst3_class_id: [7; 16],
            au_codes: AuCodes {
                subtype: *b"amp ",
                manufacturer: *b"Hapt",
            },
            category: Category::Effect,
            features: &[],
            layouts: &[Width::STEREO, Width::MONO],
            midi_input: false,
            midi_output: false,
            midi_groups: 1,
            note_controllers: &[],
            registered_controllers: &[],
        };
        type Params = Level;
        type Processor = Scale;

        fn new(params: Level, _: Parts) -> Self {
            Amp { params }
        }

        fn activate(&mut self, _: &ProcessSetup) -> Scale {
            Scale(self.params.clone())
        }
    }

    /// A processor that forwards each message at its frame.
    struct Forwarding;

    impl Processor for Forwarding {
        type Layout = AnyLayout;

        fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
            let Block {
                midi, mut midi_out, ..
            } = block;
            for (frame, message) in midi {
                midi_out.send(frame, message);
            }
            Status::Continue
        }
    }

    /// A plugin that takes MIDI and sends it back out.
    struct Thru;

    impl Plugin for Thru {
        const INFO: PluginInfo = PluginInfo {
            name: "Thru",
            id: "dev.hapto.thru",
            midi_input: true,
            midi_output: true,
            ..Amp::INFO
        };
        type Params = Level;
        type Processor = Forwarding;

        fn new(_: Level, _: Parts) -> Self {
            Thru
        }

        fn activate(&mut self, _: &ProcessSetup) -> Forwarding {
            Forwarding
        }
    }

    #[test]
    fn the_apps_callback_does_not_allocate() {
        let mut buffer = vec![0.0f32; 4096 * 6];
        for layout in [Width::STEREO, Width::MONO] {
            for blocks in PLANS {
                for signal in SIGNALS {
                    for channels in [1, 2, 6] {
                        let plugin = Standalone::<Amp>::new();
                        // The app's own maximum.
                        assert_eq!(plugin.activate(48_000.0, 1024, layout), Ok(()));
                        let mut callback = Callback::app(
                            &plugin, layout, channels, 48_000.0, 1024, blocks, signal,
                        );
                        let what = format!(
                            "the app's callback: {layout:?}, {blocks:?}, {signal:?}, \
                             {channels} channels"
                        );
                        assert_no_allocations(&what, || {
                            for frames in BUFFERS {
                                callback.play(&mut buffer[..frames * channels]);
                            }
                        });
                        drop(callback);
                        assert_eq!(plugin.faults(), 0, "{what}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_apps_callback_with_midi_in_and_out_does_not_allocate() {
        let mut buffer = vec![0.0f32; 4096 * 2];
        let plugin = Standalone::<Thru>::new();
        assert_eq!(plugin.activate(48_000.0, 1024, Width::STEREO), Ok(()));
        let (mut inputs, reader) = hapto_midi_devices::inputs(64);
        let (mut outputs, writer) = hapto_midi_devices::outputs(4096);
        // Every output is read, as open devices read them.
        for output in 0..hapto_midi_devices::MAX_OUTPUTS {
            outputs.take(output);
        }
        let mut callback = Callback::app_with_midi(&plugin, Width::STEREO, reader, writer);
        let what = "the app's callback, with MIDI on every input sent to every output";
        assert_no_allocations(what, || {
            for frames in BUFFERS {
                for input in 0..hapto_midi_devices::MAX_INPUTS {
                    let at = hapto_midi_devices::Instant::from_nanos(0);
                    inputs.push(input, at, [0x2090_3C7F, 0, 0, 0]);
                }
                callback.play(&mut buffer[..frames * 2]);
            }
        });
        drop(callback);
        assert_eq!(plugin.faults(), 0);
        let sent = outputs.take(0).map_or(0, |taken| taken.len());
        assert!(sent > 0, "the plugin's MIDI reached the outputs");
    }

    /// [`Thru`] with a MIDI-CI identity, so the engine replies to MIDI-CI
    /// for it.
    struct Profiled;

    impl Plugin for Profiled {
        const INFO: PluginInfo = PluginInfo {
            name: "Profiled",
            id: "dev.hapto.profiled",
            ..Thru::INFO
        };
        const MIDI_CI: Option<hapto_host::ci::Identity> = Some(hapto_host::ci::Identity {
            manufacturer: [0x7D, 0, 0],
            family: 1,
            model: 4,
            revision: [0, 1, 0, 0],
        });
        type Params = Level;
        type Processor = Forwarding;

        fn new(_: Level, _: Parts) -> Self {
            Profiled
        }

        fn activate(&mut self, _: &ProcessSetup) -> Forwarding {
            Forwarding
        }
    }

    /// Returns the packets of a Discovery, which the engine replies to.
    fn discovery() -> Vec<[u32; 4]> {
        use hapto_host::ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};

        let message = Message::new(
            0,
            Address::FunctionBlock,
            Muid::new(0x0A1B2C3).expect("28 bits"),
            Muid::BROADCAST,
            Body::Discovery(Discovery {
                identity: Identity::default(),
                categories: Categories::PROFILES,
                max_sysex: 4096,
                output_path: 0,
            }),
        );
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a message");
        let mut packets = Vec::new();
        hapto_ump::SysEx7::packets(0, &bytes, |words| packets.push(words));
        packets
    }

    #[test]
    fn the_apps_callback_with_midi_ci_replies_routed_does_not_allocate() {
        let mut buffer = vec![0.0f32; 4096 * 2];
        let plugin = Standalone::<Profiled>::new();
        assert_eq!(plugin.activate(48_000.0, 1024, Width::STEREO), Ok(()));
        let (mut inputs, reader) = hapto_midi_devices::inputs(1024);
        let (mut outputs, writer) = hapto_midi_devices::outputs(4096);
        for output in 0..hapto_midi_devices::MAX_OUTPUTS {
            outputs.take(output);
        }
        let mut callback = Callback::app_with_routed_midi(&plugin, Width::STEREO, reader, writer);
        let discovery = discovery();
        // A Discovery on input 3, a note on every input, the main thread's
        // tick that replies, and the buffers after it, which send the reply.
        let mut round = |frames: usize| {
            let at = hapto_midi_devices::Instant::from_nanos(0);
            for &words in &discovery {
                inputs.push(3, at, words);
            }
            for input in 0..hapto_midi_devices::MAX_INPUTS {
                inputs.push(input, at, [0x2090_3C7F, 0, 0, 0]);
            }
            callback.play(&mut buffer[..frames * 2]);
            plugin.tick();
            callback.play(&mut buffer[..frames * 2]);
        };
        // Once, so the responder's lists reach the room they keep. It also
        // sends the Discovery that the plugin sends when it starts to every
        // paired output. The loop below empties the outputs, so the check
        // after the gate counts only the gated rounds.
        round(512);
        for output in 0..hapto_midi_devices::MAX_OUTPUTS {
            outputs.take(output);
        }
        let what = "the app's callback, with MIDI-CI's replies routed to paired outputs";
        assert_no_allocations(what, || {
            for frames in BUFFERS {
                round(frames);
            }
        });
        drop(callback);
        assert_eq!(plugin.faults(), 0);
        let mut sysex = |output: usize| {
            outputs.take(output).map_or(0, |taken| {
                taken
                    .iter()
                    .filter(|(_, words)| words[0] >> 28 == 0x3)
                    .count()
            })
        };
        assert!(sysex(3) > 0, "the replies reached the paired output");
        assert_eq!(sysex(0), 0, "and no other");
    }

    #[cfg(hapto_dev_host)]
    #[test]
    fn the_dev_hosts_callback_does_not_allocate() {
        use hapto_standalone::gate::dev::{DevHost, Format};

        let mut buffer = vec![0.0f32; 4096 * 2];
        for format in [Format::Vst3, Format::Cabi] {
            for max in [32, 1024, 4096] {
                let mut host = DevHost::start::<Amp>(format, 2, 48_000.0, max).expect("started");
                for blocks in PLANS {
                    for signal in SIGNALS {
                        // As the settings window does while blocks play.
                        host.cut(blocks);
                        host.play_into(signal);
                        host.set(0, 0.25);
                        let what = format!(
                            "the dev host's callback: {format:?} at most {max}, {blocks:?}, \
                             {signal:?}"
                        );
                        assert_no_allocations(&what, || {
                            for frames in BUFFERS {
                                host.play(&mut buffer[..frames * 2]);
                            }
                        });
                    }
                }
                assert_eq!(host.faults(), 0, "{format:?}");
            }
        }
    }

    #[cfg(hapto_dev_host)]
    #[test]
    fn the_dev_hosts_callback_with_midi_in_and_out_does_not_allocate() {
        use hapto_standalone::gate::dev::{DevHost, Format};

        // A MIDI 1.0 note, a controller's sweep, the pitch bend, an RPN, a
        // MIDI 2.0 note, and SysEx, so each kind that the VST3 host
        // translates plays. Together the inputs send 208 messages a buffer,
        // with 80 points on one controller, so the gate checks the VST3 test
        // host's room for events and points. The buffers play eight times,
        // so more points pass in all than a room that is never cleared
        // holds.
        const MESSAGES: [[u32; 4]; 13] = [
            [0x2090_3C7F, 0, 0, 0],
            [0x20B0_0110, 0, 0, 0],
            [0x20B0_0120, 0, 0, 0],
            [0x20B0_0130, 0, 0, 0],
            [0x20B0_0140, 0, 0, 0],
            [0x20B0_0150, 0, 0, 0],
            [0x20E0_0040, 0, 0, 0],
            [0x20B0_6500, 0, 0, 0],
            [0x20B0_6400, 0, 0, 0],
            [0x20B0_0602, 0, 0, 0],
            [0x20B0_2600, 0, 0, 0],
            [0x4091_3E00, 0xFFFF_0000, 0, 0],
            [0x3002_7E01, 0, 0, 0],
        ];
        let mut buffer = vec![0.0f32; 4096 * 2];
        for format in [Format::Vst3, Format::Cabi] {
            let (mut inputs, reader) = hapto_midi_devices::inputs(64);
            let (mut outputs, writer) = hapto_midi_devices::outputs(4096);
            for output in 0..hapto_midi_devices::MAX_OUTPUTS {
                outputs.take(output);
            }
            let mut host =
                DevHost::start_with_midi::<Thru>(format, 2, 48_000.0, 1024, reader, writer)
                    .expect("started");
            let what = format!("the dev host's callback, with MIDI in and out: {format:?}");
            assert_no_allocations(&what, || {
                for frames in [BUFFERS; 8].into_iter().flatten() {
                    for input in 0..hapto_midi_devices::MAX_INPUTS {
                        let at = hapto_midi_devices::Instant::from_nanos(0);
                        for words in MESSAGES {
                            inputs.push(input, at, words);
                        }
                    }
                    host.play(&mut buffer[..frames * 2]);
                }
            });
            assert_eq!(host.faults(), 0, "{what}");
            let sent = outputs.take(0).map_or(0, |taken| taken.len());
            assert!(sent > 0, "{what}: the plugin's MIDI reached the outputs");
        }
    }

    /// Plays a key of the keyboard's down and up before each of the
    /// buffers that `play` fills, cut from `buffer`, so every buffer's
    /// first block has a note of the keyboard's.
    #[cfg(hapto_keyboard)]
    fn play_with_keys(
        keys: &hapto_standalone::gate::Keys,
        buffer: &mut [f32],
        mut play: impl FnMut(&mut [f32]),
    ) {
        for (frames, key) in BUFFERS.into_iter().zip(60..) {
            assert!(keys.play(key, true) && keys.play(key, false));
            play(&mut buffer[..frames * 2]);
        }
    }

    // No device plays a note here, so the MIDI that reaches the outputs is
    // the keyboard's, through the plugin.
    #[cfg(hapto_keyboard)]
    #[test]
    fn the_apps_callback_plays_the_keyboard_into_the_plugin_and_does_not_allocate() {
        use hapto_standalone::gate::Keys;

        let plugin = Standalone::<Thru>::new();
        assert_eq!(plugin.activate(48_000.0, 1024, Width::STEREO), Ok(()));
        let (_inputs, reader) = hapto_midi_devices::inputs(64);
        let (mut outputs, writer) = hapto_midi_devices::outputs(4096);
        for output in 0..hapto_midi_devices::MAX_OUTPUTS {
            outputs.take(output);
        }
        let keys = Keys::new();
        let mut callback = Callback::app_with_keys(&plugin, Width::STEREO, reader, writer, &keys);
        let mut buffer = vec![0.0f32; 4096 * 2];
        let what = "the app's callback, with the keyboard's notes";
        assert_no_allocations(what, || {
            play_with_keys(&keys, &mut buffer, |data| callback.play(data));
        });
        drop(callback);
        assert_eq!(plugin.faults(), 0);
        let sent = outputs.take(0).map_or(0, |taken| taken.len());
        assert_eq!(sent, BUFFERS.len() * 2, "each note-on and note-off, once");
    }

    #[cfg(hapto_dev_host)]
    #[test]
    fn the_dev_hosts_callback_plays_the_keyboard_through_each_format_and_does_not_allocate() {
        use hapto_standalone::gate::Keys;
        use hapto_standalone::gate::dev::{DevHost, Format};

        let mut buffer = vec![0.0f32; 4096 * 2];
        for format in [Format::Vst3, Format::Cabi] {
            let (_inputs, reader) = hapto_midi_devices::inputs(64);
            let (mut outputs, writer) = hapto_midi_devices::outputs(4096);
            for output in 0..hapto_midi_devices::MAX_OUTPUTS {
                outputs.take(output);
            }
            let keys = Keys::new();
            let mut host =
                DevHost::start_with_keys::<Thru>(format, reader, writer, &keys).expect("started");
            let what = format!("the dev host's callback, with the keyboard's notes: {format:?}");
            assert_no_allocations(&what, || {
                play_with_keys(&keys, &mut buffer, |data| host.play(data));
            });
            assert_eq!(host.faults(), 0, "{what}");
            let sent = outputs.take(0).map_or(0, |taken| taken.len());
            assert_eq!(sent, BUFFERS.len() * 2, "{what}: each note, once");
        }
    }
}
