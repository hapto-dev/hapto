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
# it, in `no-api`. The standalone app's test binary goes into `api` too, for
# its test of MIDI-CI through the app's own endpoint. Both folders stay on the
# PC, in hapto-midi-services-tests in the SSH user's home folder, and the next
# run replaces them.
#
# Needs Git for Windows' bash, curl, unzip, sha256sum and timeout here, and on
# the PC:
# - the Visual C++ runtime, which Microsoft's DLL needs;
# - an SSH server, whose shell may be cmd or PowerShell;
# - Windows MIDI Services in its default or Hybrid mode, with its service on;
# - an SSH user who is an administrator, because three tests restart the
#   MIDI service.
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

# Builds the library tests of crate $1 here for x64, which the package's x64
# DLL matches, and prints the binary's path. Cargo prints it with escaped
# backslashes.
tests_of() {
    local exe
    exe=$(cargo test -p "$1" --lib --no-run --locked \
        --target x86_64-pc-windows-msvc --message-format=json |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -n 1)
    exe=${exe//\\\\//}
    if [[ $exe != *.exe || ! -f $exe ]]; then
        echo "cargo built no Windows test binary for $1" >&2
        exit 1
    fi
    echo "$exe"
}
exe=$(tests_of hapto-midi-devices)
app=$(tests_of hapto-standalone)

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
cp "$app" "$stage/$remote/api/app-tests.exe"
cp "$store/Windows.Devices.Midi2.dll" "$store/Windows.Devices.Midi2.pri" "$stage/$remote/api/"
scp -q -r "$stage/$remote" "$host:"

# Runs one test from one folder, and counts it if it fails or takes more
# than five minutes, so that every test runs and a test that hangs ends. A
# first word of `own` runs one of the app's own endpoint's tests, and `app`
# one of the standalone app's.
failed=0
run() {
    local binary=tests module=midi_services::tests
    case $1 in
    own) module=midi_services::own::tests && shift ;;
    app) binary=app-tests module=endpoint::tests::services && shift ;;
    esac
    timeout 300 ssh "$host" "$remote\\$1\\$binary.exe --ignored --exact --nocapture --test-threads 1 $module::$2" ||
        failed=$((failed + 1))
}
run api with_the_api_a_list_reads_through_windows_midi_services
run api a_midi_2_loopback_pair_is_listed_whole_once_in_each_direction
run api a_virtual_midi_2_device_is_listed_by_its_active_blocks_and_follows_its_changes
run api a_note_sent_into_a_loopback_reaches_an_input_on_the_other_side_on_its_group
run api a_long_sysex_sent_into_a_loopback_reaches_an_input_whole
run api a_message_lands_at_the_frame_of_its_stamp
run api an_input_closes_and_opens_again_while_messages_flow_into_it
run api inputs_of_one_device_share_its_connection_until_the_last_closes
run api an_input_whose_device_leaves_is_closed_at_the_tick
run api what_an_output_sends_into_a_loopback_reaches_the_other_side_as_midi_2_on_its_group
run api a_sysex_longer_than_one_send_holds_reaches_the_other_side_whole
run api closing_an_output_ends_its_notes_and_pedals_on_their_group
run api an_output_that_closes_ends_its_notes_on_a_synth_that_is_behind
run api an_open_device_leaves_the_app_in_its_priority_class_through_either_api
run api a_port_of_an_open_interface_closes_at_once_beside_a_device_that_closes_slowly
run api an_input_and_an_output_of_one_endpoint_share_its_connection_until_both_close
run api an_endpoint_that_comes_back_opens_on_a_new_connection_while_an_old_one_is_held
run api each_packet_names_the_slot_of_the_input_that_it_came_from
run api a_send_to_one_slot_reaches_that_output_alone
run own api the_service_lists_the_endpoint_to_other_apps_and_the_apps_own_lists_leave_it_out
run own api another_app_discovers_the_endpoint_as_it_declares_itself
run own api a_stream_configuration_request_gets_one_notification_and_a_missing_block_none
run own api notes_reach_the_apps_input_and_what_the_app_sends_reaches_the_other_app
run own api a_second_endpoint_with_a_product_instance_id_that_one_has_is_refused_first
run own api an_endpoint_whose_id_the_service_cuts_is_left_out_of_the_apps_lists
run own api each_copys_id_stays_its_own_past_the_services_cut_and_a_kept_one_is_taken
run own api an_id_stays_taken_until_the_service_has_let_the_dropped_device_go
run own api a_new_endpoint_takes_a_gone_ones_place_while_that_is_still_held
run own api a_gone_endpoints_id_hides_no_other_apps_later_endpoint
run own api an_id_whose_device_never_opened_stays_taken_so_the_next_copys_is_tried
run own api a_discovery_of_every_block_first_gets_every_block
run app api midi_ci_sent_to_the_endpoint_gets_the_plugins_replies_on_the_endpoint
# Last, because they restart the MIDI service.
run own api after_the_service_restarts_the_endpoint_is_gone_and_is_made_again
run app api after_the_service_restarts_the_app_makes_its_endpoint_again_and_opens_it_at_once
run api an_input_opens_and_reads_again_after_the_service_restarts
run no-api without_the_api_a_list_reads_through_winmm
if ((failed > 0)); then
    echo "$failed of the tests failed" >&2
    exit 1
fi
