#!/usr/bin/env bash
# Runs the tests of the app's own audio clients that need a server to play
# through: PipeWire's node test, again under valgrind, and the app's test with
# `--audio pipewire`.
#
# They run against a PipeWire of the script's own, with a null sink as its
# audio output and WirePlumber to link the app's node to the sink, as a
# desktop's session manager does. The daemons use a runtime folder and a
# session bus of their own, so a PipeWire that the user runs is left alone.
# The arguments choose what cargo builds, and the linux lane passes its own
# so that the tests reuse its build. The app's test opens a window, so it
# needs an X server, and a dev host's run also needs the page's helper in the
# target folder.
#
# Needs PipeWire, WirePlumber, dbus-run-session and valgrind.
#
#   xvfb-run -a scripts/run-audio-server-tests.sh [cargo's package and feature arguments]
set -euo pipefail

if [[ -z ${HAPTO_AUDIO_SERVER_BUS:-} ]]; then
    HAPTO_AUDIO_SERVER_BUS=1 exec dbus-run-session -- "$0" "$@"
fi
if (($# == 0)); then
    set -- -p hapto-standalone --features hapto-standalone/pipewire
fi

XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_RUNTIME_DIR
unset PIPEWIRE_REMOTE PIPEWIRE_RUNTIME_DIR
servers=()
finish() {
    local status=$?
    if ((${#servers[@]})); then
        kill "${servers[@]}" 2>/dev/null || true
        wait "${servers[@]}" 2>/dev/null || true
    fi
    if ((status != 0)); then
        for log in "$XDG_RUNTIME_DIR"/*.log; do
            echo "== $log" >&2
            tail -n 30 "$log" >&2
        done
    fi
    rm -rf "$XDG_RUNTIME_DIR"
}
trap finish EXIT

# Calls the command that follows the number of seconds until it succeeds, and
# fails when it hasn't succeeded within those seconds.
retry() {
    local tries=$(($1 * 10))
    shift
    until "$@"; do
        tries=$((tries - 1))
        if ((tries == 0)); then
            echo "this never succeeded: $*" >&2
            return 1
        fi
        sleep 0.1
    done
}

sink_is_default() {
    pw-metadata 0 default.audio.sink 2>/dev/null | grep -q hapto-null-sink
}

pipewire > "$XDG_RUNTIME_DIR/pipewire.log" 2>&1 &
servers+=($!)
retry 10 test -S "$XDG_RUNTIME_DIR/pipewire-0"
pw-cli create-node adapter '{
    factory.name = support.null-audio-sink
    node.name = hapto-null-sink
    media.class = Audio/Sink
    audio.position = [ FL FR ]
    object.linger = true
}' > /dev/null
wireplumber > "$XDG_RUNTIME_DIR/wireplumber.log" 2>&1 &
servers+=($!)
retry 10 sink_is_default

echo "== PipeWire: the app's node"
cargo test "$@" --lib --locked -- --ignored device::pipewire

echo "== PipeWire: the app's node under valgrind, which reports a write to freed memory as the stream drops"
binary=$(cargo test "$@" --lib --locked --no-run --message-format=json |
    python3 -c '
import json, sys
for line in sys.stdin:
    message = json.loads(line)
    if (
        message.get("reason") == "compiler-artifact"
        and message["target"]["name"] == "hapto_standalone"
        and message.get("executable")
    ):
        print(message["executable"])
')
valgrind -q --error-exitcode=1 "$binary" --ignored --test-threads=1 device::pipewire

echo "== PipeWire: the app"
HAPTO_TEST_AUDIO=pipewire cargo test "$@" --test app --locked
