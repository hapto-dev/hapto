#!/usr/bin/env bash
# Runs the Windows MIDI Services backend's tests that need the service, on a
# PC with Windows 11 25H2 or later that this machine reaches over SSH. The PC
# needs no Rust, because the test binary built here runs there as it is.
#
# The API isn't part of Windows yet, so the script fetches Microsoft's
# Windows.Devices.Midi2 package at the version below, checks its SHA-256, and
# puts the package's x64 DLL and .pri beside one copy of the test binary, in
# the folder `api`. The test that needs the API runs from that copy, and the
# test that needs the API to be missing runs from a copy with nothing beside
# it, in `no-api`. Both folders stay on the PC, in hapto-midi-services-tests
# in the SSH user's home folder, and the next run replaces them.
#
# Needs Git for Windows' bash, curl, unzip and sha256sum here, and on the PC:
# - the Visual C++ runtime, which Microsoft's DLL needs;
# - an SSH server, whose shell may be cmd or PowerShell;
# - Windows MIDI Services in its default or Hybrid mode, with its service on.
#
#   HAPTO_MIDI_SERVICES_HOST=user@pc scripts/run-midi-services-tests.sh
set -euo pipefail

host=${HAPTO_MIDI_SERVICES_HOST:?set HAPTO_MIDI_SERVICES_HOST to the SSH destination of a PC with Windows 11 25H2 or later}
version=0.99.107-preview.15
release=inbox-preview-15
sha256=267a321f3d07ab4c6702684c674cf001f4198a91cc73d5d061dd03f160ff5c3f
package=Windows.Devices.Midi2.$version.nupkg
url=https://github.com/microsoft/MIDI/releases/download/$release/$package
remote=hapto-midi-services-tests

# The library's test binary, built here for x64, which the package's x64 DLL
# matches. Cargo prints its path with escaped backslashes.
exe=$(cargo test -p hapto-midi-devices --lib --no-run --locked \
    --target x86_64-pc-windows-msvc --message-format=json |
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -n 1)
exe=${exe//\\\\//}
if [[ $exe != *.exe || ! -f $exe ]]; then
    echo "cargo built no Windows test binary for hapto-midi-devices" >&2
    exit 1
fi

# The package's x64 DLL and .pri, kept in the target folder once checked.
store=$(dirname "$exe")/../../midi-services/$version
if [[ ! -f $store/Windows.Devices.Midi2.pri ]]; then
    mkdir -p "$store"
    curl -fsSL -o "$store/$package" "$url"
    echo "$sha256  $store/$package" | sha256sum --check --quiet
    unzip -q -j -o "$store/$package" \
        runtimes/win-x64/native/Windows.Devices.Midi2.dll \
        runtimes/win-x64/native/Windows.Devices.Midi2.pri -d "$store"
    rm "$store/$package"
fi

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$remote/api" "$stage/$remote/no-api"
cp "$exe" "$stage/$remote/api/tests.exe"
cp "$exe" "$stage/$remote/no-api/tests.exe"
cp "$store/Windows.Devices.Midi2.dll" "$store/Windows.Devices.Midi2.pri" "$stage/$remote/api/"
scp -q -r "$stage/$remote" "$host:"

# Runs one test from one folder, and counts it if it fails, so that every
# test runs.
failed=0
run() {
    ssh "$host" "$remote\\$1\\tests.exe --ignored --exact --nocapture --test-threads 1 midi_services::tests::$2" ||
        failed=$((failed + 1))
}
run api with_the_api_a_list_reads_through_windows_midi_services
run api a_midi_2_loopback_pair_is_listed_whole_once_in_each_direction
run no-api without_the_api_a_list_reads_through_winmm
if ((failed > 0)); then
    echo "$failed of the tests failed" >&2
    exit 1
fi
