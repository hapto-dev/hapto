//! The page in a real web engine, in a window of the test's own that is never
//! shown, through the VST3 exporter as a host drives it. On Windows that is
//! WebView2, on Linux WebKitGTK, and on macOS WKWebView. The page loads from
//! the files built into the plugin, its `ready` is answered with a snapshot,
//! its `set` reaches the parameter and its `setValue` the value, a native
//! change to the value reaches it at the tick, and it cannot navigate away. A
//! tool's own page, as the dev host shows its bar, reaches its tool and stays
//! on its page too.
//!
//! Ignored in a normal run, because it needs the web engine and starts its
//! processes. Run it by hand with `cargo test -p hapto-webview --features
//! helper --test hidden_window -- --ignored`, on Linux in an X server such as
//! Xvfb's. The feature builds the page's helper on Linux and changes nothing
//! on Windows and macOS.
//!
//! The page's script drives each test. They take no focus, show no window
//! and send no input, except on Linux, where two tests map their window to
//! read the page's pixels back and to send keys and a click through XTest.
//!
//! The file runs its tests itself, through `libtest-mimic`, which takes
//! libtest's arguments. AppKit makes views only on the main thread, but
//! libtest runs each test on a thread of its own, so on macOS the tests run
//! one at a time on the main thread.

#[cfg(hapto_wry)]
mod page;

fn main() -> std::process::ExitCode {
    let mut arguments = libtest_mimic::Arguments::from_args();
    if cfg!(target_os = "macos") {
        arguments.test_threads = Some(1);
    }
    #[cfg(hapto_wry)]
    let trials = page::trials();
    #[cfg(not(hapto_wry))]
    let trials = Vec::new();
    libtest_mimic::run(&arguments, trials).exit_code()
}
