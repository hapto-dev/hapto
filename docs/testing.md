# Testing

Every behaviour change carries a test. A bug fix starts with a test that fails
for the bug, seen failing before the fix and passing after it. Every test file
starts with a `//!` line that says what it tests: a test crate is a crate, and
`missing_docs` fails one without that line under CI's `-D warnings`. Each
command below is marked with where CI runs it ([CI lanes](#ci-lanes)): on a
pull request, in the full run, or in the nightly or weekly workflow. All but
the pull request's are started by hand.

```sh
cargo test --workspace --all-features                                # pull request: everything, debug
cargo test --workspace --all-features --release --test alloc_gate   # pull request: allocation gates, optimised
cargo test --workspace --all-features --release                      # full run: everything, optimised, doc tests included; nightly workflow: the same with the release profile as it ships, on Windows, macOS and Linux
cargo clippy --workspace --all-targets --all-features --release -- -D warnings   # full run: with debug assertions off
python3 scripts/check-core-deps.py   # pull request; `python` on Windows, where python3 is the Store stub
python3 scripts/check-notices.py     # pull request: THIRD-PARTY-NOTICES names each shipped build's crates under one licence, and every crate an entry names
cargo test -p xtask --no-default-features   # pull request: the Rust reader the next two checks use
python3 scripts/check-comment-tags.py                                # pull request
python scripts/check-example-coverage.py   # full run; needs a nightly compiler (NIGHTLY names it)
python3 scripts/check-decision-index.py                              # pull request
python3 scripts/test-checks.py       # pull request: the check scripts refuse their bad input
python scripts/check-arm-modules.py "target/bundle/<name>.vst3"   # full run, on x64 Windows: the PC refuses the bundle's Arm modules
python3 scripts/check-shape-append-only.py origin/main   # pull request, against its base: the shape file only gains lines
cargo xtask wrap                     # pull request: the comment lines of crates/, examples/ and xtask/ past 80 columns
cargo xtask wrap --markdown          # pull request: the prose lines of the repository's docs past 80 columns
RUSTFLAGS="-Zsanitizer=realtime --cfg hapto_rtsan" cargo +nightly test ... --target x86_64-unknown-linux-gnu   # nightly workflow: see Real-time sanitizer
cargo test --manifest-path fuzz/Cargo.toml --lib   # nightly workflow: the fuzz crate's unit test
python3 scripts/run-loom.py          # pull request: the loom models, counted
python3 scripts/run-miri.py host     # nightly workflow; `core` too, and each with --tree-borrows: see Miri
cargo test -p hapto-example-eq --release --test matrix --test overflow   # pull request: the gate matrix
HAPTO_SOAK_SECONDS=60 cargo test -p hapto-example-eq --release --test matrix -- --ignored soak --nocapture   # nightly workflow (30 minutes) and weekly workflow (3 hours)
cargo +nightly fuzz run saved_block  # nightly workflow, ten minutes per target; in fuzz/, needs a nightly compiler
scripts/run-benches.sh               # pull request, against the base; Linux, with valgrind and iai-callgrind-runner
scripts/run-sequencer-tests.sh       # pull request; Linux, with virtme-ng and QEMU: the ALSA backend's sequencer tests, in a VM with a kernel that has the sequencer
xvfb-run -a scripts/run-audio-server-tests.sh   # pull request; Linux, with PipeWire, WirePlumber and valgrind: the app's PipeWire client against a PipeWire of the script's own, which leaves the user's alone
cd page && npm ci && npm run typecheck && npm test                   # pull request
cd examples/gain/page && npm ci && npm run typecheck && npm test && npm run build   # pull request: the gain's page
cd examples/scope/page && npm ci && npm run typecheck && npm test && npm run build   # pull request: the scope's page
NIGHTLY=nightly-2026-11-04 cargo xtask frames   # pull request (the stack frames lane): no frame that a guard test instantiates holds a copy of a large value that it shouldn't. On Windows or macOS, run `rustup target add x86_64-unknown-linux-gnu --toolchain nightly-2026-11-04` first (section 6)
cargo test -p hapto-webview --features helper --test hidden_window -- --ignored   # by hand on x64 Windows, in the `windows on arm` lane, in the macOS leg of `rust`, and in the linux and coverage lanes under xvfb-run: the page in a real WebView2, in WKWebView on the main thread, or in WebKitGTK through the page's helper, in windows never shown, except that on Linux two tests map theirs to read the page's pixels and send it keys through XTest
cargo test -p hapto-example-gain --test page -- --ignored              # by hand, Windows, with the gain's page built: the same, for its page
cargo test -p hapto-bridge --release --test frame_text -- --ignored --nocapture   # by hand: the size of a large bound value's frame and the time that a tick takes to send it, beside the same value written through a `serde_json::Value` and written once with `serde_json::to_string`
cargo test -p hapto-host --all-features --lib system_menu -- --ignored   # full run, in the Windows leg of `rust`, and by hand on Windows after a change to the system's menu: the menu pops up over a hidden window, and keys that each test posts choose an item in a submenu, the item after the submenu, or nothing. Leave the desktop alone while they run. If a menu stays up, click outside it to close it, and run the tests again
cargo build -p hapto-webview --features helper --bin hapto-webview-helper && xvfb-run -a cargo test -p hapto-standalone --features dev-host --test app   # by hand on Linux, and in the linux lane: the app and its dev host in Xvfb, with the helper that the build puts in the target folder
cargo test -p hapto-standalone --features dev-host --test app   # by hand on macOS, and in the macOS leg of `rust`: the app and its dev host play a block to the default output, and each keeps its saved block when its stdin closes and when the app menu's Quit ends it
cargo test -p hapto-midi-devices --test own_endpoint -- --ignored   # by hand on macOS 15 or later: for each variant of the app's own endpoint's function blocks and of how they are registered, what registering them and turning the endpoint on returned, which blocks the endpoint then holds and what CoreMIDI's UMP endpoint manager lists of it, whether releasing an endpoint that is on removes it from the manager's list, whether an endpoint's sides are listed before it is on and after a release without it, and what MIDI 1.0 that another app sends reaches the app as. Add `each_variant` after `--ignored` for the variants alone
cargo test -p hapto-midi-devices --test by_hand -- --ignored --nocapture --test-threads 1   # by hand on Windows, Linux and macOS: the computer's MIDI devices: their list, a chord on the system's synth at its times, every output, the output that pairs with each input, what a keyboard plays, a device replugged past every slot, and a device unplugged while notes go out to it; with a loopback port (HAPTO_LOOPBACK, HAPTO_LOOPBACK_IN), what the chord and every output sent coming back, a SysEx that an input's room holds, the notes an output's and an input's close end, and a message sent to the loopback's slot alone coming back named with the loopback input's slot, while one sent to another output's slot doesn't. With another app's MIDI 2.0 endpoint (HAPTO_ENDPOINT, the MIDI probe's by default), the endpoint's UMP Stream notifications and the plugin's MIDI-CI replies, a profile among them, through Windows MIDI Services or CoreMIDI, where a MIDI 2.0 port of the test's own sends the stream messages. No test without a device can open an output, so only these show that `Outputs::open` marks the output's ring read at once
cargo test -p hapto-midi-devices --lib each_device_keeps_its_entity_and_a_source_pairs_with_its_entitys_destination -- --ignored --nocapture   # by hand on macOS, with a device, or an IAC bus that a person turns on (Audio MIDI Setup, MIDI Studio, IAC Driver, Device is online): every listed device keeps the entity that CoreMIDI reports for its endpoint, and a source whose entity has destinations pairs with the destination at its index, the entity's last for a source past it, or nothing if that one isn't listed. A line names each device and its pair, with their ids and entities. With a USB device whose ports are named by direction, its input pairs with its own output. With two USB devices of one name, `every_input_shows_the_output_that_pairs_with_it` above names the output id that each input pairs with, and after one device is unplugged the other's input pairs with the same output id as before, so an id that changes is a failure
HAPTO_MIDI_SERVICES_HOST=<user@pc> scripts/run-midi-services-tests.sh   # by hand, Windows, with SSH access as an administrator to a PC on Windows 11 25H2 or later: builds the Windows MIDI Services backend's tests here and runs them on the PC, each for at most five minutes. With Microsoft's DLL beside the tests, they check that a list opens through Windows MIDI Services, the service runs, and the list holds the service's General MIDI Synth. A MIDI 2.0 loopback pair that a test makes is listed whole in each direction and leaves the list when it is removed. A virtual MIDI 2.0 device that a test makes is listed in the directions of its active function blocks, and its list follows a block that it turns on and a new name. A note sent into a loopback pair reaches an input on the other side on its group, and a long SysEx arrives whole. A message stamped in the past lands at its stamp's frame. An input closes and opens again while messages flow, two inputs of one device share its connection until the last closes, and an input whose device leaves closes at the tick. What an output sends into a loopback pair reaches the other side as MIDI 2.0 on its group, a SysEx longer than one send holds arrives whole, and closing the output ends its notes and pedals on their group. With two loopback pairs, each packet names the slot of the input that it came in on, and a send to one output's slot reaches that pair alone. The app's own endpoint is listed to another session on the service and to neither of the app's own lists, and goes when it drops. That session discovers its name, product instance id, identity and blocks, gets one notification for a Stream Configuration Request, and none for a missing block, and its notes reach the app's input with no stream message among them, while what the app sends reaches the session and doesn't come back. A second endpoint with a product instance id that one has is refused before the service sees it. An endpoint whose id the service cuts to 32 characters is left out of the app's lists through either API, each copy's id to _9 after an id of 30 characters is made, ids that the service keeps alike are taken, a gone endpoint's id hides no other app's later endpoint, an id whose device never opened stays taken, and a discovery of every block, before any endpoint discovery, gets every block. Through the standalone app's test binary, a MIDI-CI Discovery and a Profile Inquiry sent to the endpoint get a plugin's replies there. A second endpoint with an id that another app's device has is refused too. Last, three tests restart the MIDI service: the endpoint, whose id the service cuts, is gone and is made again, the app makes its endpoint again and opens its input with it, and an input opens and reads again. Without the DLL, they check that a list can't open through it
cargo hapto build -p hapto-example-synth --install   # by hand, Windows in Cubase and REAPER, macOS in Logic: the synth's three factory presets in the host's preset menu, each choice heard and named; on a fresh instance Pluck chosen first and heard, since Init is the synth's defaults; a project saved after a change and opened again with the change kept and the preset named, and one saved with a user's preset current opened again with that preset still sounding, also after five seconds of playback, a stop and a second start, because a program that the host sends back that late replaces it; in an opened project, after two seconds of playback, the first preset chosen in the menu heard; a Program Change on the track choosing a preset, and in Cubase, which routes Program Change to the program list, the preset that it names heard, since nothing loading means that Cubase sends it only in the process queue, which Hapto ignores; a Program Change played after a save, and the host asking to save as the project closes; and the host's own preset file saved and loaded back
cargo hapto build -p hapto-example-midi-probe --install   # by hand, Windows: the MIDI probe in a real host, its notes, expressions and controllers heard and every message echoed back out, and its articulations read again when its parameter switches them, which Cubase 16.0.10 does only for a new track or a reopened project
cmake -S .github/juce-adapter -B <folder> -DHAPTO_CHECK_PLUGIN=midi-probe -DHAPTO_CHECK_JUCE_COMMIT=<the commit bench/ pins>   # by hand, Windows: the same probe through the JUCE adapter, built with `cmake --build <folder> --config Release`
cargo run -p hapto-example-midi-probe --features standalone   # by hand, Windows: the probe as an app on the computer's MIDI devices, its echo sent to the system's synth. On Windows 11 25H2 or later with Windows MIDI Services and Microsoft's DLL beside the probe, its own MIDI 2.0 endpoint, which Windows MIDI Services' tools list with its function block, identity and product instance id
cargo hapto dev -p hapto-example-gain   # by hand, Windows, Linux and macOS: the gain standalone with its page from Vite, restarted with its saved block after a change to Rust
cargo run -p hapto-example-gain --features standalone,hapto-standalone/pipewire -- --signal sine   # by hand, Linux with PipeWire: the app as a node named after the plugin, which follows a new default output and plays again after PipeWire restarts
cargo hapto dev -p hapto-example-gain --host   # by hand, Windows, Linux and macOS: the same through the dev host, in VST3 and, after its switch, the C interface
cargo hapto dev -p hapto-example-scope --host   # by hand, Windows, Linux and macOS: the scope's trace, a live value of 32 KiB, follows the test signal in the app and through the dev host, in VST3 and the C interface
cargo hapto info   # by hand, Windows, Linux and macOS: on a machine set up for Hapto, every line that Hapto needs says ok and the command exits 0. With Node off the PATH, node's and npm's lines say missing with what to install, and it exits 1. On Linux without pkg-config, the libraries' lines say not checked, and the last line names the packages that apt installs
cargo run -p hapto-example-midi-probe --features standalone,hapto-standalone/dev-host -- --host   # by hand, Windows, Linux and macOS: the probe through the dev host on the computer's MIDI devices, in VST3 and the C interface. A keyboard's notes, controllers, RPNs and SysEx reach the probe, each device's switch opens and closes that device, Rescan finds a device plugged in, and Activity shows each message in and the probe's echo out. In the C interface, the MIDI-CI tab's Discover finds the probe and lists its profile and its Property Exchange resources, its buttons turn the profile off and on, Get shows each resource, a subscription to ChannelList shows the list again when the profile turns off, and Run conformance passes it, after which a Profile Inquiry still lists the profile. With keys held and a controller moved, Report shows the controller and each held note between the report's beginning and end, and the devices get none of it
cargo test -p cargo-hapto -- --ignored   # full run, Windows, Linux and macOS: `cargo hapto init` writes an effect and an instrument, each with its page and without it, with this checkout's crates, and each builds, passes Clippy with the stack lints that it turns on and passes its tests, and its page type-checks and builds, and so does an effect with the quick start's change made to it. An effect with a plain value of 8 KiB inside seven structs passes Clippy and loads a project that holds it, on a stack of 1 MiB. An effect whose manifest says that its app ships gets the app from `cargo hapto build`, narrowed to it, and the program starts from where it is laid out, and on macOS `codesign` accepts the app. No file of an effect's release bundle holds the path of its author's folders. It needs Node and the network, for npm
cargo hapto validate -p hapto-example-eq   # full run (the validator lane), Windows, Linux and macOS, with pluginval 1.0.4 on the PATH or in PLUGINVAL, and on macOS `auval -strict` on the component, in process and out of process
cargo hapto validate -p hapto-example-midi-probe   # full run (the validator lane): the same, for a plugin that takes and sends MIDI
```

A default `cargo test` ignores the tests that need something a machine may
lack, such as a web engine, a MIDI device, PipeWire or a person at the
keyboard, the tests that run for minutes, and the timings that print numbers
for a person to read. On Windows it also ignores the
three tests that pop up the system's menu
(`crates/host/src/boundary/system_menu.rs`), because the menu takes the focus
from the app in front. Each kind has its own line above, which runs it with
`--ignored`. No lane passes `--include-ignored`, because no runner has
everything that the ignored tests need.

On macOS, WebKit keeps each page's data store under
`~/Library/WebKit/<program>/WebsiteDataStore`, whatever `HOME` a test sets, so
each run of the page tests and of the app's test leaves a few small stores
there. The folders named after the tests' programs, such as `hidden_window-…`
and `app-…`, are safe to delete.

## CI lanes

`.github/workflows/ci.yml` runs in two sizes.

**A pull request** takes a thin gate: what a developer's own Windows machine
cannot show, and the checks that cost seconds. In December 2026 it took a median
of 11 minutes, most of it the `linux` lane. Its lanes are `linux`, the macOS leg
of `rust` (six steps: Clippy with all features, Clippy of the MIDI devices for
Windows, Clippy of the Audio Units exporter alone, an audio output for the app's
test, Test, and the page in a real web engine), `core builds alone`, `stack
frames`, `loom models`, `benchmarks`, `page`, `hapto.h`, `windows on arm
(clippy)` and `protocol shape history`. It runs once the pull request is ready
for review. A draft runs nothing, and `main` is not tested again after a merge:
the squash of a branch rebased onto `main` is the tree its pull request tested.
So before a pull request, the commands above marked for it are run on the
developer's machine, where they cover Windows.

**The full run** is the same workflow started by hand, from any branch. It
takes every lane in the table, the Windows leg of `rust`, every step of both
legs, and the larger property-test count. Start one for a change the thin gate
cannot judge, such as one to the exporters or to release-only code, and for
the commit a release is cut from.

The JUCE adapter's workflow (`juce-adapter.yml`) and the long lanes
(`nightly.yml`, `weekly.yml`) are started by hand too, and have no schedule
yet, so the runner minutes go to the pull request gate. Each long lane's
command is in the list above and runs on a developer's machine, except the
real-time sanitizer, which needs Linux. `nightly.yml`'s `lane` input runs one
of its lanes alone, such as `gh workflow run nightly.yml --ref <branch> -f
lane=release-tests`.

The `rust`, `linux` and `loom models` lanes build their tests on optimised code
without the release profile's fat LTO and single codegen unit, but with its
optimisation level and without debug assertions. [CI's test
builds](decisions.md#d159-cis-test-builds) says why those tests still check
what a host runs, and why every debug build in `ci.yml` can keep only line
tables. The nightly workflow's `release-tests` lane runs those tests with the
release profile as it ships, so the build that ships is still tested before a
release. To build a command above the same way as `ci.yml`, set
`CARGO_PROFILE_RELEASE_LTO=false` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`,
or `CARGO_PROFILE_DEV_DEBUG=line-tables-only` for a debug build. Each step that
installs packages with apt-get stops after five minutes, because an install
takes a minute or two and one hung for 23 minutes.

| Lane | What it proves |
| --- | --- |
| `rust` (Windows, macOS): Format | The code is formatted. |
| `rust`: Clippy, default features and all features | No warning, including the workspace's doc and panic lints, with each feature set. |
| `rust` (macOS): Clippy (the Audio Units exporter alone) | No warning in a build with the `au` feature alone, the only build that compiles the engine for Audio Units and no other exporter, so a `cfg` attribute that leaves Audio Units out shows there. |
| `rust`: Clippy (the app with its keyboard alone) | No warning in `hapto-standalone` with the `keyboard` feature and without `dev-host`, which is what `cargo hapto dev` builds and no other lane does. |
| `rust`: Test | Every test passes in debug, where contract assertions fire: the drift gates, the allocation gates and the example EQ's golden-file parity test included. On macOS the leg first installs BlackHole, a virtual output, so that the runner always has a default output. On macOS the CoreMIDI backend's tests run against virtual sources and destinations that they make themselves. CoreMIDI makes the app's own UMP endpoint on the main thread alone, so every test that makes one runs in `crates/midi-devices/tests/own_endpoint.rs`, which runs its tests itself, one at a time on the main thread, through `libtest-mimic`, on the runner's macOS 15. Before any test, it prints whether the endpoint is made on another thread, on the main thread with no function block, and on the main thread with two, with the reason for each refusal. Its tests check that the endpoint is refused on another thread, that CoreMIDI's UMP endpoint manager lists it as it declares itself, that a client of the tests' own, standing in for a DAW, discovers it once and plays notes both ways through it, that a second endpoint with its product instance id and a second input on it are refused, and that it goes from every list when it drops. Another app's port named as the endpoint opens as itself, what the app sends carries the host's time, an id that another app's endpoint has is taken, an endpoint with no block is listed with static blocks, and the manager numbers blocks from 1. The binary runs itself again as another process, whose endpoint's id is taken and whose devices are found at once, through the tag that the endpoint puts on its sides, before CoreMIDI's manager lists it. CI sets `HAPTO_UMP_ENDPOINTS` there, so a runner without UMP endpoints fails the binary. macOS 15 registers the blocks but says that the call failed without an error, and the app accepts that when the endpoint holds exactly its blocks. So a test checks that the endpoint holds its blocks, and not a list with one missing, one more or another name. The manager on macOS 15 lists each block's direction as 0, which the manager's test accepts there alone. A test that waits in vain for the endpoint to go after it drops says what turning it off and disposing its source and destination returned, whether they are still CoreMIDI's objects and listed, and whether the manager still lists it and says it is on. The manager's test fails then, except on macOS 15, which keeps the endpoint in the manager's list until the app quits, where it prints a line that starts "macOS 15 kept the endpoint after it dropped:" and goes on. The library's tests of the endpoint make none. Two tests make two sources or two destinations, to check the slot of each packet and a send to one slot. The Audio Units exporter's tests drive their plugins through `hapto_host::au::TestHost` (`crates/host/src/au/tests.rs` and the modules under `crates/host/src/au/tests/`). The view's tests, and those of an `Initialize` from another thread that the main thread runs, as macOS's out-of-process hosting needs, need the main thread, so `crates/host/tests/au_view.rs` runs them itself, one at a time on the main thread, through `libtest-mimic`. The app's test plays a block to it through the app and through its dev host, and checks that each keeps its saved block when its stdin closes and when the app menu's Quit ends it (`crates/standalone/tests/app.rs`). |
| `rust` (Windows): The system's menu | The Win32 menu returns the item chosen in a submenu, numbers an item after a submenu past the submenu's items, and chooses nothing when it closes without a choice. A default run ignores these tests, because the menu takes the focus from the app in front. A runner has nobody at its desktop, so this step runs them, one at a time, and fails unless all three pass. |
| `rust` (macOS): The page in a real web engine | The page tests that run by hand on Windows pass in WKWebView, through the VST3 exporter, in windows that are never shown. The page also refuses a host's view that is in no window, and the hand-back makes the host's view the window's first responder again. The tests' own runner, `tests/hidden_window/main.rs`, runs them one at a time on the main thread, and says why. |
| `rust`: Clippy (release) | No warning with debug assertions off, where the code under `cfg(debug_assertions)` drops out. |
| `rust`: Test (release) | Every test and doc test passes in optimised code with no debug assertions, which is what a host runs: the audio-thread mark's release half and the doc examples that read it included. The allocation gates among them show that the audio path still does not allocate there. |
| `rust`: Gate matrix (release) | The example EQ through the VST3 exporter and the C interface allocates nothing and equals the processor driven directly, across block sizes, sample rates and layouts (section 2). |
| `rust`: Docs | Every doc builds with no warning, broken link included. |
| `doc examples` (Windows, pinned nightly) | Every struct, enum, trait, function and macro a user can reach has a Rust example, in every library crate under `crates/` (see [Doc examples](#doc-examples)). |
| `linux` | The code is formatted. Every crate builds with its default features, which build the examples as VST3 modules, and passes clippy, its tests, gates and matrix on Linux. The VST3 view's tests run in Xvfb's X server. The example EQ's module exports the entry points that a host looks for. The example gain's and the example scope's page bindings match their code, as `cargo hapto check` finds through each one's standalone app. The MIDI device layer's ALSA backend passes its tests against the sequencer, with devices of the tests' own. The runner's Azure kernel has no sound, so `scripts/run-sequencer-tests.sh` runs them in a VM booted with Ubuntu's generic kernel, on the runner's KVM. The page opens in WebKitGTK through its helper, in Xvfb's X server, as the page's tests say (the `hidden_window` line above). The gain's, the MIDI probe's and the scope's standalone apps build and pass clippy with hapto-standalone's `dev-host` and `pipewire` features on. The app runs in Xvfb's X server, plays a block to ALSA's null device, and quits keeping its saved block once its stdin closes, and so does its dev host, whose bar and settings window each open in a helper of their own (`crates/standalone/tests/app.rs`). Against a PipeWire of its own, with a null sink as its audio output and WirePlumber to link the app's node to it, the app's PipeWire client starts, plays and stops its node three times, once directly and once under valgrind, and the app and its dev host play a block through PipeWire (`scripts/run-audio-server-tests.sh`). |
| `hapto.h` | The header compiles as C11 and C++11 for x86_64 and aarch64, so its size and offset assertions hold for both. |
| `cross check` (aarch64 Linux, aarch64 Android) | The core, the bridge and the C interface type-check for those targets. On Android, where the app doesn't run, `hapto-standalone` builds with no warning, its stub `main` and tests included. Nothing is linked or run. |
| `windows on arm (clippy)` | No warning in the VST3 exporter, the page's web view, the MIDI device layer and the example EQ, with the crates under them, for Windows on Arm, as Arm64 and as Arm64EC. It runs on Linux and links nothing, so it shows that the code compiles and not that it runs. The app is left out, because winit doesn't build as Arm64EC. |
| `windows on arm` | Every test passes in debug on an Arm PC, as Arm64, and as Arm64EC for every crate that doesn't link the app. The golden-file parity test is left out of both, because its file was written with the x86-64 C runtime. The page opens in WebView2 at the size it was given, and a host may close its window or quit while the page starts, as Arm64 in debug, and as Arm64EC in debug and in release. |
| `cargo deny` | Every dependency of the workspace has a licence `deny.toml` lists, no advisory applies to any crate in the tree, unsound code included (four are named there: two in the benchmark harness, one in the GTK bindings' macros, and one in GLib's bindings, whose unsound iterator nothing in the tree makes), no source is outside crates.io. It does not read `fuzz/`, which is outside the workspace and whose libFuzzer is under NCSA. |
| `coverage` | Line coverage of the code Linux builds is at least 92 % (see [Coverage](#coverage)), the ALSA backend's sequencer tests counted from the VM they run in, and the page's tests from Xvfb, as in `linux`. |
| `plugin validators` (Windows, Windows on Arm, Linux, macOS): pluginval | pluginval 1.0.4, pinned by hash, passes the example EQ's VST3 bundle and the MIDI probe's at strictness level 5 without a GUI, run in the validator's own process, through `cargo hapto validate`, which lays each bundle out as `cargo hapto build` does. The probe takes and sends MIDI, so its controller proxies, note expressions and event buses are checked too. pluginval has no Arm build for Windows, so on the Arm PC it checks the x86-64 module under emulation. On x86-64 Windows it also passes the bundles that ship, with their Arm modules, built with Visual Studio 2022's tools. It does not show what a real host does with them. |
| `plugin validators` (macOS): auval | `auval -strict`, which macOS ships, passes the example EQ's Audio Units component as an `aufx` and the MIDI probe's as an `aumu`, each loaded in `auval`'s own process and then out of process (`-oop`), as macOS loads some components for a host. It runs through `cargo hapto validate`, which installs each component for the runner's user and has macOS read its components again first. |
| `plugin validators` (Windows, Windows on Arm, Linux, macOS): The Steinberg validator | The Steinberg validator, built from the VST3 SDK at a pinned commit, passes the two plugins' bundles from `cargo hapto build`. On Windows each is built with `--arch` for all three processors, and the lane fails unless it holds a folder for each, or if the PC doesn't refuse each Arm module with error 193 (`scripts/check-arm-modules.py`). On the Arm PC a plain build makes an Arm64 and an Arm64X module, and the validator is built as Arm64 and as Arm64EC, so it loads both. As Arm64 it also loads the Arm64 half of the Arm64X module. As Arm64EC it counts one failure for the folder `arm64x-win`, which its own loader looks in, and the lane allows that one alone. Each run goes on whether or not one before it passed. |
| `cargo hapto init` (Windows, Linux, macOS) | Each crate that `cargo hapto init` writes, an effect and an instrument, each with its page and without it, builds with this checkout's crates, passes Clippy with the stack lints that it turns on and passes its own tests, a page's map matches its declarations, and the page type-checks and builds, so a change to the crates cannot break the template unseen. The quick start's change, made to a new effect from the page's own `diff` blocks, builds and passes too, its page included, so the page's change cannot stop working unseen. An effect with a plain value at its size limit inside seven structs passes Clippy, and loads a project that holds it on a stack of 1 MiB. No file of an effect's release bundle holds a path in the crate, the checkout or the home folder, for a build without debug information. An ordinary test of the command applies the blocks alone, with no build, so a template that moves away from them fails in every run. |
| `benchmarks` | On a pull request, no benchmark's instruction count grew more than 2 % against the base (see [Benchmarks](#benchmarks)). |
| `core builds alone`: No window, WebView or host dependency | No core crate or `hapto-bridge` links a window, WebView, UI toolkit or plugin-format crate, and no crate depends on one of its own layer or above (see [Repository checks](#repository-checks)). |
| `core builds alone`: The notices name what each build carries | THIRD-PARTY-NOTICES names each crate that a plugin, a plugin for the JUCE adapter, the page's helper or the app carries under a licence that offers no choice, and each crate that one of its entries names, at the version that the build carries and in a part that covers the build. It names no version that those builds don't carry (see [Repository checks](#repository-checks)). |
| `core builds alone`: The Rust reader's tests | `cargo xtask scan`, `defs` and `wrap` read comments, string literals, `fn` names and item definitions as the language does (see [Repository checks](#repository-checks)). |
| `core builds alone`: Comments wrap at 80 columns | No `///`, `//!` or `//` prose line of `crates/`, `examples/` or `xtask/` passes 80 columns (see [Repository checks](#repository-checks)). |
| `core builds alone`: Docs wrap at 80 columns | No prose line of README.md, ARCHITECTURE.md, CHANGELOG.md, `bench/README.md`, `page/README.md` or `docs/*.md` passes 80 columns (see [Repository checks](#repository-checks)). |
| `core builds alone`: No decision ids in comments or docs | No comment or doc in a tracked file cites a decision id, an audit finding id or a stage, and no code comment points at the record (see [Repository checks](#repository-checks)). |
| `core builds alone`: The decision index matches the record and the code | Every file and item `docs/decision-index.md` lists exists, and it has a heading for every id in the decision record. |
| `core builds alone`: The check scripts' own tests | Each check script refuses the bad input it exists for (see [Repository checks](#repository-checks)). |
| `core builds alone`: The fuzz crate's lockfile is current | `fuzz/Cargo.lock`, the lockfile of the fuzz crate outside the workspace, needs no change, as the nightly fuzz lane reads it `--locked`: a new dependency of a crate it fuzzes updates it in the same pull request. |
| `core builds alone`: Build the core alone | Every workspace crate but the host, the WebView shell, the standalone app, the example plugins, the test tools and xtask builds on a runner with no WebView or GTK libraries; a new crate is built there until it is excluded. |
| `core builds alone`: MIDI-CI's messages without an allocator | `hapto-ci` builds without its `alloc` feature, which leaves out the responder, the initiator and the conformance suite, so a device's firmware without an allocator can read and write messages and each profile's details and Profile Specific Data, and cut Property Exchange's data into chunks. |
| `stack frames` | No function that a guard test of large live values instantiates for its values has a stack frame with room for more copies of a value than it may hold, and no function of Hapto's that holds none of them has a frame larger than 4 KiB, in a debug build for x86_64 Linux (see [section 6](#6-a-live-value-never-goes-through-the-stack)). |
| `protocol shape history` (pull requests) | `crates/bridge/protocol-shape.txt` only gains lines against the base revision (see [Repository checks](#repository-checks)). |
| `loom models` | The lock-free hand-offs are correct under each interleaving of their atomics that loom explores, and `scripts/run-loom.py` fails unless every model ran (section 3). |
| `page`: Typecheck, Test | The page compiles against the committed generated types, and its tests pass. |
| `page`: the gain's page | The example gain's page installs, type-checks against the package and the gain's generated bindings, passes its component tests on the package's fake WebView (`mockWebView`), and builds the page that the gain embeds. No lane compiles the gain with its page embedded. |
| `page`: the scope's page | The example scope's page installs, type-checks against the package and the scope's generated bindings, passes its tests on the fake WebView, and builds. |
| `JUCE adapter` (macOS, started by hand) | The example EQ builds through the adapter as VST3 and AU, at the JUCE commit `bench/` pins, and both the Rust library and the plugin binaries hold arm64 and x86_64. It does not load the plugin. Open: no lane runs a plugin that is not `Send` through the adapter in a process that macOS hosts it in. The C interface's tests stand in for the calls off the main thread, and the plugin's sound is checked by hand in Logic Pro, because `auval -oop` passes a plugin that plays silence. |
| `JUCE adapter` (Windows, started by hand) | The example EQ's VST3 build through the adapter passes the Steinberg validator, built from the VST3 SDK at the pinned commit, as the native `plugin validators` lane passes Hapto's own. Open: no lane runs MIDI through the adapter's own code, its SysEx split and join among it; the C interface's tests stand in for the plugin's side, and the MIDI probe built through the adapter checks it in a real host by hand. |
| Nightly: `miri` | `hapto-host`'s tests, on Linux and on Windows, and the tests of `hapto-params` and `hapto-learn` that run `unsafe` code find no undefined behaviour under Stacked Borrows and Tree Borrows, and none takes longer than its budget (see [Miri](#miri)). |
| Nightly: `rtsan` (Linux) | A canary that allocates inside a marked call aborts, and the allocation gates and the gate matrix pass under RealtimeSanitizer. See [Real-time sanitizer](#real-time-sanitizer). |
| Nightly: `fuzz` | Each of seven `cargo-fuzz` targets ran ten minutes with no crash, no panic and no broken fixpoint (see [Fuzzing](#fuzzing)). |
| Nightly: `release-tests` (Windows, macOS, Linux) | The tests on optimised code pass when built with the release profile as it ships, with fat LTO and one codegen unit: the `rust` job's Test (release) on Windows and macOS, and the `linux` job's Test on Linux, but for the ALSA sequencer's tests, which need a VM. The setup that they need is shared with `ci.yml` through `.github/actions/macos-audio-output` and `.github/actions/linux-lane`. |
| Nightly: `soak` (Linux, Windows) | The matrix's conditions, drawn at random for 30 minutes, with random parameter moves, produced no allocation, fault, NaN, denormal or drift from the processor driven directly. |
| Weekly: `soak` | The same for 3 hours. |

A plugin crate builds the VST3 module by default, which links the host
crate. So a plugin crate added to the workspace joins the `--exclude` lists of
the steps that leave the host crate out, the core-alone build and the cross
check in `ci.yml`.

The rules below each close a class of failure that reaches a release. Their
tools live in `crates/testkit`, except the boundary record, which lives with the
exporters in `hapto-host`.

## 1. A contract assertion is a test failure

Library code checks its callers' contracts with `debug_assert!`. Tests build
with debug assertions, except the release run of the allocation gates, which has
none. So in every other run a violated contract panics. A panic on the test
thread, or on a thread the test joins, fails the test. An assertion can never
pass as a line in a log.

What keeps that true:

- **No detached threads.** A test runs its threads in `std::thread::scope` or
  joins them, so their panics reach it. A panic nobody joins is a failure nobody
  sees. Library code detaches only these. In `hapto-midi-devices`, the close of
  a device or of the watch on the list waits up to two seconds for its thread
  and then leaves it behind, because a call stuck in a driver never returns, and
  the close must not wait on it. A read of WinMM's list that takes too long is
  left behind for the same reason. The backend thread of Windows MIDI Services
  runs for the rest of the process and is never joined, because it starts the
  service, which can take seconds, and then holds the backend's watchers. A
  panic there sets the service's state, which a test that waits for the service
  reads. The thread that makes CoreMIDI's client runs its run loop for the rest
  of the process. In `hapto-standalone`, the threads that wake the app's event
  loop end with the loop or the process, and the dev host's MIDI-CI conformance
  suite ends with its run. Some tests leave a thread behind.
  `crates/params/tests/drops.rs` and
  `a_value_s_drop_may_call_its_handoff_whatever_frees_it`
  (`crates/host/src/handoff/tests.rs`) run each drop on a worker they give up on
  after a bound, and only when they fail, since the regression they pin is a
  deadlock. And `a_thread_that_never_ends_is_left_running_once_the_wait_is_over`
  (`crates/midi-devices/src/thread.rs`) leaves the thread under test running on
  purpose, and doesn't join the helper thread that runs the join, so a join that
  hangs fails the test instead of hanging the run. The tests beside it and in
  `worker.rs` and `winmm/reads.rs` that play a stuck thread leave it running
  too.
- **A deliberate violation is declared.** A test that breaks a contract on
  purpose wraps the call in
  `hapto_testkit::contract::expect_contract_panic(expected, f)`. That fails when
  nothing fires, and when the panic's message does not contain `expected`. An
  assertion removed from the library fails its test instead of silently passing
  it. An unrelated panic cannot stand in for the contract under test. Such a
  test is `#[cfg(debug_assertions)]`, since release builds compile the assertion
  out.
- **Boundaries record what they catch.** A host calls in through COM or the C
  ABI, where a panic must not unwind. The exporters catch it there and count it,
  and a call refused for its thread the same way, per instance and per process
  (`hapto_host::boundary_faults()`). `crates/host/src/faults.rs` says when the
  first fault of each kind is written as a line; in a test build of `hapto-host`
  the line goes to a list the test reads instead.

  `hapto_host::vst3::TestHost` drives a plugin through the VST3 exporter's own
  COM interfaces, its editor's view included (`TestHost::view`).
  `hapto_host::cabi::TestHost` drives it through the C interface's table, as the
  JUCE adapter calls it, and `hapto_host::cabi_test_host!` makes that host from
  the table that the export answers for the plugin. On macOS, with the `au`
  feature, `hapto_host::au::TestHost` registers the plugin's component in the
  test's own process and drives it through AudioToolbox, its listeners, render
  callback and Cocoa view included. `hapto_host::au::HiddenWindow` puts its view
  in a window that is never shown, where the editor opens, as a host puts the
  view in one. A call that the plugin may refuse returns `Result<(), Refused>`.
  The VST3 host's `Refused` carries the `tresult`, the C interface's stands for
  its `false`, and the Audio Units host's carries the status that the component
  or AudioToolbox returned, so a test pins what the host was told. The three
  exist only with `hapto-host`'s `test-host` feature, which a plugin crate turns
  on in its dev-dependencies, so a shipping plugin carries none of them. When
  dropped, each checks that its instance had no fault on any thread, less the
  faults the test declares with `expect_faults`. A test that provokes one on
  purpose declares it and checks that the count moved by exactly one.

  `hapto_host::play::Play`, under the same feature, plays a plugin with no
  host, through the standalone exporter: MIDI 1.0's bytes, MIDI 2.0's
  messages, notes named as VST3 names them and any typed message, each at a
  frame of the whole play, in blocks of any sizes, rendered into a `Sound`.
  `render` plays an instrument, with silent inputs, and `render_through`
  plays an effect's input through it (`examples/gain/tests/gain.rs`). A
  `Sound` gives its `peak` and its `rms` over any frames. An instrument's tests
  check that a phrase sounds the same, bit for bit, in every form that `Play`
  sends and at every block size (`examples/synth/tests/synth.rs`). A render
  panics when the plugin did.

  A typed message, such as `NoteOn::new(Key::A4, 0.5)` or a controller's
  `message` on any group and channel, goes through `Play::message` as the
  packets that `MidiOut::send` makes of it, so a plugin's test needs no
  packet's words. A test that drives a processor itself puts typed messages
  on its `EventList` with `MidiOut::new(&mut events).send`, and
  `hapto_midi::packets_of` returns the same packets as a `Vec`.

  A test reaches the plugin itself through the same `Play`. `with_plugin`
  runs a closure with the plugin on its main thread, to arm learn or to call
  what a command calls, and `tick_until` ticks the plugin until its work is
  done, within the play's patience, and fails the test when a tick had a
  fault. The engine then runs learn and the plugin's own MIDI in
  their places, so a test builds no `Driver` and no learn loop of its own
  (`crates/host/tests/play.rs`).

  A plugin with factory presets checks them in a test with
  `hapto_host::check_presets::<P>()`, which loads each one through the plugin's
  migration, so a preset that no longer loads, names a parameter that the
  plugin doesn't declare, or holds a section that doesn't apply fails the
  plugin's tests (`examples/synth/tests/presets.rs`).
  `vst3::TestHost::programs` reads the program list as a host's preset menu
  does, `program` the place that it shows, and `select_program` chooses one,
  refused when the preset doesn't load. A test of the user's presets points
  `PresetLibrary::set_folder` at a folder of its own, so it never writes the
  user's data folder (`crates/host/tests/presets.rs` and the other
  `preset_*.rs` tests there). A test of how a case-sensitive folder behaves
  runs on Linux alone, because the usual file systems of Windows and macOS
  ignore case.

  `Play` is not a host, in three ways:

  - Packets at one frame reach the plugin in the order they were sent. At a
    frame with a controller, the VST3 exporter hands over the note-offs of
    earlier notes first, then the controllers, then the other notes. A pedal
    that goes down before a note-off at its frame, or a bend before the note-off
    of an MPE note on its channel, acts in another order through VST3, so a test
    of that order goes through `vst3::TestHost`.
  - A block is never cut into pieces, since `Play` activates the plugin for
    its largest block.
  - Its named notes are built by hand to match the VST3 exporter's, and
    `examples/synth/tests/host.rs` holds the two to the same sound.

## 2. The audio path does not allocate

Code the audio thread runs never allocates, frees, locks or makes a system call,
but for two in the standalone app:

- Its MIDI out sets each output's signal, whose setting never blocks, once a
  block has handed it MIDI. The sanitizer lane never reaches it, since its
  gates open no device.
- Its player reads the MIDI clock, the system's performance counter, once a
  device buffer. The main thread reads the clock first, when it makes the
  player, so the audio thread never waits on the clock's start.

Every buffer that the audio thread touches has a fixed capacity, sized when the
plugin is activated on the main thread and never grown.

Allocation is checked by test. Each crate with audio-thread code has a test
target named `alloc_gate` (`tests/alloc_gate.rs`): `hapto-host`, `hapto-learn`,
`hapto-params`, `hapto-ump`, `hapto-midi`, `hapto-midi-devices`, `hapto-audio`,
`hapto-standalone`, and the example EQ, gain and synth. `hapto-testkit` has one
too, which checks the gate itself, and so does `hapto-bridge`, whose tick runs
on every main-thread tick of an open editor and allocates nothing while nothing
moved. So does `hapto-ci`, whose reading, chunking and Mcoded7 allocate
nothing, so that a device's firmware without an allocator can use them, and
whose responder's ticks allocate nothing while initiators subscribe to
ChannelList, ProgramList and the two lists of controllers, or get a drum
map's changed details, and nothing changes, or while a controller's label
grows back into room that the list kept.
`hapto-standalone`'s audio path is
private to the crate, so its gate reaches it through `hapto_standalone::gate`,
a hidden module open to the gate alone. On macOS, `hapto-host`'s gate also
renders through the Audio Units
exporter with `hapto_host::au::TestHost`, as AudioToolbox calls it, into an
`Output` made before the gate, so the test host's render allocates nothing
either. It renders with MIDI out too, through each of the host's output
callbacks, which copy what they receive into room that the test host made
beforehand: a few messages, lists that fill, the longest SysEx and MIDI-CI's
replies, a burst of which goes out over two renders. Each:

1. installs the counting allocator once: `hapto_testkit::install_alloc_gate!();`
2. builds and activates what it tests outside the gate, where allocating is
   allowed;
3. runs the audio-thread path inside `assert_no_allocations("what", || ...)`,
   including the first block after activation: nothing is allowed to warm up on
   the audio thread.

The count is the calling thread's own, so the gated code runs on the thread that
calls the gate. The gate proves it is installed before trusting a zero. A test
binary that forgot `install_alloc_gate!` fails rather than passing every gate.

The gate sees allocations only. Locks and system calls are kept off the audio
path by review. In `process` and anything it calls there is no `Mutex`,
`RwLock`, channel from `std::sync::mpsc`, `println!`, file access or thread
spawn. Nor is there an `Arc` drop that could be the last one. Wait-free queues
and atomics cross threads.

A debug build also checks the locking half.
`hapto_params::audio_thread::enter()` marks the calling thread as the audio
thread until its guard drops. These assert the mark is absent:

- every call that locks (`Value`, `List`, a `LiveValue`'s `get`, `with`,
  `writer` and tick, `Session`, `Load::restore`, the load hold that undo
  replays take, a `PluginHandle`'s sends, a `Handoff`'s calls, and a
  `Channel`'s sends, its `is_closed` until its page is gone and its last
  clone's drop);
- a `MidiSender`'s send, which allocates;
- `ParamDecl::format_real` and `parse_real`, which allocate and may run a
  declaration's format or parse;
- the handles a set hands out once (`ParamSet::take_ui`,
  `ParamSet::take_host_event_drain`);
- the drops of `AudioParams`, `LearnAudio`, `HostEventDrain`, `LiveWriter`,
  `HandoffReceiver` and the typed parameters (`Float`, `Bool`, `Choice`).

An exporter holds the guard around everything its process call runs. So every
test that drives the plugin through an exporter fails at the first lock on the
audio path. This proves only what the tests execute. It cannot see a lock on a
path no test reaches, a lock taken inside a dependency, or a system call. In a
release build there is no mark and no check:
`crates/params/tests/audio_thread.rs` pins both, and `rust`: Test (release)
runs it there. The nightly `rtsan` lane checks the system calls on the paths
that its tests run (see [Real-time sanitizer](#real-time-sanitizer)).

The audio-path modules also refuse some clippy restriction lints, by `deny`
attributes on the module or the function. The lints are `indexing_slicing`,
`unwrap_used`, `expect_used`, `panic` and `arithmetic_side_effects`. The modules
are the UMP readers and event list, learn's dispatch, the parameter store and
its host event queue, and the live values. The rest are the exporter core's
process path,
automation walk and channel staging (`crates/host/src/boundary/channels.rs`),
the VST3 exporter's MIDI in and out, its note expressions, its pool and a
note's attributes, the Audio Units exporter's render and MIDI out
(`crates/host/src/au/render.rs`, `midi_out.rs` and `midi_out/lists.rs`), a
plugin's MIDI to its own processor
(`crates/host/src/midi_sender.rs`), the queue of MIDI from other threads
(`crates/host/src/boundary/queue.rs`), the take of MIDI-CI from a block and
its queues (`crates/host/src/engine/midi_ci.rs`,
`crates/host/src/engine/midi_ci/take.rs`, `told.rs` and `changes.rs`), the
MIDI Message Reports that a
block sends (`crates/host/src/engine/midi_ci/report.rs`), a plugin's handoffs
(`crates/host/src/handoff.rs`), the MIDI crate's decoder, block lists and
encoder, the devices crate's rings, reader and writer, and the example EQ's
filters and block. A site that cannot fail says why in an `#[expect(..., reason
= "...")]`.

`examples/eq/tests/matrix.rs` runs the example EQ through the VST3 exporter and
the C interface under the allocation gate. It runs in debug and release, with
the audio-thread mark held. The matrix covers:

- eight block sizes (1, 2, 31, 32, 64, 512, 4,096 and 8,192 frames);
- six rates (44.1, 48, 88.2, 96, 176.4 and 192 kHz);
- every layout;
- every parameter moving, with up to 12 points per block (more than the exporter
  has room for on average);
- silent blocks, to let filters ring out.

Each block must equal the processor driven directly after the same last points,
sample for sample. The exception is below -400 dBFS, where the exporters flush
denormals and the direct processor does not. `overflow.rs` sends far more points
than the exporter's room, so the walk's room-full branches run. The example EQ
takes no MIDI, so the matrix fills the event lists to capacity on the
processor-driven side only. `matrix.rs`'s `soak` test, ignored in a normal
run, plays the matrix at random for `HAPTO_SOAK_SECONDS` and prints the seed it
used (`HAPTO_SOAK_SEED` repeats a run).

The standalone exporter is left out of the matrix and of the engine's rules
tests, which run each rule through the other exporters' test hosts. It drives
the same engine with no host writes and no automation, which most of their
checks are about. Its own code around the engine is under `hapto-host`'s
allocation gate. The Audio Units exporter is left out of the matrix, which runs
the same on every system, and `hapto-host`'s allocation gate renders through it
on macOS.

The example EQ's parity output must also equal its golden file. That test runs
on x86-64 Windows only.

### Real-time sanitizer

RealtimeSanitizer (`rtsan`) aborts a thread that allocates, locks or makes a
blocking system call while inside a function marked nonblocking. It is the
mechanical check of the half the allocation gate cannot see.

What the pinned nightly (`nightly-2026-11-04`, rustc 1.101.0-nightly) supports:

- `-Zsanitizer=realtime` is accepted for `x86_64-unknown-linux-gnu`, where it
  sets `cfg(sanitize = "realtime")`. A Windows target refuses it as not
  supported. On Windows the lane is therefore only compiled, for the Linux
  target: add it with `rustup target add`, then run the lane's commands as
  `cargo check`, which links nothing. The allocation gates' command also needs
  a pkg-config that finds alsa-lib for that target.
- A function is marked with `#[sanitize(realtime = "nonblocking")]`. The other
  values are `"blocking"`, for a function that a nonblocking one must not call,
  and `"caller"`, which takes the caller's and is the default. The attribute
  needs `#![feature(sanitize)]` and is unstable (tracking issue 39699), so a
  stable build must never see it.
- No value exempts a call. For that, the sanitizer's runtime has
  `__rtsan_disable` and `__rtsan_enable`, which stop its reports on the calling
  thread and start them again.

What the lane does: `nightly.yml`'s `rtsan` job builds for
`x86_64-unknown-linux-gnu` with
`RUSTFLAGS="-Zsanitizer=realtime --cfg hapto_rtsan"`. `--target` keeps the flags
off build scripts and proc macros.
First comes the canary, `crates/host/tests/rtsan_canary.rs`, built only under
the cfg: a processor that allocates, played through the C interface's marked
`process`. The step expects the test to abort with a RealtimeSanitizer report,
and fails the lane when it passes, so the lane cannot pass while checking
nothing. Then the lane runs the release allocation gates and the gate matrix,
as the `linux` lane does.

Marking is for `crates/`, behind the custom cfg so stable never sees the
attribute: `#![cfg_attr(hapto_rtsan, feature(sanitize))]` at a crate root, and
`#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]` on a function.
The workspace's `unexpected_cfgs` setting names `cfg(hapto_rtsan)`. The
sanitizer checks everything a marked function calls, so the marks go on the
audio thread's entry points. These carry it, in `hapto-host`:

- `Engine::process`, `Engine::process_routed` and `Engine::play`
  (`crates/host/src/engine/process.rs`), which every exporter's process goes
  through;
- the C interface's `process`, `get`, `set` and `reset`
  (`crates/host/src/cabi/mod.rs`), the reads and writes of a block's MIDI below
  its `process` (`crates/host/src/cabi/midi.rs`) and the VST3 exporter's
  `process_block` and `setProcessing` (`crates/host/src/vst3/component.rs`). The
  lane's allocation gates play the example EQ and gain through the VST3
  exporter's test host, so the exporter's marks run under the sanitizer too;
- the Audio Units exporter's `render` (`crates/host/src/au/render.rs`), which
  builds on macOS alone, so its mark is never run under the sanitizer;
- a handoff's receiver (`crates/host/src/handoff.rs`), which a plugin's
  processor calls;
- the take of MIDI-CI from a block, `take_ci`
  (`crates/host/src/engine/midi_ci/take.rs`), which the engine calls before
  learn reads the block;
- the take of the MIDI that the plugin sent outside a block, `take`
  (`crates/host/src/midi_sender.rs`);
- the MIDI Message Reports that a block sends, `send_reports`
  (`crates/host/src/engine/midi_ci/report.rs`), which calls the processor's
  `report`.

The parameter store's audio-side reads and writes (`crates/params/src/set.rs`,
`param.rs`, `changes.rs`), a live value's writes (`live.rs`), learn's audio side
(`crates/learn/src/audio.rs`), the UMP crate's event list, readers and
conversions (`crates/ump/src/lib.rs`, `packets.rs`, `voice.rs`, `midi1.rs`,
`bytes.rs`, `sysex.rs`, `upgrade.rs`, `downgrade.rs`), the MIDI crate's decoder
and block lists (`crates/midi/src/decoder.rs`, `midi.rs`), its spans, voices and
note tracker (`spans.rs`, `voices/poly.rs`, `voices/tracker.rs`) and the devices
crate's clock, rings, held notes, reader, writer and output signal
(`crates/midi-devices/src/clock.rs`, `ring.rs`, `held.rs`, `inputs.rs`,
`outputs.rs`, `windows_backend/signal.rs`, `alsa/signal.rs`,
`coremidi/signal.rs`, `none.rs`) carry marks of their own. The lane runs every
crate's allocation gate, so the gates of the parameters, learn, UMP, MIDI and
devices crates check those marks under the sanitizer too, as well as through the
exporters. The plugin's processor runs below the exporters' marks in the lane's
tests. A processor's `process` is a trait method, so a plugin would mark its own
impl, as the example EQ's block could.

A function that takes a closure carries no mark if it also runs off the audio
thread, because the sanitizer checks the closure too, and there the closure may
allocate or block. These are `SysEx7::packets`, `Downgrade::translate`,
`ByteStream::read`, `HostEventDrain::drain` and the devices crate's
`Held::release`. In a block, the packets, the downgrade and the release run
inside a marked call, such as `MidiOut::send`. No block in the lane's tests
reads a byte stream or drains, so the gates of the UMP and parameters crates
call those two from marked functions of their own.

On Linux the devices crate wakes an output's thread from the audio thread with
a `write` to a non-blocking eventfd. The sanitizer reports every `write`, so
`alsa/signal.rs` turns its reports off for that one call.

A panic on the audio path allocates its payload, and std's hook writes it to
stderr, inside a marked call, so the sanitizer reports it. It happens only
after a fault, and the report is the right outcome.

The lane first ran on 2026-11-10: the pinned nightly ships the sanitizer's
runtime for the Linux target, the canary aborted with RealtimeSanitizer's
report, and the allocation gates and the gate matrix passed under it. The
sanitizer sees only the paths the tests run, and only on Linux and macOS.

## 3. Concurrency is tested on real threads, without sleeps

A test of a cross-thread contract runs real threads and makes them meet. One
side counts a `Latch` down and the other waits on it, or a side waits for a
condition with `wait_until`. A fixed sleep never stands in for an ordering.
Timeouts (`PATIENCE`, ten seconds) only bound a hang; running out fails the
test.

A test waits a fixed time only where there is nothing to wait for: it checks
that something does not happen, or it runs a real timer.

- `a_load_waits_while_a_replay_holds_loads_off`
  (`crates/undo/tests/restore.rs`) waits 20 ms to check that a load has not yet
  written while a replay holds loads off. The deterministic pin of that side is
  the unit test in `crates/undo/src/history/tests.rs`.
- The thread timer's tests (`crates/host/src/engine/timer/tests.rs`) and the
  VST3 exporter's timer tests (`crates/host/src/vst3/tests.rs`) run the
  thread's message loop or run loop (`pump`), so a real timer ticks. A test
  that needs ticks runs it until they come, ten seconds at most. A test that
  checks that no tick comes after a timer stops runs it for a set time. On
  Windows, `Handle::is_stopped` (`engine/timer/windows.rs`) waits four timer
  periods before it checks whether a message is due.
- `a_run_loop_timer_s_drop_waits_for_a_tick_on_another_thread`
  (`crates/host/src/engine/timer/tests.rs`) holds a tick on another thread
  for 50 ms, so a drop that didn't wait for the tick would return first. A
  barrier orders the tick's start before the drop.
- `a_host_on_three_threads_with_real_ticks_and_points_at_offsets`
  (`crates/host/src/vst3/tests.rs`) paces its audio thread's blocks 250 µs
  apart while it waits, ten seconds at most, for one to hear the main thread's
  tick.
- `a_thread_that_never_ends_is_left_running_once_the_wait_is_over`
  (`crates/midi-devices/src/thread.rs`) waits 100 ms for a thread that never
  ends, to check that the wait gives up and leaves it running.
- `a_command_that_never_ends_fails_its_call_once_the_wait_is_over`
  (`crates/host/src/parts.rs`) waits 100 ms for a command whose future never
  ends, to check that `Driver::call`'s wait gives up and names the command.
- `the_timer_ends_a_wait_no_earlier_than_asked`
  (`crates/midi-devices/src/windows_backend/signal/tests.rs`) runs an output
  thread's high-resolution timer for 3 ms, twenty times, and checks that no
  wait ends early.

- `a_call_waits_longer_for_an_activation_that_a_tick_has_begun`
  (`crates/host/src/vst3/tests/threads.rs`) activates a plugin that takes 150
  ms, longer than a call waits for a tick to begin.

Every wait is bounded. A slow machine can only make a check that something does
not happen pass wrongly, never fail wrongly. The tests that count a timer's
ticks wait for them, and fail only when they don't come in ten seconds. Two
tests are the exception, because they check that later calls don't wait again:
`an_activation_that_no_tick_meets_waits_once_and_comes_at_the_next_tick`, for
which two calls take less than the first, and
`an_offline_render_with_no_tick_waits_once`, for which two blocks take less than
500 ms (`crates/host/src/vst3/tests/threads.rs` and `offline.rs`).

The exporters' test hosts drive an instance as impolitely as real hosts do:

- It is created on one thread and initialized or first called on another
  (`created_elsewhere`).
- Blocks are sent from an audio thread of its own (`audio_side`) while the
  test's thread makes main-thread calls.
- Automation arrives as queues of points at sample offsets (`process_queues`).
- The VST3 exporter's own timer ticks through the thread's message loop or run
  loop (`with_timer`, `pump_until`), or on Linux through the host's run loop
  (`fire_run_loop_timers`).

The rules the exporters share are tested through every exporter's test host with
one body each (`crates/host/src/engine/tests.rs`). The hosts are VST3's, the C
interface's and, on macOS, the Audio Units exporter's, which registers its
plugin in the test's own process and drives it through AudioToolbox. Audio Units
binds a plugin to the thread that opens it, so the two bodies that make an
instance on one thread and run it on another run through the other two alone.
The bodies that open an editor, such as the one that checks that a release
closes each editor still open, run through VST3 and Audio Units alone, because
the C interface has no editor. They open each editor through the engine, as
the exporters' views do, because a VST3 view keeps its instance alive, so a
real view never meets a release while it is open. The thread timer on macOS
runs only in CI's macOS job. The run loop timer, which
a Linux VST3 host drives, runs on every system against the test host's run loop
(`TestRunLoop`), passed in the factory's context, in `initialize`'s, only in
views' frames, or nowhere. A test fires that loop by hand, from another thread
too, so it waits on no clock. The tests that give views frames run only where
the exporter offers a view, on Windows and Linux.

Two tools cover what real threads cannot make happen on demand:

- **A racing test double.** A test double pins the narrowest interleaving a
  contract allows. It performs the competing write at an exact point inside the
  code under test, such as between a read and its return. It does so on one
  thread, with no timing.
- **A model checker.** A lock-free protocol gets a `loom` model that explores
  the interleavings its atomics allow. `scripts/run-loom.py` finds the models
  in every Rust file of the repository and counts them, by crate, module and
  name, and fails unless each one ran. A model outside the `src/` of the
  lane's crates (params, learn, host and midi-devices) fails it too, since the
  lane would never run it. This list says what each checks, and a new model
  adds a line:
  - learn's staging slot: the newest staged value is the last one taken
    (`crates/learn/src/target.rs`);
  - learn's capture staging: a poll racing two blocks, an NRPN high byte and
    then its low byte, never settles the high byte as coarse, and weakening the
    block counts' or the staged word's release or acquire fails it
    (`crates/learn/src/capture/tests.rs`);
  - learn's arm and the mapping that ends it: a poll that maps a controller
    races two blocks, and each block finds the controller captured or mapped,
    so an exclusive learn removes it from both. Weakening the arm's release or
    acquire fails it. The model has its own copy of the order in which the poll
    publishes and disarms, so only a threaded test notices a change to learn's
    own (`crates/learn/src/capture/tests.rs`,
    `crates/learn/tests/exclusive.rs`);
  - the parameters' host event queue: a drain racing a gesture hears one
    balanced bracket, and the parameter counts as edited until the drain has
    told the host of the end (`crates/params/src/host_events.rs`);
  - the same queue's relay: a drain racing the audio thread's edits of three
    parameters hears each one's newest value, and no parameter twice, and
    leaves the ring empty; two writers lose no parameter in a ring of two; and a
    drain made while the audio thread edits leaves the ring in step with the
    flags (`crates/params/src/host_events.rs`);
  - the values that the host is shown: the audio thread's syncs race a thread
    that shows them, and the host ends with the newest value; two threads that
    show values at once show and remember each one once; and a value that the
    host writes back as soon as it has it is recognised, once
    (`crates/params/src/shown.rs`);
  - the parameters' count-then-value read: a read never has a count newer than
    its value (`crates/params/src/set/tests.rs`);
  - the parameters' store under two writers: a user's write on the UI thread
    races a host write on the audio thread. The race leaves one writer's value
    with that writer's origin, since the two are one atomic word. A read during
    the race returns one writer's value with that writer's origin
    (`crates/params/src/set/tests.rs`);
  - the parameters' writes with a step between store and publish: a user's
    write and a `ProgramParams` sync race a reader that compares counts, takes
    the re-read request and drains the host queue. The reader never shows a
    count or a request newer than the value, and the store always holds at least
    the value the host heard (`crates/params/src/set/tests.rs`);
  - the exporters' audio slot: a block racing an activation sees one whole
    processor. A panicking block racing one marks only its own processor
    (`crates/host/src/boundary/loom_models.rs`,
    `crates/host/src/engine/process.rs`);
  - the exporters' reset request: a reset asked once a block ran on the
    processor an activation installs is kept, since the activation clears the
    old request while it holds the slot (`crates/host/src/engine/process.rs`);
  - what another thread asks of the next tick: a tick does it at whichever step
    of a tick the request comes, and the caller's wait ends once it is done and
    not before (`crates/host/src/engine/request.rs`);
  - the inbox of what a plugin sends to its own processor: an activation empties
    it while it holds the slot, so a block on the old processor takes all of
    what was sent before and one on the new processor takes none, and the inbox
    works on (`crates/host/src/engine/process.rs`);
  - the exporters' main-thread state bound to no thread: a tick that tries once
    and a call that waits by trying again never touch it at once. The call
    borrows it a second time inside its loan and lets the outer loan go first.
    The waiting call always gets it, and it is free once both are done
    (`crates/host/src/boundary/loom_models.rs`);
  - the same state shared by two threads: it drops on whichever thread lets it
    go last, after both loans end, and exactly once
    (`crates/host/src/boundary/loom_models.rs`);
  - a MIDI device's ring: the audio thread takes what the device's thread
    pushed, in order and never torn, and what found no room is counted
    (`crates/midi-devices/src/ring.rs`);
  - the same ring cleared as a device takes it, while the audio thread
    pushes: what is left is whole packets, in order
    (`crates/midi-devices/src/ring.rs`);
  - the same ring read by place, as a held SysEx is looked over: every packet
    the length counts reads whole, in order
    (`crates/midi-devices/src/ring.rs`);
  - the same ring renewed for a new device: a packet it pushed comes with its
    new generation (`crates/midi-devices/src/ring.rs`);
  - the same ring's marks: each loss is read once, at its place, on the
    first entry pushed after what found no room, or once the ring is empty if
    nothing came after, and a device's close after every packet it pushed
    (`crates/midi-devices/src/ring.rs`);
  - the queue that an Audio Units host's MIDI and a plugin's own wait in, and
    MIDI-CI's packets, replies and profile changes between the audio and main
    threads, which two producers fill while one thread drains it. Each packet
    that fits comes out once and whole, a producer's packets stay in order, and
    what found no room is counted (`crates/host/src/boundary/queue.rs`,
    `crates/host/src/boundary/loom_models.rs`);
  - the same queue given the packets of one message: they come out of one drain
    side by side, with another producer pushing meanwhile. Into a full queue
    that a drain empties meanwhile, they all go in or none does, and what
    waited still comes out (`crates/host/src/boundary/loom_models.rs`);
  - the same queue given two packets that must each leave a slot free, by two
    producers at once, with room for one of them. One goes in, and the slot is
    still free (`crates/host/src/boundary/loom_models.rs`).

  Both sides of the ring's models run on threads of their own. A model whose
  own thread read while a spawned one pushed ran in one interleaving only, so
  it raced nothing.

  A model fails when the ordering that publishes its data is weakened, with one
  exception: the queue's `dirty` flag. Its release and acquire are needed under
  the memory model, but loom's read-modify-writes always read the newest store,
  so the model cannot see them. They rest on the argument written at
  `HostQueue::mark_dirty` (`crates/params/src/host_events.rs`).

The `loom models` lane runs `RUSTFLAGS="--cfg loom" cargo test -p hapto-params
-p hapto-learn -p hapto-host -p hapto-midi-devices --release --locked --lib
loom_`. Every model ends in seconds. A model with more threads or operations
can explore interleavings for hours, so `scripts/run-loom.py` stops a run that
takes more than 12 minutes and fails it.

A model that takes minutes can set loom's `preemption_bound`, the number of
times that one run may preempt a thread. Loom's search can miss interleavings
without a bound too, so before you choose one, compare what the operations read
with it and without it, and raise it until they read nothing new. Two models
have a bound of four, and took minutes without one ([what it
covers](decisions.md#d159-cis-test-builds)):

- the host's MIDI queue
  (`loom_the_midi_queue_hands_each_packet_that_fits_over_once_and_in_order`)
- the parameters' relay
  (`loom_a_relay_racing_a_drain_is_heard_with_each_newest_value`)

The host's models need no feature, since its core builds without one. The cfg
swaps the modelled atomics for loom's, which work only inside a model, so the
lane runs the models alone (the `loom_` prefix). `loom` is pulled in only under
`cfg(loom)`.

### Miri

`miri` interprets a test and reports undefined behaviour in the `unsafe` code
that it runs. `scripts/run-miri.py` runs two lanes, each under both of Rust's
aliasing models, Stacked Borrows and Tree Borrows:

```sh
python3 scripts/run-miri.py host                  # NIGHTLY names the toolchain
python3 scripts/run-miri.py host --tree-borrows
python3 scripts/run-miri.py core
python3 scripts/run-miri.py core --tree-borrows
```

- **`host`** runs `hapto-host`'s own tests, in which the exporters, the
  standalone exporter among them, drive host objects written in Rust. The
  system timer and the denormal flush stand down under `cfg(miri)`. The nightly
  workflow runs it on Linux and again on Windows, because the VST3 view attaches
  to an X11 window on one and an `HWND` on the other.
- **`core`** runs `hapto-params`' unit tests and its tests of live values, which
  run its one `unsafe` block, and `hapto-learn`'s capture, dispatch, saved and
  targets tests. Both crates hand values between threads through
  `triple_buffer`, whose atomics aren't loom's, so an ordering too weak for it
  shows as a data race. The host lane checks a plugin's handoff in the same way
  (`crates/host/src/handoff/tests.rs`).

Only code that runs `unsafe` code can have undefined behaviour, and the
workspace's lints deny `unsafe_code` but where a line allows it. So the lanes
leave out the crates that have none, and `hapto-learn`'s unit tests, which hand
nothing between threads. They also leave out three crates that have some,
because Miri can't run it: `hapto-midi-devices` and `hapto-standalone` call
system libraries, and `hapto-webview` reads a macOS view. The script holds that
list. It fails when a crate that allows unsafe code, or that doesn't take the
workspace's lints, is in neither the list nor a lane, and a pull request's run
of `scripts/test-checks.py` makes the same check.

**Time.** Miri runs on one core, hundreds of times slower than a debug build, so
the script runs a batch of tests on each core. It stops a test that takes more
than 60 seconds, fails it by name and goes on with the others. The run lists its
slowest tests at the end. A test that takes too long needs less work, not a
larger budget or a longer timeout, because every later test adds to the lane:

- Look first at what the test does around the code that it tests. Most of the
  slow tests spent their time in text that they formatted for every event, in a
  log that only a failure shows, or in reading a plugin's 2,080 hidden
  parameters to find one.
- A test that fills a room, or repeats a step many times, takes a smaller room
  or fewer steps under `cfg!(miri)`. The room for a block's events holds 256
  there in place of 2,048, and the channel staging's model test runs 82 of the
  86,730 ways a host can hand its buffers.
- A test that runs no `unsafe` code, such as one that reads the C header's text,
  is ignored under Miri. So is one that only repeats the `unsafe` code of a
  shorter test, such as one that fills a block's room with 1,800 notes, and one
  that needs a real timer, window or folder. Its
  `#[cfg_attr(miri, ignore = "...")]` gives the reason.
- A test that does less must still fail for the fault that it is there to catch.
  Plant that fault and run the test, under Miri and in an ordinary run.

A test that stops the interpreter, through undefined behaviour or a call that
Miri doesn't support, ends its process. The script reports it as failed and runs
the tests that the process had left. A thread that outlives its test can stop
the interpreter after the test's end. The script then reports the test that
ended last.

`-Zmiri-ignore-leaks` is needed because some tests leak an instance on purpose.
A release or destroy on another thread, or from a host callback inside a tick,
must leak what a tick may still reach. The `core` lane also has
`-Zmiri-disable-isolation`, because its property tests read their folder, and
four property cases.

Miri picks the last bit of a floating-point function such as `powf` at random,
because Rust doesn't promise it. A test that compares such a result exactly
passes on one run and fails on another.

No allocation gate runs under miri, so the counting allocator itself is not
checked for undefined behaviour. Open: whether the gates pass under miri on
Linux, where the nightly lane runs; nobody has tried. On Windows, std's `System`
allocator under a forwarding `#[global_allocator]` reads a header outside the
pointer's provenance for over-aligned blocks
(`library/std/src/sys/alloc/windows.rs`). A repro with no Hapto code fails the
same way, so the fault is not Hapto's.

## 4. Generated files do not drift

The page is typed from TypeScript generated from the Rust types, and the JUCE
adapter builds against a C header and per-plugin CMake settings generated the
same way. The generated files are committed, so a reader, a reviewer and the
page's and the adapter's own builds see them without running Rust. A drift gate
fails when the Rust types change and the committed file was not regenerated.
`xtask/tests/drift.rs` compares every file `cargo xtask gen` writes with the
committed one byte for byte, after reading CRLF line endings as LF.
`crates/bridge/tests/typescript_drift.rs` checks the protocol module on its own.
For the C header that covers every type, since each field's C declaration is
spelled from its Rust type. The header's own size and offset assertions then
fail a C++ build whose layout disagrees with the library's.

To regenerate, run the generator, review the diff and commit it with the Rust
change that caused it:

```sh
cargo xtask gen
```

Running a failing gate with `HAPTO_BLESS=1` set (empty or `0` counts as unset)
rewrites its file too, unless the file already holds the text. With `CI` set
the gate refuses to rewrite and fails, so a pipeline cannot bless its own
output.
The example gain's page bindings are an exception, because
`cargo hapto` writes them. `cargo hapto dev -p hapto-example-gain` or `cargo
hapto build -p hapto-example-gain` writes them again, and `cargo hapto check
-p hapto-example-gain` is their gate.

CI then type-checks the page against the committed file, so a Rust change that
breaks the page fails in the same pull request. `.gitattributes` keeps text
files LF on every platform so the comparison is exact.

The generated files are:

- the protocol module;
- a parameter map for the page's own tests (`page/test/generated/params.ts`,
  from the declarations in `xtask/src/generate.rs`);
- the example gain's page bindings, which its page is typed by and imports
  its hooks from (`examples/gain/page/src/generated/hapto.ts`). The
  gain's standalone app writes them, as any plugin's app writes its own, and
  their drift gate is
  `cargo hapto check -p hapto-example-gain` in the `linux` lane, not xtask's;
- the C header the `cabi` feature generates for the JUCE adapter
  (`crates/host/include/hapto.h`);
- the example EQ's JUCE settings (`examples/eq/hapto-juce.cmake`);
- the MIDI probe's JUCE settings (`examples/midi-probe/hapto-juce.cmake`), whose
  drift gate is its own `tests/juce_settings.rs`, not xtask's, because xtask
  linking a second plugin would bring two sets of VST3 entry points into one
  binary.
- the MIDI device layer's bindings to Windows MIDI Services
  (`crates/midi-devices/src/midi_services/bindings.rs`), which `windows-bindgen`
  writes from `crates/midi-devices/metadata/Windows.Devices.Midi2.winmd`. The
  gate needs rustfmt on the path, because windows-bindgen formats its output
  with rustfmt and leaves it unformatted, with no warning, when rustfmt is
  missing.

## 5. A check that finds nothing fails

A check that passes because it looked at nothing is worse than none. So the
checks listed here fail when they find nothing to check, and when their input is
not in the format they parse:

- `run-loom.py` fails when it finds no model, when a model lacks the `loom_`
  prefix its filter needs, when a model lies where the lane does not run it,
  and when a model in the source did not run;
- `run-miri.py` fails when a crate that allows unsafe code has no lane and no
  reason to be left out, when a binary of a lane lists no test, and when a test
  that it listed didn't run;
- `check-comment-tags.py` and `check-decision-index.py` fail when the decision
  record yields no ids, and the index when it has no heading;
  `check-comment-tags.py` also when no tracked Rust file reaches the Rust
  reader, and `cargo xtask scan` and `defs` when handed no path or a file that
  does not lex or parse;
- `check-example-coverage.py` fails when a crate has no reachable public item,
  and when rustdoc's JSON is a format version it was not written for;
- `cargo xtask wrap` fails when `crates/`, `examples/` or `xtask/` holds no
  Rust file;
- `check-core-deps.py` fails on a workspace crate it has no layer for, and on a
  table entry that is no crate;
- `check-notices.py` fails when no entry names a crate, when a part that it
  checks is missing from the file, when `cargo` fails, and when `cargo tree`
  lists nothing for a build;
- `check-shape-append-only.py` fails on a shape file with no version line, in
  either revision;
- the drift gate fails when `cargo xtask gen` writes no file, and the allocation
  gate when the counting allocator is not installed;
- `hapto_testkit::systems::assert_target_tables_match` fails when a build script
  lists no system;
- `crates/bridge/tests/fixtures_messages.rs` fails on a fixture list with no
  entry;
- `cargo xtask frames` fails when `NIGHTLY` names a compiler that isn't a
  nightly, when a test's object has no `.stack_sizes` section, when an entry
  in it names no function, when no function of Hapto's is instantiated for
  one of a test's values, and when an exception in its table matches no
  function.

`scripts/run-benches.sh` is the exception: when the base revision has no
benchmarks it says so and runs the current ones alone, so that comparison has
nothing to compare. A new check states in its first lines what input it reads
and fails on an empty or foreign one. `scripts/test-checks.py` holds a test of
that for each script above that reads input.

## 6. A live value never goes through the stack

A build without optimisation copies a value at every move, so a path that
passes a live value by value through several of Hapto's functions holds that
many copies of it on the stack at once, and a large value overflows the thread.
[Where a live value is kept](decisions.md#d164-where-a-live-value-is-kept)
gives the rule that ends this, and [the style guide](style.md#haptos-own-rules)
states it for code. Two checks hold Hapto to it, and a lint holds a plugin's
own code. They don't cover a plain value, which stays inline and whose limit of
8 KiB bounds its copies ([where a plain value is
kept](decisions.md#d165-where-a-plain-value-is-kept)).

**The guard tests.** Each crate whose code makes, writes, ticks or reads a live
value has a guard test. Two are test binaries of their own that run each such
path with a value of 1 MiB on a thread whose stack is 256 KiB, so a copy of the
value on the stack overflows it. CI runs them in a debug build and an optimised
one.

- `crates/params/tests/large_values.rs`: each call by reference, and each call
  by value at the 16 KiB limit;
- `crates/bridge/tests/large_value.rs`: the page's snapshot and its tick;
- `crates/host/tests/values.rs`: the derive, with a live value of 32 KiB on the
  test's own stack, among the host's other tests of the derive. The derive
  builds each field's default on the stack, so it holds one copy, and the frame
  check allows it that.

A new public method of `LiveValue` or `LiveWriter`, or a new path of Hapto's
that takes a live value, isn't done until the guard test of its crate calls it
with the large value.

**The frame check.** `cargo xtask frames` builds those test binaries without
optimisation and reads the size of each function's stack frame. It fails when a
function that is instantiated for one of the tests' values has a frame with
room for more copies of the value than it may hold. It checks every function
whose name holds the value's type: Hapto's own generic functions, and those of
the standard library and other crates that are instantiated with the value,
alone or inside one of Hapto's types. It skips the test's own functions that
aren't generic, which build a value on purpose. A frame that holds a copy of a
value is at least as large as the value. So the check finds a single copy,
which the guard tests miss for a value of 16 KiB, and a copy on a path that no
test runs.

A frame's budget is the copies that it may hold, times the value's size, and 4
KiB for its own locals. A function may hold none, and Hapto's take less than 2
KiB, unless the table in `xtask/src/frames.rs` lists it as an exception with
its reason. `merge` holds four copies and the derive one. A function of Hapto's
whose name holds none of the values, but starts with a Hapto crate's path, may
take 4 KiB unless an exception names it, so a helper that is generic over an
array's length, and not its type, can't hold a copy unseen. A new guard test,
or a new type in one, joins the table. The check fails when a type in it, or an
exception, matches no function, so a renamed test can't pass by checking
nothing.

The compiler writes a function's frame size only with the nightly flag
`-Z emit-stack-sizes`, and only into ELF objects. So the check builds each test
for x86_64 Linux on any system, stops before the link, and reads the object's
`.stack_sizes` sections. It gives every crate that the test builds a debug
build's flags, with full debug info and no inlining, in place of what the
profile, `RUSTFLAGS` or Cargo's configuration say. So a frame is the same in
CI and on a developer's machine, and a copy in a function marked
`#[inline(always)]` stays in that function's frame. The `stack frames` lane
runs it on Linux with the nightly that the nightly workflow pins. On Windows
or macOS, add the target to that nightly first:

```sh
rustup target add x86_64-unknown-linux-gnu --toolchain nightly-2026-11-04
NIGHTLY=nightly-2026-11-04 cargo xtask frames
```

**A plugin's own code.** A plugin may still build a large value on the stack in
its own functions. `cargo hapto init` turns on Clippy's `large_stack_frames` and
`large_stack_arrays` in a new crate, at 80 KiB and 16 KiB, so the author's own
concrete code is checked, and the template lane runs Clippy on each new crate.
The lints don't see generic code before it is instantiated, which is why Hapto's
own code has the two checks above. The example scope (`examples/scope`) keeps a
live value of 32 KiB, so CI builds a large value into a plugin on each system
and tests it through the VST3 exporter and the C interface, and the dev host
shows one by hand.

Open: the frame check reads only a debug build for x86_64 Linux. The guard
tests' optimised run, on every system, stands in for the rest.

## Repository checks

What each check in the `core builds alone` lane, and the protocol shape check,
fails on.

- **Core dependencies** (`scripts/check-core-deps.py`). No core crate or
  `hapto-bridge` links a window, WebView, UI toolkit or plugin-format crate, on
  any platform, with any features. No crate depends on one of its own layer or
  above. The layers are the table in the script, checked against `cargo
  metadata`: a workspace crate missing from it, or an entry that is no workspace
  crate, fails. A crate under `examples/` is a plugin and needs no entry. Undo
  and session never depend on each other.
- **Third-party notices** (`scripts/check-notices.py`). For each shipped build
  (a plugin with a page, a plugin for the JUCE adapter, the page's helper on
  Linux, and the app on each system, with and without PipeWire on Linux), `cargo
  tree` lists the crates that the build carries, without build scripts and
  procedural macros. It lists them on the targets that CI builds for, and for
  the JUCE adapter's build on iOS and Android too. The plugin's
  part of THIRD-PARTY-NOTICES covers every build. The app's part covers each
  app, and the parts for Linux, for PipeWire and for macOS cover the apps that
  their titles name. An entry for crates names them and their versions in its
  title. An entry for a work that is not a crate, such as the gtk-rs bindings,
  names each crate that its text gives in backticks followed by a version. The
  check fails when a build carries a crate whose licence offers no choice, or a
  crate that some entry names, and no part that covers the build names that
  crate at that version. It also fails when a part names a version that no build
  that the part covers carries, and when a title names neither crates nor a
  work that the script lists. A crate offered under a choice of licences, such
  as MIT or Apache 2.0, needs no entry until an entry names it. Open: whether
  a release also keeps the notices of the crates that offer a choice. MIT and
  Apache 2.0 each ask that a copy keep a notice, so the file is not yet
  everything that a distribution must keep.
- **The Rust reader** (`xtask/src/scan.rs`, tested in `xtask/tests/scan.rs`).
  The two checks below do not tokenise Rust. `cargo xtask scan` lexes it with
  proc-macro2, so a string over several lines, a raw, byte or C string with any
  prefix, a char literal, a lifetime and a nested block comment are read by the
  language's own rules. A comment is the source between two tokens, and a doc
  comment is a token. `cargo xtask defs` parses the file with syn and lists the
  names it defines. Both print one fact per line for the Python scripts, which
  keep the Markdown, YAML, shell, TOML, Python and C-family files. A file that
  does not lex fails the check. The lane builds them with
  `--no-default-features`, which leaves out the generators and their crates.
- **Decision ids** (`scripts/check-comment-tags.py`). No comment or doc in any
  tracked file, outside the decision record, its index, its history
  (`docs/decision-history.md`), the dated bench reports and generated files,
  cites a decision id, an audit finding id or a stage, and no code comment
  points at the record. The same goes for the text of a Rust string literal (an
  assertion message), but only for ids the record defines in the form a comment
  would cite them (a letter and its number, not a bare number), and for a Rust
  `fn` name, which is checked for such an id as a word between underscores. A
  test name in TypeScript is not scanned, nor is an id written some other way.
  Shell scripts are read as comments too. A comment states its reason in words.
- **The decision index** (`scripts/check-decision-index.py`). Every file
  `docs/decision-index.md` lists exists and defines every item listed in it (a
  `fn`, type, `const`, `mod`, macro, a name in an `impl` header, or a named
  field or variant, as `cargo xtask defs` parses them; not a word in a comment,
  a `use` list or a struct literal), and it has a heading for every id in the
  decision record.
- **Prose width** (`cargo xtask wrap [--markdown] [--max N]`, tested in
  `xtask/tests/wrap.rs`). Lists each `///`, `//!` and `//` line of `crates/`,
  `examples/` and `xtask/` longer than N columns (80 by default, which rustfmt
  also uses for comments) and a count per package. Code in a fenced or indented
  example, table rows and lines holding a URL are exempt. `--markdown` lists
  the prose lines of README.md, ARCHITECTURE.md, CHANGELOG.md,
  `bench/README.md`, `page/README.md` and `docs/*.md` past N columns instead;
  fenced code, headings, tables, link definitions, a line holding a word or
  link too long for a line of its own, and the decision index's site lines are
  exempt. CI runs both with `--max 80` in `core builds
  alone`. Open: an example that pulls in a fragment through `#[doc =
  include_str!(..)]` reads as prose after that line, so its code is held to the
  width too.
- **The scripts' own tests** (`scripts/test-checks.py`). Each check script
  refuses the bad input it exists for:
  - an id of three digits;
  - a record with no ids;
  - a `'"'` char literal before a comment in C and TypeScript;
  - a crate outside `examples/` with no table entry;
  - a rustdoc format it does not know;
  - same-named loom models in two crates;
  - cargo's coloured output;
  - a loom source with no model;
  - an index with no heading;
  - a Rust comment after a string over two lines, a raw string or a char literal
    before a comment, and Rust that does not lex;
  - an apostrophe in a YAML plain scalar;
  - a keyword and a name in a comment or a string, and a `use` list, in the
    index check;
  - a method report that lists the methods without an example;
  - a protocol-shape line overwritten or removed;
  - in the notices, a crate under one licence that no part names, a crate that
    only another crate's entry mentions, a second version of a named crate, a
    version that no build of its part carries, a licence that adds a second
    licence to a choice, a title that names neither crates nor a known work, and
    the check's reading of cargo's output and its exit status;
  - a benchmark run that fails with the base checked out.
- **Protocol shape history** (`scripts/check-shape-append-only.py`, on pull
  requests). `crates/bridge/protocol-shape.txt` only gains lines against the
  base revision: the script fails when a version line of the base is removed or
  changed. `crates/bridge/tests/protocol_version.rs` reads only the last line,
  so it catches a changed shape under the same version, not an old line
  overwritten.

## Doc examples

`scripts/check-example-coverage.py` reads nightly rustdoc's JSON for every
library crate under `crates/` (`hapto-host` with its `vst3`, `cabi` and
`test-host` features, `hapto-bridge` with `typescript`), walks it from the crate
root through public modules and re-exports as a user's `use` does, and fails
below 100 % in any crate. Every struct, enum, trait, function and macro a user
can reach has a Rust code block that is not marked `ignore`, `text` or
`compile_fail`. `#[doc(hidden)]` items are skipped. The examples themselves run
in `rust`: Test, as doc tests. The Audio Units exporter builds on macOS alone,
so the script, which runs on Windows, doesn't reach `hapto_host::au`. Its
examples run as doc tests in the macOS leg of `rust`.

Rustdoc merges a crate's examples into one test binary. If that binary fails
to compile, rustdoc builds and links every example as a program of its own,
which took `hapto-host`'s 162 examples about five minutes on optimised code.
Two examples that define the same symbol make the merged binary fail, so an
example that expands `export_vst3!`, `export_cabi!` or `export_au!`, or that
installs the allocation gate with `install_alloc_gate!`, is marked
`standalone_crate` and builds alone, and the coverage script counts it.
`cargo test -p hapto-host --doc --all-features` then prints two results, the
merged examples' and the rest's, the `compile_fail` ones among them. A single
result that holds every example means that the merge failed.

The same script also reports, and does not gate, how many public methods each
crate has with an example and without. A method is a public function in an
inherent `impl` of a reachable struct, enum or union, or a function of a
reachable trait; a trait impl's methods count at the trait. It lists those
without an example, because the Rust API Guidelines' level is an example on
every method whose summary does not tell the whole story, and the list is what a
docs pass reads.

## Property tests

Snapping, gesture nesting and undo coalescing are tested as properties over
generated inputs, not only as examples:

- a value snapped twice equals the value snapped once;
- any interleaving of begins and ends on several controls reaches the host as
  balanced pairs;
- any sequence of writes inside one gesture undoes in one step to the value
  before the gesture;
- with watches made and dropped among every kind of write and gesture, every
  watch left shows the gesture's value while one is open and the store
  otherwise;
- a step from a legal value lands on a legal value and moves the way its sign
  says until it reaches that end, and a step of one goes to the next legal
  value.

They run proptest's default 256 cases on every pull request and 4,096 on a run
started by hand, through `PROPTEST_CASES`. A failing property test's
regression file is uploaded. Three properties are pinned differently, where
`PROPTEST_CASES` does not reach: one by examples (a no-op write keeps the redo,
NaN payloads included), the session race by a seeded loop of threads, and the
page's held queue by a seeded loop of 4,096 random sequences of writes, steps,
resets, entries and calls (`page/test/held.test.ts`).

Saved blocks are tested the same way without proptest.
`crates/host/tests/hostile.rs` generates random bytes and blocks shaped as saved
ones, every part hostile in turn (edge and out-of-range numbers, wrong types),
and cuts, flips and pads them. For each, a load never panics, is recognised or
not whatever state came before, changes nothing when it is not, and saves a
block that loads back to itself. Its seeded cases scale with `PROPTEST_CASES`
too. How deep a section may nest is pinned elsewhere.
`crates/session/tests/depth.rs` pins that a capture refuses what a load could
not read back. `crates/host/tests/state.rs` pins the deepest section through the
exporter's save and load.

## Fuzzing

`fuzz/` (outside the Cargo workspace; it needs a nightly compiler) holds seven
`cargo-fuzz` targets, one per input boundary:

- `ump_packets`: splitting a stream, decoding each voice message and encoding
  it back, and reading each packet into messages as a plugin's are;
- `midi1_bytes`: a MIDI 1.0 device's byte stream read into packets, cut into
  reads anywhere, and written back as bytes that read the same;
- `midi1_translation`: a host's MIDI 1.0 cut into blocks anywhere, upgraded,
  downgraded and upgraded again to the same packets at the same frames;
- `page_message`: the page's JSON;
- `saved_block`: a load of arbitrary bytes, then a save that must load back and
  save the same bytes;
- `cabi_state`: the same through the C interface's state calls;
- `ci_messages`: a MIDI-CI message read from arbitrary bytes, written back and
  read again as the same message, the data of a details reply or of Profile
  Specific Data read as each profile's format and written back to the same
  bytes, and a Property Exchange chunk's header read, written and read
  again, and its data decoded in each encoding within a cap.

The seeds in `fuzz/corpus/` are real messages, saved blocks and hostile
variants. The nightly lane starts from them plus the corpus earlier runs grew.
Run one locally with `cargo +nightly fuzz run <target>` from `fuzz/`. On Windows
the sanitiser's DLL (`clang_rt.asan_dynamic-x86_64.dll`, in the Visual Studio
compiler's `bin\Hostx64\x64`) must be on `PATH`.

In the nightly lane each target runs ten minutes, and a run passes with no
crash, no panic and no broken fixpoint; a crash is uploaded. Each leg also runs
the fuzz crate's own unit test (`cargo test --manifest-path fuzz/Cargo.toml
--lib`), which no other lane runs because the crate is outside the workspace.

## Coverage

`cargo llvm-cov` over the code Linux builds measured 93.5 % of lines on the day
the lane was added. Test files, benchmarks and the test hosts are left out.
The lane fails below 92 %, the measured figure less one point, rounded down to a
whole number. When coverage rises, raise the number in `ci.yml`'s
`COVERAGE_LINES` the same way; never lower it to land a change. The lane uploads
the report. It says nothing about Windows- and macOS-only code.

## Benchmarks

`scripts/run-benches.sh` runs the `iai` benchmarks of `hapto-ump`,
`hapto-audio`, `hapto-params`, `hapto-undo`, `hapto-learn`, `hapto-midi` and
`hapto-example-eq` under valgrind with iai-callgrind and prints instruction
counts, which do not vary with the machine's load. Given a base revision it
records the base's counts, then fails if any count at the current revision is
more than 2 % higher. A benchmark function is what is counted, so each hands
back the state its setup made, and freeing it falls outside the count. A state
that may change size, such as a live value's writer, goes in a box, so that
moving it isn't counted as part of the call. A base without the benchmarks is
run alone. On a pull request they cover:

- the EQ's block, walking audio by frame and by channel, a voice placed by its
  pan, and a `Poly`'s notes and rendered voices;
- UMP decoding and learn's dispatch;
- a parameter's writes: a host's, a project load's, a knob's click and one move
  of its drag, for a parameter that the host lists and one that it doesn't;
- a plain value's writes, with undo tracking it and without, and a project
  load's;
- a live value's writes, and the tick that takes them;
- undo's tick, with and without a change to record, and an undo and a redo.

Instruction counts say nothing about time or cache behaviour. A benchmark that
allocates counts the C library's allocator too, whose work depends on what was
freed before. The runner's version must equal the `iai-callgrind` dependency's.

Open: no benchmark covers `hapto-bridge`, so nothing in CI guards the time of
a tick that sends a large bound value. The ignored test in
`crates/bridge/tests/frame_text.rs` prints it for a person to compare.
