//! The MIDI probe as an app of its own. It plays every MIDI input that the
//! computer has, and sends what it echoes to the system's synth, so its MIDI
//! out is heard beside its own sines.
//!
//! It also offers a MIDI 2.0 endpoint of its own, named after the probe,
//! where the system can make one, so a DAW or a MIDI 2.0 tool can play it,
//! read its echo and discover its profile through MIDI-CI.

fn main() -> std::process::ExitCode {
    hapto_standalone::App::<hapto_example_midi_probe::MidiProbe>::new()
        .with_midi_outputs(|device| {
            // Windows' synth, by its WinMM name and by its Windows MIDI
            // Services name.
            matches!(
                device.name(),
                "Microsoft GS Wavetable Synth" | "General MIDI Synth"
            )
        })
        .with_endpoint(hapto_standalone::Endpoint::new())
        .run()
}
