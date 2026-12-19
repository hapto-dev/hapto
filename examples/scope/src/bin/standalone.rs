//! The example scope as an app of its own, which `cargo hapto dev` runs. It
//! shows the page in a window and plays a test signal through the scope to
//! the audio output.

fn main() -> std::process::ExitCode {
    hapto_standalone::main::<hapto_example_scope::Scope>()
}
