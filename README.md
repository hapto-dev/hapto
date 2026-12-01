# Hapto

Declare a plugin parameter once, in Rust, and it is automation-correct,
undo-clean and persisted. VST3 sees it natively; AU, AAX and hosting see it
through a generic JUCE adapter driven by a generated C header. MIDI learn and a
typed React page are built on the same declaration, though neither reaches a
plugin in a host yet ([Status](#status)).

## Purpose

Hapto makes Rust's ecosystem and tooling usable for audio plugins, so plugin
code is quicker to write well.

- **Performance.** A plugin's DSP runs comparably to the same DSP in C++.
- **Evidence.** `bench/` compares Hapto against plain JUCE. With the same
  filters, compiled by LLVM inside the same JUCE wrapper, the two are within 3%
  of each other in 16 of the 18 block sizes and scenarios measured, plain JUCE
  level or ahead. In the other two, at 512 frames with parameters moving, a
  build's three timed runs disagree by up to 29%. The two builds' medians there
  differ by 9% one way and 6.5% the other ([the ladder
  report](bench/reports/2026-11-05-ladder.md)).

Hapto succeeds the C++/JUCE Seam (`nicvlav/seam-cpp`, final release v0.7.0).
None of its code came over; its contracts did, in
[docs/decisions.md](docs/decisions.md).

## Status

Pre-release: 0.1.0, unpublished. Hapto follows [semantic
versioning](https://semver.org/): before 1.0, a minor version may break the API.
[CHANGELOG.md](CHANGELOG.md) says what each version holds.

- **Built:** the core crates, the VST3 exporter (Windows, macOS and Linux, with
  a plugin's editor in the host's window on Windows and Linux), the C
  interface and the generic JUCE adapter, the page's React hooks and protocol
  and the native side that answers the page, MIDI in and out through the VST3
  exporter, the C interface and the standalone app's devices, the example
  gain, the example EQ, the MIDI probe, the standalone app on Windows and
  Linux, `cargo hapto`, and the comparison against plain JUCE.
- **Not built:** the CLAP exporter, and a page in a plugin window on macOS.
  `hapto-webview` shows it on Windows and Linux. [ROADMAP.md](ROADMAP.md) says
  what comes next.

## Start here

[docs/first-plugin.md](docs/first-plugin.md) walks through `examples/gain`, a
small plugin that uses parameters, undo, saved state, MIDI learn and the VST3
export together. Read it first, then the crate overviews it links.

## Layout

The Rust crates are in `crates/`: the core (`params`, `undo`, `session`,
`learn`, `ump`, `midi`, `audio`), the parameters' derives and the manifest
reader (`macros`), the [exporters](docs/glossary.md#exporter) (`host`), the page
protocol (`bridge`), the page in a plugin's window (`webview`), a plugin as an
app of its own (`standalone`) and the computer's MIDI devices it reads
(`midi-devices`), the plugin author's command, `cargo hapto` (`cli`), and test
tools (`testkit`). Beside them are the example gain (`examples/gain`), the
example EQ (`examples/eq`), the MIDI probe for checks by hand
(`examples/midi-probe`), the page's React hooks (`page`), the generic JUCE
adapter (`adapters/juce`), the repository's tasks (`xtask`), the fuzz targets
(`fuzz`) and the comparison against plain JUCE (`bench`). The codemap in
[ARCHITECTURE.md](ARCHITECTURE.md#codemap) says what each one is.

[ARCHITECTURE.md](ARCHITECTURE.md) has the codemap, the invariants and the
thread model, and [docs/testing.md](docs/testing.md) the test rules and what
each CI lane proves. The [style guide](docs/style.md) says how code and docs
are written here and lists the other docs: the decision record, its index and
history, and the [glossary](docs/glossary.md) of the words Hapto coins.

## Develop

The minimum supported Rust version is 1.99, the workspace's `rust-version`;
`rust-toolchain.toml` pins 1.99.1 for development. The page needs Node 22.22.2,
24.15.0 or 26 and later (jsdom 30's floor).

```sh
cargo fmt --all --check
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
cargo xtask wrap --max 80
python3 scripts/check-core-deps.py
python3 scripts/check-comment-tags.py
python3 scripts/check-decision-index.py
cd page && npm ci && npm run typecheck && npm test
cd examples/gain/page && npm ci && npm run typecheck && npm run build
```

These are the checks a change most often trips. Run the scripts with `python3`
(`python` on Windows), from a git checkout with `git` on the path: the comment
check reads the files git tracks. CI runs more, the release allocation gates
and the loom models among them: [docs/testing.md](docs/testing.md) lists every
lane and what it proves. [CONTRIBUTING.md](CONTRIBUTING.md) says how a change
reaches `main`.

## Licence

MIT ([LICENSE](LICENSE)). [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES) holds the
notices of what else a build carries: a plugin's VST3 SDK and `triple_buffer`;
with a page, wry's WebView2 bindings, Microsoft's WebView2 loader, `bytes` and
`dpi`; and the app's `cpal`, `winit`, `tracing` and `audio_thread_priority`.
