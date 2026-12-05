//! The MIDI probe as an app of its own. It plays every MIDI input that the
//! computer has, and sends what it echoes to the system's synth, so its MIDI
//! out is heard beside its own sines.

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
        .run()
}
