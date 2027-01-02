# Decision index

This index maps each decision and rule of the decision record
([decisions.md](decisions.md)) to the code and tests
behind it. Look an id up here to go from a decision to its code; the record says
why, and [decision-history.md](decision-history.md) how it was reached. Code and
its comments carry no ids. Each heading is the title of the matching section of
the record, and each entry opens with a link to that section.

Each line names a file and the items in it (a function, type, method, field or
test, by name; "module" for the file's own doc), and stays one line, since
`scripts/check-decision-index.py` reads it whole. The script fails CI when a
listed file or item no longer exists, or when an id in the record is missing
here. An id with nothing built for it yet says "no code site". When code moves,
move its line here; when a decision gains code, add one.

## Decisions

### D1. A plugin's own write and the host

[Record section](decisions.md#d1-a-plugins-own-write-and-the-host)

- `crates/host/src/cabi/abi.rs`: `RESTART_VALUES`
- `crates/host/src/engine/mod.rs`: `Engine::tell_host`
- `crates/params/src/origin.rs`: `Origin`
- `crates/params/src/program.rs`: `ProgramParams`
- `crates/params/src/ui.rs`: module, `UiParams::edit`, `Edit`
- test `crates/host/src/vst3/tests.rs`: `values_that_move_while_no_handler_is_linked_are_told_to_the_next_one`
- test `crates/params/tests/writes.rs`: module, `a_user_write_inside_a_program_edit_starts_from_the_edits_value`, `a_sync_from_another_thread_asks_for_a_rescan_and_opens_nothing`

### D2. Undo's before-state on mid-gesture enrollment

[Record section](decisions.md#d2-undos-before-state-on-mid-gesture-enrollment)

- `crates/params/src/events.rs`: `GestureRecord::before`
- `crates/params/src/ui.rs`: module, `ParamGesture::user_before`
- `crates/params/src/value.rs`: `State`, `State::replaced_in_gesture`, `Value`
- `crates/undo/src/enroll.rs`: module, `History::enroll_param`, `History::enroll`
- test `crates/params/tests/writes.rs`: module
- test `crates/undo/tests/enroll.rs`: module, `a_gesture_open_at_enrollment_records_from_its_open_value`, `a_plain_value_gesture_records_from_its_first_open_after_what_came_before`

### D3. Undo during a replay

[Record section](decisions.md#d3-undo-during-a-replay)

- `crates/undo/src/history.rs`: module, `History`
- test `crates/undo/src/history/tests.rs`: `a_request_made_during_a_replay_is_refused_and_the_cursor_moves_once`

### D4. Unknown parameter ids in a loaded block

[Record section](decisions.md#d4-unknown-parameter-ids-in-a-loaded-block)

- `crates/host/src/state.rs`: module, `SavedState::last`, `LastLoad::unknown`, `SavedState::save`, `SavedState::load`
- test `crates/host/tests/state.rs`: module, `unknown_keys_are_kept_saved_after_the_declared_and_replaced_by_the_next_load`, `a_load_with_no_unknown_keys_empties_the_kept_set`

### D5. Reading blocks saved by the C++ Seam

[Record section](decisions.md#d5-reading-blocks-saved-by-the-c-seam)

- no code site

### D6. A participant that registers after a restore

[Record section](decisions.md#d6-a-participant-that-registers-after-a-restore)

- `crates/session/src/session.rs`: `State::answered`, `Session::restore`
- `crates/session/src/ui.rs`: `SessionUi::register`
- test `crates/session/tests/session.rs`: `a_late_participant_the_newest_restore_lacked_is_reset_once`

### D7. Restore neutrality for undo

[Record section](decisions.md#d7-restore-neutrality-for-undo)

- `crates/session/src/lib.rs`: module
- `crates/undo/src/history.rs`: `History::observe_clock`
- `crates/undo/src/lib.rs`: module
- test `crates/undo/tests/restore.rs`: module

### D8. The history bound

[Record section](decisions.md#d8-the-history-bound)

- `crates/undo/src/enroll.rs`: `ParamStep`, `ValueStep`
- `crates/undo/src/eq.rs`: `undo_by_eq`, `undo_by_fields`
- `crates/undo/src/history.rs`: module, `STEP_OVERHEAD`, `booked`
- `crates/undo/src/lib.rs`: `Bound`
- `crates/undo/src/list.rs`: `InsertStep`, `RemoveStep`, `ClearStep`
- `crates/undo/src/size.rs`: module, `UndoSize`
- test `crates/undo/src/history/tests.rs`: `a_step_books_its_values_plus_32_once_and_pruning_drops_whole_entries`, `a_scope_whose_entry_is_pruned_away_starts_a_new_one`
- test `crates/undo/tests/bound.rs`: module, `eight_hundred_parameter_drags_keep_what_the_default_bound_implies`, `eight_hundred_edits_of_a_small_value_keep_what_the_default_bound_implies`, `eight_hundred_edits_of_a_64_kib_value_stay_under_the_bound`, `eight_hundred_removals_of_64_kib_elements_stay_under_the_bound`, `a_clear_books_every_element_it_took`
- test `crates/undo/tests/list.rs`: `a_clear_books_every_element_it_holds`

### D9. Sequential consistency of the learn dispatch table

[Record section](decisions.md#d9-sequential-consistency-of-the-learn-dispatch-table)

- `Cargo.toml`: `[workspace.dependencies]`
- `crates/learn/src/lib.rs`: module
- `crates/learn/src/snapshot.rs`: module

### D10. Learn over MIDI 2.0

[Record section](decisions.md#d10-learn-over-midi-20)

- `crates/learn/src/lib.rs`: module
- `crates/learn/src/parse.rs`: module
- `crates/learn/src/scale.rs`: module
- test `crates/learn/src/scale.rs`: `a_midi_1_controller_reads_the_same_in_a_hosts_midi_2_translation`, `linear_midi_2_values_stay_within_a_bound_of_centre_anchoring`
- test `crates/learn/tests/dispatch.rs`: module, `seven`, `midi_2_values_read_linearly_and_assignable_controllers_are_nrpns`

### D11. A drag's close and a restore that landed during it

[Record section](decisions.md#d11-a-drags-close-and-a-restore-that-landed-during-it)

- `crates/params/src/ui.rs`: `UiState::close`
- `crates/params/src/value.rs`: `Value::close`
- `crates/undo/src/enroll.rs`: module
- test `crates/params/tests/writes.rs`: module, `the_close_writes_nothing_so_a_host_write_during_the_drag_stands`
- test `crates/undo/tests/enroll.rs`: module, `a_gesture_is_one_step_and_a_host_write_during_it_never_joins`
- test `crates/undo/tests/restore.rs`: `a_parameter_drag_across_a_restore_keeps_its_before_and_the_restore_stands`

### D12. Host step metadata for a stepped range

[Record section](decisions.md#d12-host-step-metadata-for-a-stepped-range)

- `adapters/juce/HaptoPluginProcessor.cpp`: `PluginProcessor`
- `crates/host/src/cabi/abi.rs`: `KIND_CONTINUOUS`
- `crates/host/src/cabi/mod.rs`: `param_info`
- `crates/host/src/vst3/component/controller.rs`: `Component::getParameterInfo`
- `crates/host/src/vst3/mod.rs`: module
- `crates/params/src/meta.rs`: module, `Kind::steps`, `Kind::is_discrete`
- test `crates/params/tests/meta.rs`: module, `only_bool_and_choice_are_discrete`

### D13. When a session restore applies

[Record section](decisions.md#d13-when-a-session-restore-applies)

- `crates/session/src/lib.rs`: module, `Participant::apply`
- `crates/session/src/session.rs`: `Session::restore`
- `crates/undo/src/lib.rs`: module
- test `crates/session/tests/session.rs`: module, `a_restore_stores_every_section_at_once_and_applies_on_a_later_tick`
- test `crates/undo/tests/restore.rs`: module, `an_undo_between_a_loads_writes_and_its_store_replays_nothing`, `steps_recorded_between_a_store_and_its_apply_are_dropped_at_completion`

### D14. A participant whose apply fails

[Record section](decisions.md#d14-a-participant-whose-apply-fails)

- `crates/learn/src/mappings/session.rs`: `Learn::restore`
- `crates/session/src/lib.rs`: module, `Participant::apply`
- `crates/session/src/ui.rs`: `UiState::apply`
- test `crates/learn/tests/saved.rs`: `a_section_of_another_schema_is_refused_and_clears_the_routing`
- test `crates/session/tests/session.rs`: module, `a_failed_or_panicking_apply_keeps_its_state_and_raw_section_and_the_others_apply`, `a_failed_apply_does_not_hold_its_participant`, `a_failed_late_apply_keeps_the_raw_section_and_the_registration_stands`

### D15. The page's state after its own write

[Record section](decisions.md#d15-the-pages-state-after-its-own-write)

- `crates/bridge/src/lib.rs`: module
- `crates/bridge/src/dispatcher.rs`: `Dispatcher::answer`
- test `crates/bridge/tests/dispatcher.rs`: `every_set_and_gesture_end_is_answered_changed_or_not`, `a_set_is_snapped_and_answered_with_the_snapped_value`

### D16. Where the WebView pieces live

[Record section](decisions.md#d16-where-the-webview-pieces-live)

- `crates/webview/Cargo.toml`: module
- `crates/webview/build.rs`: module, `SYSTEMS`
- `crates/testkit/src/systems.rs`: module, `assert_target_tables_match`
- test `crates/webview/src/lib.rs`: `the_dependency_tables_name_the_systems_that_the_build_script_lists`
- test `crates/testkit/src/systems.rs`: `tables_that_name_the_listed_systems_in_any_order_agree`, `a_table_for_a_system_that_is_not_listed_fails`, `a_listed_system_with_no_table_fails`, `an_empty_list_fails`
- `scripts/check-core-deps.py`: `LAYERS`

### D17. Learning notes

[Record section](decisions.md#d17-learning-notes)

- `crates/learn/src/capture.rs`: `Takes`, `NOTE`
- `crates/learn/src/lib.rs`: module
- `crates/learn/src/mappings.rs`: `Learn::arm`
- `crates/learn/src/parse.rs`: module, `parse`
- `crates/learn/src/source.rs`: `Control::Note`
- test `crates/learn/tests/capture.rs`: `a_note_arm_learns_a_note_on_and_never_a_note_off`
- test `crates/learn/tests/dispatch.rs`: module, `a_note_on_writes_its_velocity_and_a_note_off_writes_nothing`

### D18. Earlier in-house code

[Record section](decisions.md#d18-earlier-in-house-code)

- no code site

### D19. The restore counter and the applying mark

[Record section](decisions.md#d19-the-restore-counter-and-the-applying-mark)

- `crates/params/src/clock.rs`: module, `MARKS`, `RestoreWriter::applying`, `ApplyingGuard`, `RestoreReader::applying`
- `crates/params/src/lib.rs`: module
- `crates/session/src/lib.rs`: module
- `crates/session/src/session.rs`: `Session::new`, `Session::restore`
- `crates/session/src/ui.rs`: `SessionUi::tick`
- `crates/undo/src/lib.rs`: module
- test `crates/params/tests/clock.rs`: module, `the_applying_mark_belongs_to_the_thread_that_took_it`, `a_mark_on_one_clock_is_not_a_mark_on_another`
- test `crates/session/tests/session.rs`: module, `the_session_writes_the_restore_clock`
- test `crates/undo/tests/restore.rs`: module

### D20. The window between a restore's store and its apply

[Record section](decisions.md#d20-the-window-between-a-restores-store-and-its-apply)

- `crates/host/src/state.rs`: `SavedState::load`
- `crates/params/src/clock.rs`: module, `RestoreReader::stamp`, `Stamped`
- `crates/params/src/events.rs`: `GestureRecord::stamp`
- `crates/params/src/program.rs`: `ProgramParams::load`, `Load`
- `crates/params/src/ui.rs`: `GestureRecords::take`
- `crates/session/src/lib.rs`: module
- `crates/session/src/session.rs`: `Session::restore`
- `crates/session/src/ui.rs`: `SessionUi::tick`
- `crates/undo/src/enroll.rs`: `Enrolled::poll`, `History::tick`
- `crates/undo/src/history.rs`: `State::seen`, `History::entries`, `History::undo`, `History::observe_clock`
- `crates/undo/src/lib.rs`: module
- test `crates/params/tests/clock.rs`: module
- test `crates/params/tests/writes.rs`: `a_step_carries_the_restore_stamp_at_its_close`
- test `crates/session/tests/session.rs`: `a_pass_that_left_a_busy_participant_owed_is_not_completed`
- test `crates/undo/src/history/tests.rs`: `a_replay_stops_before_its_next_write_when_a_restore_is_stored`
- test `crates/undo/tests/restore.rs`: module, `history_from_before_a_restore_is_cleared_and_never_replays`, `steps_recorded_between_a_store_and_its_apply_are_dropped_at_completion`, `the_step_after_a_plain_value_gesture_across_a_restore_starts_from_the_restored_value`, `list_verbs_made_after_a_reset_an_apply_or_a_restore_undo_as_usual`, `plain_value_writes_coalesce_only_within_one_stamp`, `the_listing_counter_reads_the_clock`

### D21. What a learn binding records of its MIDI source

[Record section](decisions.md#d21-what-a-learn-binding-records-of-its-midi-source)

- `crates/learn/src/lib.rs`: module
- `crates/learn/src/saved.rs`: module
- `crates/learn/src/source.rs`: module, `Source`
- `crates/learn/src/table.rs`: module
- test `crates/learn/src/table.rs`: `the_lookup_finds_what_a_scan_finds`
- test `crates/learn/tests/dispatch.rs`: module, `groups_and_channels_stay_apart_and_any_matches_every_one`
- test `crates/learn/tests/saved.rs`: module, `the_section_is_schema_1_sorted_by_key_with_the_identity_curve_left_out`

### D22. Controllers reaching learn in VST3

[Record section](decisions.md#d22-controllers-reaching-learn-in-vst3)

- `crates/host/src/vst3/component/midi.rs`: module, `Proxy`, `Proxy::fill`, `GridProxy`, `GridProxy::rank`, `read_controllers`, `read_point`, `GridProxy::message`, `Proxy::text`, `Proxy::parse`
- `crates/host/src/vst3/component/pool.rs`: module, `POOL`, `Pool`, `Pool::sync`, `Pool::reconcile`, `Pool::report`, `Pool::bind_reported`, `Pool::read`, `Pool::free`, `Pool::waits`, `Pool::controller`, `Slot`, `PoolProxy`, `Assignable`, `Sources`, `Sources::of`, `Reported`, `Changed`
- `crates/host/src/vst3/component/mapping.rs`: module, `Component::getMidi1ControllerAssignments`, `Component::getMidi2ControllerAssignments`, `Component::onLiveMidi2ControllerInput`, `Component::midi2_list`, `midi1_list`, `write_list`
- `crates/host/src/engine/mod.rs`: `Restart`, `HostLink`, `Engine::sync_controllers`, `Engine::read_learn`, `Engine::pool_full`
- `crates/host/src/vst3/component.rs`: `Handler`, `Handler::sync_controllers`
- `crates/host/src/faults.rs`: `Fault::PoolFull`
- `crates/host/src/parts.rs`: `Driver::learn`
- `crates/host/src/vst3/component/controller.rs`: `Component::getParameterCount`, `Component::getParameterInfo`, `Component::plainParamToNormalized`
- `crates/host/src/engine/process.rs`: `MidiIn`, `MidiIn::push_ranked`, `Rank`, `Role`, `Arrivals`, `end_notes_first`, `fill`
- test `crates/host/src/vst3/tests/midi.rs`: `a_controller_comes_through_its_proxy_as_midi_1_upgraded_and_before_a_note_at_its_frame`, `every_channel_s_controllers_map_to_hidden_proxies_listed_after_the_plugin_s_own`, `the_grid_follows_the_plugin_s_own_parameters_under_ids_of_its_own`, `a_host_claiming_more_than_the_block_has_room_for_is_read_as_far_as_there_is_room`, `a_parameter_s_address_comes_before_its_data_entry_at_one_frame_whatever_the_queues_order`, `a_data_entry_s_high_byte_comes_before_its_low_byte_at_one_frame_whatever_the_queues_order`, `a_bend_range_set_and_then_closed_with_the_null_number_at_one_frame_arrives`, `two_parameters_set_and_closed_with_the_null_number_at_one_frame_arrive`, `an_assignable_parameter_closed_with_the_null_number_at_one_frame_arrives`, `a_value_that_comes_with_the_null_number_a_block_after_its_address_arrives`, `a_null_number_before_an_address_at_one_frame_leaves_the_parameter_selected`, `the_null_number_comes_after_every_data_entry_at_its_frame`, `a_reset_comes_before_what_is_set_at_its_frame`, `a_controller_s_high_byte_comes_before_its_low_byte_at_one_frame_whatever_the_queues_order`, `a_note_that_ends_at_a_controller_s_frame_ends_before_it`, `a_note_ends_before_another_channel_s_controller_in_the_block_that_it_starts_in`, `a_note_that_ends_at_a_reset_s_frame_ends_before_the_pedal_there`, `a_note_that_starts_and_ends_at_a_controller_s_frame_keeps_its_order`, `notes_with_no_controller_at_their_frame_keep_the_host_s_order`, `a_proxy_shows_its_midi_value_as_text_and_reads_one_back`, `a_proxy_s_value_is_the_same_plain_and_normalized`
- test `crates/host/src/vst3/tests/groups.rs`: `a_note_ends_before_a_controller_though_another_group_strikes_its_key_there`
- test `crates/host/src/engine/process/tests.rs`: `packets_handed_over_out_of_order_reach_the_block_in_time_order_and_at_one_frame_as_they_came`, `a_packet_pushed_first_goes_before_the_rest_at_its_frame_and_never_to_an_earlier_one`, `a_high_byte_goes_before_a_low_byte_at_its_frame_whatever_order_they_come_in`, `a_queue_s_first_point_at_a_frame_goes_before_any_queue_s_second`
- test `examples/synth/tests/host.rs`: `a_note_that_ends_as_the_pedal_goes_down_fades`
- `crates/params/src/host_id.rs`: `RESERVED_HOST_IDS`
- `crates/params/src/lib.rs`: module
- `crates/params/src/set.rs`: `DeclError::ReservedHostId`
- test `crates/params/tests/set.rs`: `a_key_whose_host_id_is_reserved_or_taken_is_refused`, `the_reserved_range_is_pinned_at_both_edges`
- test `crates/host/src/vst3/component/pool/tests.rs`: module, `the_host_names_an_assignable_controller_by_its_bank_and_index`, `a_registered_controller_names_none`, `a_slot_s_word_holds_its_state_and_its_controller`, `a_mapping_s_controller_is_bound_and_let_go_when_the_mapping_goes`, `a_slot_let_go_is_bound_again_only_after_the_host_reads_the_list`, `a_controller_reported_while_armed_waits_until_learn_captures_it_or_is_disarmed`, `a_captured_controller_is_let_go_with_its_mapping_even_while_learn_is_armed`, `a_controller_that_no_mapping_takes_and_no_armed_learn_captures_is_ignored`, `a_mapping_on_any_channel_binds_each_channel_as_the_host_reports_it`, `a_controller_reported_while_armed_is_kept_by_a_mapping_on_any_channel`, `a_full_pool_counts_once_until_it_has_room`, `a_full_pool_gives_a_controller_kept_for_armed_learn_to_the_one_reported_next`, `a_full_pool_takes_a_slot_that_no_mapping_keeps_before_one_kept_for_armed_learn`, `the_pool_s_proxies_follow_the_grid_s_in_the_reserved_range`, `a_full_pool_binds_a_new_mapping_only_once_the_host_has_read_the_list`, `a_read_that_frees_a_slot_makes_the_next_sync_bind_what_waited`
- test `crates/host/src/vst3/tests/learn.rs`: module, `the_grid_is_listed_through_imidimapping2_as_through_imidimapping`, `a_controller_reported_while_learn_is_armed_gets_a_proxy_and_is_learned`, `a_controller_reported_while_armed_is_let_go_at_the_tick_after_learn_is_disarmed`, `a_controller_that_no_mapping_takes_and_no_armed_learn_captures_gets_no_proxy`, `a_mapping_s_controller_is_listed_for_the_host_and_again_after_a_load`, `a_load_before_the_first_tick_is_listed_at_that_tick`, `a_mapping_on_any_channel_gets_a_proxy_on_each_channel_the_host_reports`, `a_mapping_on_a_group_past_the_plugin_s_gets_no_proxy_and_tells_the_host_nothing`, `an_nrpn_learned_through_the_grid_gets_a_proxy_too`, `mappings_past_the_pool_s_room_count_one_fault_until_it_has_room`, `a_list_read_with_a_count_that_no_longer_matches_writes_nothing`, `a_point_for_a_proxy_that_carries_nothing_plays_nothing`, `a_slot_bound_again_plays_the_controller_it_carries_now`, `the_pool_s_proxies_follow_the_registered_controllers_and_a_read_still_frees_a_slot`
- test `crates/host/src/engine/tests/told.rs`: `a_mapping_of_an_assignable_controller_has_only_a_host_that_routes_controllers_read_them_again`

### D23. How the processor sends MIDI

[Record section](decisions.md#d23-how-the-processor-sends-midi)

- test `crates/midi/tests/send.rs`: `a_sysex_goes_out_whole_or_not_at_all`
- `crates/midi/src/midi.rs`: `MidiOut::send`, `named`, `MidiOut::thru`, `Midi::packets`
- test `crates/host/tests/cabi_midi.rs`: `midi_1_thru_comes_back_changed_where_the_upgrade_and_downgrade_say`
- test `examples/midi-probe/tests/probe.rs`: `a_clock_and_a_key_struck_twice_come_back_out_as_sent`
- test `crates/midi/tests/block.rs`: `a_note_its_host_named_goes_out_under_the_hosts_id_and_one_made_up_under_none`
- `crates/host/src/audio.rs`: `Block`
- `crates/host/src/engine/process.rs`: `pieces`
- `crates/host/src/engine/process.rs`: `keep`, `fill`, `Arrivals::take`, `Engine::process`
- test `crates/host/src/engine/process/tests.rs`: `a_block_of_no_frames_keeps_its_midi_for_the_next_block_at_frame_0_ahead_of_its_own`, `a_parameter_number_kept_from_a_block_of_no_frames_keeps_its_data_entry`, `kept_midi_shares_the_next_block_s_room_and_its_drops_travel_with_it`, `a_panic_while_a_block_of_no_frames_hands_its_midi_over_keeps_none_of_it`, `a_panic_while_a_block_takes_its_midi_never_plays_the_kept_midi_again`
- test `crates/host/tests/cabi_midi.rs`: `a_note_off_in_a_block_of_no_frames_ends_its_note_at_the_next_block_s_first_frame`, `a_reset_asked_meanwhile_runs_before_the_kept_midi`, `an_activation_drops_the_midi_a_block_of_no_frames_kept`, `a_block_of_no_frames_before_an_activation_keeps_nothing`, `a_block_of_no_frames_on_one_thread_plays_in_the_next_block_on_another`, `an_activation_that_replaces_a_live_processor_drops_the_kept_midi`, `a_plugin_that_sends_midi_without_declaring_it_is_told_by_a_fault`
- test `crates/host/tests/alloc_gate.rs`: `a_block_of_no_frames_and_the_block_after_it_through_the_c_interface_do_not_allocate`
- test `crates/host/src/vst3/tests/midi.rs`: `a_pedal_released_in_a_flush_reaches_the_next_block_at_its_first_frame`, `with_midi_kept_from_a_flush_the_controllers_still_leave_a_note_off_its_room`, `a_flush_lands_its_parameter_at_once_and_its_pedal_at_the_next_block`, `a_flush_with_more_than_the_room_holds_counts_the_rest_in_the_next_block`, `a_flush_before_an_activation_lands_its_parameter_and_keeps_no_midi`
- `crates/midi/src/spans.rs`: module, `Spans`, `Spans::new`, `Span`
- `crates/host/src/spans.rs`: module, `Block::spans`
- `crates/audio/src/audio.rs`: `Audio::split_at`
- `crates/midi/src/midi.rs`: `MidiList::read`, `MidiList::between`, `Midi`, `Midi::between`, `MidiOut`
- test `crates/host/tests/spans.rs`: module, `spans_cover_the_block_once_with_every_message_where_it_arrived`, `a_clock_inside_a_span_is_in_its_packets_and_cuts_no_span`, `thru_sent_once_before_the_spans_keeps_each_packet_at_its_frame`
- `crates/host/src/lib.rs`: module
- `crates/ump/src/lib.rs`: `EventList::as_mut_slice`, `EventList::add_dropped`
- test `crates/host/src/engine/process/tests.rs`: `each_piece_gets_its_own_events_and_what_it_sends_lands_at_the_block_s_frames`, `a_block_of_one_piece_hands_its_events_on_and_the_next_starts_clean`, `what_a_piece_sends_past_its_end_goes_at_its_last_frame`

### D24. Answering MIDI-CI

[Record section](decisions.md#d24-answering-midi-ci)

- `crates/ci/src/muid.rs`: `Muid`, `Muid::from_random`, `Muid::is_reserved`, `Renewal`
- test `crates/ci/src/muid.rs`: `a_seed_of_zero_still_gives_new_muids`
- `crates/ci/src/read.rs`: module, `Message::read`
- `crates/ci/src/responder.rs`: `Responder`, `Responder::new`, `Responder::receive`, `Responder::invalidate`, `Responder::invalidated`, `Responder::discovery`, `Responder::announce`, `Responder::announce_on`, `Responder::announcement`, `ANNOUNCED`, `announced_hash`
- `crates/ci/src/responder/peers.rs`: module, `Peers`, `Peers::remember`, `PEERS`
- `crates/host/src/engine/midi_ci.rs`: module, `takes_part_in_midi_ci`, `CiQueues`, `CiQueues::status`, `CiQueues::clear_changes`, `CiQueues::send_replies`, `CiQueues::reply_room`, `CiMain::tick`, `To`, `Ports`, `tag`, `reply_offset`, `rest_of_reply`, `CiLists`, `before_process`
- `crates/host/src/engine/midi_ci/outbox.rs`: `Outbox::destination`, `Outbox::heard`
- `crates/host/src/engine/midi_ci/take.rs`: module, `Taking`, `take_ci`, `short_starts`
- `crates/host/src/engine/mod.rs`: `HostLink::ANSWERS_MIDI_CI`, `HostLink::MIDI_CI_REPLY_BUDGET`, `Engine::set_midi_ci`, `Engine::midi_out_room`
- `crates/host/src/boundary/queue.rs`: `Queue::drain_while`
- `crates/host/src/engine/process.rs`: `pieces`, `install`, `fill`, `keep`, `Arrivals`, `MidiIn::push_from`, `Engine::process_routed`, `out_room`
- `crates/host/src/standalone.rs`: `Link`, `StandaloneBlock`, `StandaloneBlock::with_midi_ci`, `StandaloneAudio::process_routed`, `Port`, `ReplyTo`, `Sent`, `Sent::own`, `Sent::replies`
- `crates/standalone/src/routes.rs`: module, `Routes`, `Routes::set`, `Routes::store`, `Routes::send`, `port`, `pairs_to_open`, `opens`, `own`, `Paired`, `Pair`, `pairs`, `pair_of`, `RepliesSaid`, `RepliesSaid::lines`, `replies_line`
- `crates/standalone/src/midi.rs`: `Midi::for_plugin`, `Midi::with_midi_ci`, `Midi::follow_all`, `Midi::follow_inputs`, `Midi::follow_outputs`, `Midi::paired_outputs`, `Midi::plan`, `Midi::route`
- `crates/standalone/src/routing.rs`: `MidiCiOutputs`
- `crates/standalone/src/lib.rs`: `App::with_midi_ci_outputs`
- `crates/standalone/src/gate.rs`: `Callback::app_with_routed_midi`
- `crates/standalone/src/block.rs`: `Render::render_routed`, `Player::with_routes`
- `crates/standalone/src/app.rs`: `run`, `start_audio`
- `crates/host/src/au/host.rs`: `Host`
- `crates/host/src/au/render.rs`: `play`
- `crates/host/src/au/midi_out.rs`: `sends_midi`, `Callbacks::is_set`
- `crates/host/src/cabi/abi.rs`: `MIDI_CI`, `MIDI_CI_EVENTS`
- `crates/host/src/cabi/juce.rs`: `juce_settings`
- `crates/host/src/cabi/test_host.rs`: `TestHost::set_midi_ci`
- `adapters/juce/HaptoPluginProcessor.cpp`: `processBlock`
- test `crates/ci/tests/messages.rs`: `a_muid_keeps_its_edges`
- test `crates/ci/tests/responder_details.rs`: `a_reply_to_discovery_says_how_large_a_sysex_its_sender_takes`, `the_replies_to_its_discovery_push_no_initiator_out_that_sent_one`
- test `crates/ci/tests/responder.rs`: `a_collision_before_the_muid_is_used_takes_a_new_one_and_replies_with_it`, `a_collision_after_the_muid_is_used_invalidates_it_and_announces_the_new_one`, `a_collision_resolves_on_the_group_of_the_discovery_that_collided`, `an_echo_and_a_message_for_another_device_get_no_reply`, `an_invalidate_muid_for_the_responder_takes_a_new_one_and_sends_a_discovery_from_it`, `a_muid_that_only_an_invalidate_muid_carried_is_still_unused`, `a_collision_with_the_muid_that_its_discovery_announced_invalidates_it`, `the_echo_of_its_own_discovery_gets_nothing_and_keeps_the_muid`, `the_replies_to_its_discovery_get_nothing`, `an_invalidate_muid_from_the_broadcast_muid_still_gives_the_responder_a_new_muid`, `an_invalidate_muid_for_the_responder_from_its_own_muid_still_gives_it_a_new_muid`, `a_late_echo_from_a_muid_that_it_has_given_up_gets_nothing`, `a_late_echo_gets_nothing_after_the_device_announces_itself_many_times`, `a_discovery_like_its_own_from_a_muid_that_it_never_sent_one_from_is_a_collision`, `a_device_that_starts_announces_its_muid_on_its_first_group_and_so_uses_it`, `two_devices_on_one_port_each_announce_once_and_reply_once_to_the_other`, `two_models_that_took_one_muid_from_the_same_bits_settle_on_two`, `a_device_that_shuts_down_invalidates_its_muid`
- test `crates/host/src/engine/midi_ci/tests.rs`: module, `a_taken_message_keeps_its_first_packets_port_across_blocks`, `a_packet_past_the_ports_is_on_port_0`, `a_reply_comes_out_of_its_queue_with_its_destination`, `the_destinations_stop_at_their_room`, `a_message_to_the_broadcast_muid_goes_to_every_port`, `a_midi_ci_message_split_across_two_blocks_is_taken_whole`, `a_real_time_message_inside_midi_ci_stays_in_the_block_and_doesn_t_end_it`, `another_message_on_the_group_ends_midi_ci_and_the_rest_of_it_is_dropped`, `other_sysex_and_midi_ci_on_another_group_stay_in_the_block`, `a_first_packet_of_fewer_than_three_bytes_is_read_on_through_the_next`, `a_packet_that_doesn_t_fit_the_inbox_drops_the_rest_of_its_message`, `a_block_continues_while_midi_ci_waits_for_the_tick_or_its_replies_wait_for_a_block`, `a_burst_of_replies_goes_out_at_most_the_budget_a_block_and_each_reply_that_fits_in_one`, `a_reply_longer_than_the_budget_goes_out_over_blocks_and_reads_back_whole`, `a_reply_sent_over_several_blocks_keeps_its_destination_in_each`, `without_a_budget_one_block_sends_every_reply_that_waits`, `a_block_keeps_room_for_the_most_replies_that_it_sends`, `the_first_tick_after_a_block_with_midi_ci_announces_the_plugin_to_every_port_once`, `a_collision_in_the_first_block_gets_a_reply_from_a_new_muid_and_then_the_discovery`
- test `crates/host/src/boundary/queue.rs`: `a_drain_that_stops_leaves_the_rest_in_order_and_their_slots_taken`
- test `crates/host/tests/midi_ci.rs`: `a_plugin_with_an_identity_receives_every_sysex_but_midi_ci`, `a_new_processor_receives_none_of_the_old_one_s_changes_and_the_report_still_goes_out`, `midi_ci_past_the_inbox_s_room_is_dropped_and_the_next_message_is_read`, `a_block_continues_until_the_replies_to_its_midi_ci_go_out`, `a_host_that_doesn_t_set_the_flag_gets_no_replies_and_its_processor_receives_midi_ci`, `a_burst_of_replies_goes_out_whole_in_one_block_through_the_c_interface`, `the_juce_settings_declare_midi_out_for_a_plugin_with_an_identity_that_takes_midi`, `a_midi_ci_message_split_across_two_blocks_is_read`, `a_reply_past_4096_bytes_goes_out_as_a_nak`, `an_invalidate_muid_for_the_plugin_gets_a_discovery_from_its_new_muid`, `a_plugin_announces_itself_once_after_its_first_block_that_carries_midi_ci`, `the_replies_to_the_first_block_s_midi_ci_go_out_ahead_of_the_plugin_s_discovery`
- test `crates/host/tests/standalone_midi_ci.rs`: module, `each_reply_goes_to_the_port_that_its_inquiry_came_on`, `a_message_keeps_the_port_of_its_first_packet`, `a_report_of_the_plugins_own_change_goes_to_every_port`, `a_block_not_marked_for_midi_ci_gets_no_reply_and_its_processor_receives_midi_ci`, `a_message_in_a_block_of_no_frames_keeps_its_port`, `a_block_not_marked_after_one_that_sent_replies_sends_only_the_plugins_own`, `a_report_of_the_plugins_own_change_ahead_of_a_reply_goes_to_every_port`, `the_report_of_one_initiators_set_profile_on_goes_to_every_port`, `the_discovery_after_an_invalidate_muid_goes_to_every_port`, `the_plugins_discovery_at_start_goes_to_every_port_after_its_first_block_marked_for_midi_ci`
- test `crates/host/tests/alloc_gate.rs`: `midi_ci_through_the_standalone_exporter_with_ports_does_not_allocate`
- test `crates/standalone/src/routes/tests.rs`: module, `a_reply_goes_to_the_output_paired_with_its_inquirys_input_and_no_other`, `a_reply_keeps_its_inputs_port_behind_many_messages_from_another_input`, `a_reply_to_an_input_that_pairs_with_no_output_goes_nowhere`, `the_plugins_discovery_at_start_reaches_each_paired_output_once`, `a_report_of_the_plugins_own_change_reaches_each_paired_output_once`, `the_report_of_one_initiators_set_profile_on_reaches_both_initiators_outputs`, `every_paired_output_is_named_once`, `each_inputs_port_finds_the_output_that_it_pairs_with`, `an_output_that_pairs_with_an_open_input_opens_whatever_the_filter_says`, `an_output_open_for_the_replies_alone_gets_none_of_the_plugins_own_midi`, `each_open_input_pairs_with_the_open_output_of_its_port`, `a_line_says_where_an_inputs_replies_go_or_why_they_go_nowhere`, `the_line_about_an_inputs_replies_comes_once_for_each_change`, `a_plugin_with_an_identity_that_takes_midi_gets_the_apps_midi_for_midi_ci`, `by_default_every_pair_opens_though_the_outputs_filter_passes_none`, `a_refused_pair_stays_closed_and_its_midi_ci_gets_no_reply_and_no_processor`, `a_refused_pair_that_the_outputs_filter_opens_gets_the_plugins_midi_and_no_reply`, `the_filter_of_midi_ci_outputs_is_called_with_a_pair_that_appears_later`, `a_change_of_routes_takes_the_next_block`, `without_routes_every_output_gets_all_that_the_plugin_sends`
- test `crates/standalone/src/tests.rs`: `what_the_builder_says_reaches_the_apps_filters`
- test `crates/standalone/src/midi.rs`: `a_plugin_that_replies_but_sends_no_midi_gets_a_writer_for_its_replies`, `a_stream_that_stops_leaves_no_route`
- test `crates/standalone/tests/alloc_gate.rs`: `the_apps_callback_with_midi_ci_replies_routed_does_not_allocate`
- test `crates/learn/tests/dispatch.rs`: `every_packet_reaches_the_processor_untouched_and_in_order`
- test `examples/midi-probe/tests/midi_ci.rs`: module, `the_probe_passes_every_check_of_the_conformance_suite`
- test `crates/host/src/au/tests/midi.rs`: `midi_ci_s_replies_go_out_through_a_callback_from_a_plugin_that_sends_no_midi_of_its_own`, `without_a_callback_midi_ci_reaches_the_processor_and_no_reply_goes_out`, `once_its_callbacks_are_cleared_in_the_component_midi_ci_reaches_the_processor_again`, `a_burst_of_replies_goes_out_96_packets_a_render_and_each_reply_whole_in_one`, `a_reply_longer_than_the_budget_goes_out_over_two_renders_and_reads_back_whole`, `the_discovery_after_an_invalidate_muid_goes_out_through_the_callback`, `the_plugin_announces_itself_through_the_callback_once_after_its_first_render`
- test `crates/host/src/vst3/tests/midi_out.rs`: `a_plugin_with_an_identity_sends_no_discovery_and_replies_to_none`
- test `crates/host/tests/alloc_gate.rs`: `the_renders_that_take_a_discovery_and_send_the_reply_do_not_allocate`, `renders_that_send_a_burst_of_replies_a_budget_at_a_time_do_not_allocate`

### D25. The SysEx manufacturer ID

[Record section](decisions.md#d25-the-sysex-manufacturer-id)

- `crates/ci/src/identity.rs`: `Identity`
- `crates/macros/src/manifest/midi_ci.rs`: module, `KEY`, `expand`, `read`, `manufacturer`, `revision`
- `crates/macros/src/lib.rs`: `midi_ci`
- `crates/host/src/plugin.rs`: `Plugin::MIDI_CI`
- `examples/midi-probe/Cargo.toml`: `midi-ci`
- test `crates/ci/tests/messages.rs`: `a_discovery_is_laid_out_as_midi_ci_s_table_6`
- test `crates/macros/src/manifest/midi_ci.rs`: `the_key_reads_as_the_identity_with_the_version_as_its_revision`, `a_pre_release_reports_its_number_in_the_fourth_byte`, `a_manifest_without_the_key_or_the_table_names_no_identity`, `every_mistake_is_refused_on_its_line`
- test `crates/host/tests/midi_ci.rs`: `a_plugin_without_an_identity_receives_midi_ci_as_any_sysex`, `a_plugin_with_an_identity_that_takes_no_midi_takes_no_part_in_midi_ci`

### D26. Loading the page from a dev server

[Record section](decisions.md#d26-loading-the-page-from-a-dev-server)

- no code site

### D27. What runs the generator

[Record section](decisions.md#d27-what-runs-the-generator)

- `xtask/src/lib.rs`: module
- `crates/cli/src/page.rs`: `prepare`
- `crates/cli/src/bundle.rs`: `build`
- `crates/cli/src/page_bindings.rs`: module, `Writer::build`, `Writer::write`, `Writer::check`, `HEADER`
- `crates/standalone/src/page_bindings.rs`: module, `bindings`, `write`
- `.github/workflows/ci.yml`: `linux:`

### D28. Threads that may make a program write

[Record section](decisions.md#d28-threads-that-may-make-a-program-write)

- `crates/params/src/host_events.rs`: `HostQueue::request_rescan`
- `crates/params/src/origin.rs`: `Origin`
- `crates/params/src/program.rs`: `ProgramParams`
- `crates/params/src/set.rs`: `ParamSet::take_rescan`
- `crates/params/src/ui.rs`: module, `Edit`
- test `crates/params/src/set/tests.rs`: `loom_a_user_write_and_a_sync_publish_their_count_and_request_after_their_value`
- test `crates/params/tests/watch.rs`: `an_open_program_edit_holds_back_a_host_write`
- test `crates/params/tests/writes.rs`: module, `a_program_edit_during_a_drag_shares_the_drags_bracket`, `a_sync_from_another_thread_asks_for_a_rescan_and_opens_nothing`

### D29. Gestures on plain values

[Record section](decisions.md#d29-gestures-on-plain-values)

- `crates/params/src/lib.rs`: module
- `crates/params/src/value.rs`: module, `Value`
- `crates/undo/src/enroll.rs`: module, `History::enroll`
- test `crates/undo/tests/enroll.rs`: module, `undo_waits_while_a_plain_value_gesture_is_open`, `a_plain_value_gesture_records_from_its_first_open_after_what_came_before`, `a_plain_value_gesture_back_to_its_start_records_nothing_and_a_later_step_starts_at_its_end`, `a_plain_value_records_what_the_model_says`

### D30. An NRPN data entry with only its high byte

[Record section](decisions.md#d30-an-nrpn-data-entry-with-only-its-high-byte)

- `crates/learn/src/capture.rs`: module, `Resolution::Coarse`, `Stager::offer`, `Arm::capture`
- `crates/learn/src/lib.rs`: module
- `crates/learn/src/mappings.rs`: `Mapping::coarse`, `Mapping::new`, `Learn::poll`
- `crates/learn/src/parse.rs`: module, `Value::Nrpn`, `Value::normalized`
- `crates/learn/src/table.rs`: `Table::dispatch`
- `crates/learn/src/saved.rs`: module
- test `crates/learn/tests/capture.rs`: module, `an_nrpn_high_byte_waits_for_its_low_byte_through_polls_with_no_block_between`, `an_nrpn_high_byte_alone_learns_as_coarse_after_a_tick_or_a_second_high_byte`, `a_newer_message_clears_a_high_byte_still_waiting`
- test `crates/learn/tests/dispatch.rs`: module, `a_fine_binding_reads_each_pair_and_waits_out_a_high_byte_alone`, `a_fourteen_bit_knob_never_dips_however_the_blocks_cut_its_move`, `a_coarse_binding_reads_the_high_byte_of_every_data_entry_as_seven_bit`, `a_data_entry_low_byte_sent_first_waits_for_its_high_byte`, `a_fine_binding_reads_a_sender_of_low_bytes_first_one_high_byte_behind`
- test `crates/learn/tests/saved.rs`: module, `the_section_is_schema_1_sorted_by_key_with_the_identity_curve_left_out`

### D31. What identifies a parameter to hosts

[Record section](decisions.md#d31-what-identifies-a-parameter-to-hosts)

- `crates/bridge/src/param_map.rs`: `param_map`
- `crates/host/src/cabi/abi.rs`: `HaptoParamInfo::host_id`
- `crates/host/src/cabi/juce.rs`: `juce_param_id`
- `crates/host/src/plugin.rs`: `Plugin::Params`
- `crates/host/src/vst3/mod.rs`: module
- `crates/params/src/decl.rs`: `ParamId`
- `crates/params/src/host_id.rs`: module
- `crates/params/src/lib.rs`: module
- `crates/params/src/set.rs`: `DeclError::ReservedHostId`, `DeclError::HostIdCollision`, `ParamSet::host_id`
- test `crates/params/tests/set.rs`: `a_host_id_is_a_fixed_hash_of_the_key`, `a_key_whose_host_id_is_reserved_or_taken_is_refused`
- test `examples/eq/tests/eq.rs`: `every_declaration_is_accepted_with_its_own_host_id`

### D32. When the host hears a gesture begin

[Record section](decisions.md#d32-when-the-host-hears-a-gesture-begin)

- `crates/params/src/ui.rs`: module, `UiState::open`, `UiParams::begin`
- test `crates/params/tests/watch.rs`: `a_learned_write_mid_touch_moves_the_dsp_but_waits_for_the_watch`
- test `crates/params/tests/writes.rs`: module, `a_touch_reaches_the_host_before_anything_changes`

### D33. Undo during a user gesture

[Record section](decisions.md#d33-undo-during-a-user-gesture)

- `crates/params/src/clock.rs`: `RestoreReader::gesture_open`
- `crates/params/src/ui.rs`: `UiParams::user_gesture_open`, `UiParams::replay`
- `crates/params/src/value.rs`: `Value::begin`, `Value::close`
- `crates/undo/src/history.rs`: module, `History::ready_to_replay`
- `crates/undo/src/lib.rs`: module, `HistoryError::GestureOpen`
- test `crates/params/tests/writes.rs`: module, `undo_can_tell_when_a_user_gesture_is_open`
- test `crates/undo/src/history/tests.rs`: `undo_waits_while_a_user_gesture_is_open`
- test `crates/undo/tests/enroll.rs`: module, `undo_waits_while_a_plain_value_gesture_is_open`

### D34. A sync while a gesture is open

[Record section](decisions.md#d34-a-sync-while-a-gesture-is-open)

- `crates/params/src/origin.rs`: `Origin`
- `crates/params/src/watch.rs`: `Watch`

### D35. A reserved NRPN block

[Record section](decisions.md#d35-a-reserved-nrpn-block)

- `crates/learn/src/reservation.rs`: `NrpnReservation`

### D36. The order one undo tick records

[Record section](decisions.md#d36-the-order-one-undo-tick-records)

- `crates/params/src/clock.rs`: module, `RestoreClock`, `RestoreReader::sequence`, `Stamped`
- `crates/params/src/events.rs`: `GestureRecord::sequence`
- `crates/params/src/lib.rs`: module
- `crates/params/src/ui.rs`: `GestureRecords::take`
- `crates/undo/src/enroll.rs`: module, `History::tick`
- `crates/undo/src/lib.rs`: module
- test `crates/undo/tests/enroll.rs`: module, `one_tick_records_steps_in_the_order_they_happened`

### D37. Whether the history keeps enrolled values alive

[Record section](decisions.md#d37-whether-the-history-keeps-enrolled-values-alive)

- `crates/params/src/lib.rs`: module
- `crates/params/src/list.rs`: `List::take_tracker`, `ListTracker`, `Shared::drop`
- `crates/params/src/value.rs`: `Shared::drop`, `Value::take_tracker`, `Tracker`
- `crates/undo/src/enroll.rs`: module, `History::enroll`, `History::tick`
- `crates/undo/src/lib.rs`: module
- `crates/undo/src/list.rs`: `History::enroll_list`
- test `crates/undo/src/enroll.rs`: `the_tick_forgets_a_value_whose_last_handle_dropped`
- test `crates/undo/src/list.rs`: `the_tick_forgets_a_list_whose_last_handle_dropped`
- test `crates/undo/tests/enroll.rs`: `a_forgotten_or_dropped_value_replays_as_nothing`
- test `crates/undo/tests/list.rs`: module, `every_element_drops_exactly_once_whatever_drops_first`

### D38. The origin of a newest write

[Record section](decisions.md#d38-the-origin-of-a-newest-write)

- `crates/params/src/lib.rs`: module
- `crates/params/src/origin.rs`: `Origin::ALL`, `Reading`, `Reading::origin`
- `crates/params/src/set.rs`: `ParamSet`, `ParamSet::read`, `ParamSet::cells`
- `crates/params/src/set/param_cell.rs`: `ParamCell::read`
- `crates/params/src/set/value_cell.rs`: module, `Packed`, `Packed::new`, `Packed::origin`, `ValueCell`
- test `crates/params/src/origin.rs`: `every_origin_reads_back_from_its_number_and_no_other_byte_reads`
- test `crates/params/src/set/tests.rs`: `loom_racing_writers_leave_one_writers_value_with_its_origin`
- test `crates/params/src/set/value_cell.rs`: `a_word_gives_back_the_value_and_the_origin_it_was_made_with`
- `crates/undo/src/lib.rs`: module
- test `crates/params/tests/read.rs`: module, `a_plain_value_reads_its_count_its_value_and_that_values_origin_together`, `a_list_reads_what_its_closure_makes_with_the_count_and_the_origin`, `a_value_derived_from_a_reading_passes_on_the_origin_of_the_value_it_used`
- test `crates/params/tests/writes.rs`: `every_write_leaves_its_origin_beside_the_change_count`
- test `crates/undo/tests/enroll.rs`: module, `a_change_derived_from_a_parameter_or_a_list_records_nothing`

### D39. A load between a replay's check and its write

[Record section](decisions.md#d39-a-load-between-a-replays-check-and-its-write)

- `crates/params/src/clock.rs`: `RestoreClock`, `RestoreWriter::hold_loads`, `RestoreReader::hold_loads`
- `crates/params/src/lib.rs`: module
- `crates/params/src/program.rs`: `Load`, `Load::restore`
- `crates/undo/src/history.rs`: `Step::writes_parameters`, `History::undo`, `History::replay`
- `crates/undo/src/lib.rs`: module
- test `crates/undo/src/enroll.rs`: `a_parameter_step_holds_loads_off_and_a_value_step_does_not`
- test `crates/undo/src/history/tests.rs`: `a_step_that_writes_parameters_holds_loads_off_and_no_other_does`
- test `crates/undo/tests/restore.rs`: module, `a_load_waits_while_a_replay_holds_loads_off`, `a_load_racing_an_undo_always_ends_on_the_loaded_value`, `a_step_recorded_after_a_load_began_never_replays_over_its_write`

### D40. One undo history per UiParams

[Record section](decisions.md#d40-one-undo-history-per-uiparams)

- `crates/params/src/lib.rs`: module
- `crates/params/src/ui.rs`: `UiParams::take_gesture_records`
- `crates/undo/src/history.rs`: `Shared::records`, `History`, `History::new`
- `crates/undo/src/lib.rs`: module, `HistoryError::HistoryExists`
- test `crates/params/tests/writes.rs`: `there_is_one_ui_handle_and_one_drain_at_a_time`
- test `crates/undo/tests/enroll.rs`: `a_value_is_enrolled_once_in_every_build`

### D41. A list step replaying against a waiting verb

[Record section](decisions.md#d41-a-list-step-replaying-against-a-waiting-verb)

- `crates/params/src/list.rs`: `TrackedList`, `TrackedList::current`
- `crates/params/src/value.rs`: `Value::store`
- `crates/undo/src/list.rs`: `MoveStep`
- test `crates/undo/src/list.rs`: `a_verb_waiting_when_a_step_replays_makes_the_lists_steps_stale_for_good`
- test `crates/undo/tests/enroll.rs`: `a_worker_write_during_an_undos_tick_never_records_over_the_replay`
- test `crates/undo/tests/list.rs`: `every_guard_on_a_steps_handle_makes_it_a_no_op`

### D42. Order across ticks

[Record section](decisions.md#d42-order-across-ticks)

- `crates/params/src/clock.rs`: `RestoreReader::sequence`, `RestoreReader::next_number`
- `crates/params/src/list.rs`: `ListTracker::take_before`, `TrackedList`
- `crates/params/src/value.rs`: `Tracker::take_before`
- `crates/undo/src/enroll.rs`: `Polled::poll`, `History::tick`
- `crates/undo/src/history.rs`: `History::same_clock`, `History::cut`, `History::took`
- `crates/undo/src/lib.rs`: module, `HistoryError::OtherClock`
- test `crates/undo/tests/enroll.rs`: `changes_made_during_a_tick_wait_for_the_next_one_in_order`, `a_value_or_list_made_with_another_clock_is_refused`, `a_tick_that_panics_leaves_the_changes_it_hasnt_reached_for_the_next`

### D43. A derived change records nothing

[Record section](decisions.md#d43-a-derived-change-records-nothing)

- `crates/params/src/list.rs`: `List`, `List::derived`
- `crates/params/src/value.rs`: `Value`, `Value::set_from`
- `crates/undo/src/lib.rs`: module
- test `crates/undo/tests/enroll.rs`: `a_write_derived_from_a_change_records_nothing_and_follows_its_replays`, `only_a_plain_values_own_writes_record`, `a_change_derived_from_a_parameter_or_a_list_records_nothing`, `a_list_kept_in_step_with_a_value_records_nothing_and_follows_its_replays`

### D44. A participant that changes while its owner holds it

[Record section](decisions.md#d44-a-participant-that-changes-while-its-owner-holds-it)

- `crates/learn/src/mappings/session.rs`: `Learn::attach`
- `crates/session/src/lib.rs`: module
- `crates/session/src/ui.rs`: module, `Status::HeldUp`, `UiState::capture`, `SessionUi::tick`, `Registration::changed`
- test `crates/learn/tests/saved.rs`: `attached_to_a_session_learn_saves_each_change_and_restores_through_it`, `a_held_entry_landing_or_dropping_at_registration_reaches_the_session`
- test `crates/session/tests/session.rs`: `a_change_told_from_the_participants_own_method_saves_after_the_next_tick`, `a_panicking_capture_reaches_the_caller_of_changed_but_a_tick_contains_it`, `a_tick_inside_a_held_up_capture_captures_the_others_still_held_up`

### D45. Registrations when a SessionUi drops

[Record section](decisions.md#d45-registrations-when-a-sessionui-drops)

- `crates/session/src/session.rs`: `Session::take_ui`
- `crates/session/src/ui.rs`: module, `UiState::drop`, `SessionUi`, `Registration`, `Registration::drop`
- test `crates/session/tests/session.rs`: `dropping_the_session_ui_ends_its_registrations_and_keeps_their_sections`

### D46. A derived write and a plain value's open gesture

[Record section](decisions.md#d46-a-derived-write-and-a-plain-values-open-gesture)

- `crates/params/src/value.rs`: `State::replaced_in_gesture`, `State::settle`
- test `crates/undo/tests/enroll.rs`: `a_derived_write_inside_a_drag_follows_its_origin`, `a_plain_value_records_what_the_model_says`

### D47. When a lone NRPN high byte settles as coarse

[Record section](decisions.md#d47-when-a-lone-nrpn-high-byte-settles-as-coarse)

- `crates/learn/src/capture.rs`: module, `Slots::begun`, `Slots::ended`, `Stager::begin_block`, `Stager::end_block`, `Stager::offer`, `Arm::capture`, `Arm::has_waited`, `Unsettled`
- `crates/learn/src/audio.rs`: `LearnAudio::process`
- `crates/learn/src/mappings.rs`: `Learn::poll`
- test `crates/learn/tests/capture.rs`: `an_nrpn_high_byte_alone_learns_as_coarse_after_a_tick_or_a_second_high_byte`, `an_nrpn_high_byte_waits_for_its_low_byte_through_polls_with_no_block_between`
- test `crates/learn/src/capture/tests.rs`: `loom_a_low_byte_in_the_next_block_is_never_missed`

### D48. A plain Value as a learn Target

[Record section](decisions.md#d48-a-plain-value-as-a-learn-target)

- `crates/learn/src/target.rs`: `Target`, `Target::held`

### D49. A participant writing a parameter during apply

[Record section](decisions.md#d49-a-participant-writing-a-parameter-during-apply)

- `crates/params/src/ui.rs`: `UiState::write`
- test `crates/params/tests/writes.rs`: `a_user_write_while_a_restore_applies_is_refused_in_debug`

### D50. Learn's audio side per activation

[Record section](decisions.md#d50-learns-audio-side-per-activation)

- `crates/host/src/parts.rs`: `Driver::learn_audio`
- `crates/learn/src/mappings.rs`: `Learn::replace_audio`
- test `crates/learn/tests/saved.rs`: `a_fresh_audio_side_reads_the_current_mappings_and_the_old_one_stops`

### D51. Whether a plugin must be Send

[Record section](decisions.md#d51-whether-a-plugin-must-be-send)

- `crates/host/src/boundary.rs`: module, `MainThread`
- `crates/host/src/cabi/mod.rs`: `plugin_moving`, `Table`
- `crates/host/src/engine/mod.rs`: `Engine::new`, `Engine::new_unbound`, `Engine::build`
- `crates/host/src/parts.rs`: `Parts`
- `crates/host/src/plugin.rs`: `Plugin`, `Plugin::new`
- `crates/host/src/state.rs`: `SavedState::set`
- `examples/eq/src/lib.rs`: `ExampleEq`
- test `crates/host/src/cabi/tests.rs`: `the_exported_table_lends_a_send_plugin_to_any_thread_and_keeps_any_other_where_it_was_made`
- test `crates/host/tests/plugin.rs`: module, `a_plugin_owning_main_thread_state_saves_and_loads_from_another_thread`

### D52. Who makes the RestoreClock

[Record section](decisions.md#d52-who-makes-the-restoreclock)

- `crates/host/src/state.rs`: `SavedState::new`, `SavedState::set`
- `crates/learn/src/mappings/session.rs`: `Learn::attach`
- `crates/params/src/clock.rs`: `RestoreClock`, `RestoreClock::new`
- `crates/params/src/lib.rs`: module
- `crates/params/src/list.rs`: `List::new`
- `crates/params/src/set.rs`: `ParamSet::clock`
- `crates/params/src/value.rs`: `Value::new`
- `crates/session/src/session.rs`: `Session::new`
- `crates/session/src/ui.rs`: `SessionUi::uses`
- test `crates/host/tests/state.rs`: `a_saved_state_refuses_a_session_made_from_another_set`, `a_load_marks_the_clock_every_history_of_the_set_reads`
- test `crates/learn/tests/saved.rs`: `attaching_to_a_session_made_from_another_set_is_refused`
- test `crates/params/tests/clock.rs`: `each_set_makes_its_own_clock_and_hands_out_only_that_one`
- test `crates/undo/tests/enroll.rs`: `a_value_is_enrolled_once_in_every_build`, `a_value_or_list_made_with_another_clock_is_refused`

### D53. What ticks a plugin with no editor open

[Record section](decisions.md#d53-what-ticks-a-plugin-with-no-editor-open)

- `adapters/juce/HaptoPluginProcessor.h`: module
- `bench/hosted/hosted.cpp`: `pumpMessagesUntil`
- `crates/host/Cargo.toml`: `[features]`
- `crates/host/src/cabi/abi.rs`: `HaptoPlugin::idle`
- `crates/host/src/cabi/mod.rs`: module
- `crates/host/src/plugin.rs`: `Plugin::idle`
- `crates/host/src/parts.rs`: `Driver::tick`
- `crates/host/src/engine/timer.rs`: module, `Source`, `Timer`, `Handle::detach`
- `crates/host/src/engine/timer/run_loop.rs`: module, `Handler::onTimer`, `Handler::is_ticking_here`, `Timer::drop`
- `crates/host/src/engine/timer/macos.rs`: module, `CommonMode`, `CommonMode::new`, `CommonMode::pump`
- `crates/host/src/engine/timer/windows.rs`: module
- `crates/host/src/vst3/component.rs`: `Component::initialize`, `Clock`, `Clock::of_system`, `Clock::of_run_loop`, `Component::start_clock`
- `crates/host/src/vst3/factory.rs`: `Factory`, `Factory::instance_clock`, `Factory::setHostContext`
- `crates/host/src/vst3/view.rs`: `View::setFrame`, `View::retire`
- `crates/host/src/vst3/mod.rs`: module, `export_vst3`
- `crates/host/src/engine/timer_slot.rs`: module, `FrameLoops`, `FrameLoops::set`, `Engine::start_timer`, `Engine::tick_from_frames`, `Engine::set_frame_run_loop`, `Engine::ticker`
- `crates/host/src/vst3/test_host.rs`: `RunLoopIn`, `TestHost::on_run_loop`, `TestHost::pump_until`
- `crates/host/src/vst3/test_host/view.rs`: `RunLoopFrame`
- test `crates/host/src/engine/timer/tests.rs`: `a_thread_timer_ticks_through_the_threads_loop_until_dropped`, `a_detached_thread_timer_never_ticks_again`, `a_detached_timer_s_window_stops_it_at_its_next_message`, `a_run_loop_timer_dropped_inside_its_own_tick_stops_once_the_tick_returns`, `a_thread_timer_ticks_in_another_common_mode_as_in_a_host_s_menu`
- test `crates/host/src/vst3/tests/run_loop.rs`: `a_run_loop_in_either_context_ticks_the_plugin_with_no_editor_open`, `the_factory_keeps_the_run_loop_of_the_last_context_it_was_given`, `with_no_run_loop_anywhere_the_plugin_never_ticks`, `with_the_run_loop_only_in_frames_the_plugin_ticks_while_a_view_has_a_frame`, `the_timer_moves_to_the_next_frame_s_run_loop_when_the_one_it_runs_from_goes`, `a_view_that_sets_its_frame_again_keeps_its_place`, `a_frame_set_to_null_takes_the_timer_with_it`, `a_frame_that_goes_inside_a_tick_stops_the_timer_after_the_tick`, `a_frame_that_goes_inside_a_nested_tick_stops_the_timer_after_the_outer_tick`
- test `crates/host/tests/plugin.rs`: `a_mapping_learned_after_the_session_ticks_waits_a_tick_for_the_save`

### D54. Detaching a learn target

[Record section](decisions.md#d54-detaching-a-learn-target)

- `crates/learn/src/mappings.rs`: `Learn::held`, `Learn::register`, `Learn::detach`
- test `crates/learn/tests/targets.rs`: `a_detached_target_keeps_its_mapping_until_its_key_registers_again`, `a_target_panicking_as_it_detaches_leaves_its_mapping_held_and_learn_usable`, `a_detached_unmapped_target_leaves_nothing_held`

### D55. A participant whose apply panics

[Record section](decisions.md#d55-a-participant-whose-apply-panics)

- `crates/session/src/lib.rs`: `Participant::apply`
- `crates/session/src/ui.rs`: `Status::Faulted`, `UiState::capture`, `Registration::changed`
- test `crates/session/tests/session.rs`: `a_participant_whose_apply_panicked_is_held_until_an_apply_succeeds`, `a_failed_apply_does_not_hold_its_participant`

### D56. The hash that names a parameter

[Record section](decisions.md#d56-the-hash-that-names-a-parameter)

- `crates/params/src/lib.rs`: module
- test `crates/params/tests/set.rs`: `the_reserved_range_is_pinned_at_both_edges`

### D57. The lattice of a stepped range

[Record section](decisions.md#d57-the-lattice-of-a-stepped-range)

- `bench/juce-eq/HaptoRange.h`: module
- `crates/params/src/decl.rs`: `Range`, `Range::lattice`, `Lattice`
- `crates/params/src/meta.rs`: `lattice`
- `examples/eq/src/dsp.rs`: module
- test `crates/params/src/decl/tests.rs`: `a_value_reads_back_as_the_decimal_it_was_written_as`, `a_lattice_counts_in_its_finest_decimal_place`, `a_range_made_in_a_const_holds_the_lattice_a_range_made_at_run_time_does`
- test `crates/params/tests/snap.rs`: `nearest_legal`, `snapping_gives_the_nearest_legal_value`, `every_decimal_point_lands_on_its_nearest_f32`, `a_decimal_step_lands_on_its_decimals`

### D58. What the plugin trait tells every host

[Record section](decisions.md#d58-what-the-plugin-trait-tells-every-host)

- `crates/audio/src/layout.rs`: `Width`
- `crates/host/src/info.rs`: `PluginInfo`, `Feature`, `widths`
- `crates/host/src/plugin.rs`: `Plugin::latency`, `Plugin::tail`, `Plugin::deactivate`

### D59. The shape of the VST3 exporter

[Record section](decisions.md#d59-the-shape-of-the-vst3-exporter)

- `crates/host/src/vst3/component/midi_out.rs`: module, `Out`, `write_events`, `native`, `expression`, `midi_1`, `system_event`, `midi_1_event`, `sysex`
- `crates/host/src/vst3/component/expression.rs`: module, `EXPRESSIONS`, `Expression`, `Expression::by_address`, `Expression::value`, `Curve`, `volume_of_expression`, `expression_of_volume`, `semitones_of_tuning`, `tuning_of_semitones`, `Component::on_channel`
- test `crates/host/src/vst3/tests/midi_out.rs`: module, `pan_vibrato_and_expression_go_back_out_as_they_came`, `what_the_host_was_sent_keeps_its_sysex_after_a_block_on_an_audio_side`
- `crates/host/src/vst3/component/midi.rs`: module, `read_events`, `note_on`, `note_off`, `RELEASE_VELOCITY`, `expression`, `Notes`, `Notes::end`, `sysex`, `push_legacy`, `system_data`, `SYSTEM`
- test `crates/host/src/vst3/tests/midi.rs`: `a_sysex_too_long_is_dropped_whole_and_the_note_off_after_it_arrives`, `a_synth_s_bank_dump_arrives_and_the_longest_sysex_does_too`, `a_sysex_that_leaves_no_room_for_the_events_after_it_is_dropped_and_they_arrive`, `a_sysex_of_a_mebibyte_is_refused_before_a_packet_is_built`
- test `crates/host/src/vst3/tests/midi.rs`: `a_note_reaches_the_plugin_as_midi_2_named_by_the_hosts_id`, `a_note_on_s_tuning_is_its_pitch_and_its_expressions_name_it`, `pan_vibrato_and_expression_reach_the_plugin_on_their_controllers`, `a_volume_expression_reads_on_controller_7_s_curve`, `a_sysex_reaches_the_plugin_whole`, `every_channel_offers_the_note_expressions_a_plugin_reads`, `a_note_expression_from_before_an_activation_names_no_note`, `a_note_s_expressions_after_its_note_off_reach_the_plugin_under_its_id`, `a_chord_held_under_many_later_notes_keeps_its_ids`, `past_the_exporter_s_room_the_oldest_sounding_note_gives_its_place_up`, `an_id_used_again_names_its_new_note`, `an_expression_for_an_id_never_seen_is_dropped_uncounted`, `a_legacy_controller_event_reaches_the_plugin_as_the_midi_1_it_carries`, `a_note_on_at_velocity_0_ends_the_note_sounding_on_its_key`, `a_stale_note_off_ends_the_key_s_sounding_note_in_the_exporter_s_table_too`
- `crates/host/src/boundary.rs`: `MainThread`, `AudioSlot`
- `crates/host/src/engine/automation.rs`: module, `Point`, `Points::queue`, `Points::apply`
- `crates/host/src/engine/mod.rs`: module, `Engine`, `Engine::new`, `Engine::release`, `Engine::leave`, `Engine::controller_write`, `Engine::set_song_plays`, `Engine::stop_processing`, `Engine::tick`, `Engine::tell_latency`
- `crates/host/src/engine/activation.rs`: module, `Activation`, `Engine::set_setup`, `Engine::set_active`, `Engine::activate_asked`
- `crates/host/src/engine/blocks.rs`: `Blocks::playing`
- `crates/host/src/engine/module.rs`: `keep_loaded`
- `crates/host/src/engine/timer.rs`: `Handle::detach`
- `crates/host/src/vst3/component.rs`: module, `Component`, `Component::initialize`, `Component::guard_held`, `Component::retire`, `read_changes`
- test `crates/host/src/vst3/tests/controller_writes.rs`: module
- test `crates/host/src/vst3/tests/threads.rs`: module
- test `crates/host/src/vst3/tests/latency.rs`: module
- test `crates/host/src/engine/tests.rs`: module, `a_plugin_created_on_one_thread_runs_on_the_thread_that_calls_it_first`, `a_controller_write_while_the_song_plays_is_held_off_only_where_the_host_sends_it_again`, `created_on_one_thread_driven_from_a_second_and_played_on_a_third`
- test `crates/host/src/vst3/tests.rs`: `the_plugin_is_built_at_initialize_on_the_thread_that_calls_it`, `a_release_on_another_thread_leaks_the_plugin_drops_the_processor_and_counts`, `a_processor_that_panics_as_it_drops_on_another_thread_is_caught_there`, `a_release_inside_a_tick_leaks_what_the_tick_still_uses`, `a_tick_nested_inside_a_tick_does_nothing`, `the_last_point_of_a_queue_wins`, `every_point_keeps_its_offset_and_each_queue_lands_its_last`

### D60. A panic inside a host's call

[Record section](decisions.md#d60-a-panic-inside-a-hosts-call)

- `crates/host/src/boundary.rs`: `guard`
- `crates/host/src/cabi/mod.rs`: `export_cabi`
- `crates/host/src/engine/process.rs`: `Active`, `run_held`, `Engine::process`, `Engine::play`
- `crates/host/src/faults.rs`: module, `Faults`, `Faults::guard`, `boundary_faults`
- `crates/host/src/vst3/mod.rs`: `export_vst3`
- test `crates/host/src/cabi/tests.rs`: `a_panic_in_activate_or_idle_is_answered`
- test `crates/host/src/engine/process.rs`: `loom_a_panicking_block_racing_an_activation_marks_only_its_own_processor`
- test `crates/host/src/engine/tests.rs`: `an_activation_while_active_rebuilds_and_recovers_a_panicked_processor`
- test `crates/host/src/vst3/tests.rs`: `a_panicking_entry_point_answers_an_error`, `an_inactive_or_panicking_processor_plays_silence`
- test `crates/host/src/standalone/tests.rs`: `a_panic_in_what_is_handed_the_plugins_midi_is_counted_and_the_plugin_plays_on`, `a_panic_in_what_hands_the_plugin_its_midi_silences_the_block_alone`
- test `crates/host/tests/cabi_midi.rs`: `a_processor_that_sends_and_then_panics_hands_nothing_out`

### D61. Who flushes denormals

[Record section](decisions.md#d61-who-flushes-denormals)

- `adapters/juce/HaptoPluginProcessor.h`: module
- `bench/juce-eq/PluginProcessor.cpp`: `JuceEq::processBlock`
- `bench/juce-eq/PluginProcessor.h`: module
- `crates/host/src/boundary.rs`: `control`
- `crates/host/src/engine/process.rs`: `Engine::play`

### D62. The C interface for the JUCE adapter

[Record section](decisions.md#d62-the-c-interface-for-the-juce-adapter)

- `crates/host/src/cabi/abi.rs`: `HaptoPacket`, `HaptoProcess`, `MIDI_OUT_1`
- `crates/host/src/cabi/mod.rs`: `process`
- `crates/host/src/cabi/midi.rs`: module, `read_in`, `send_out`, `Out`, `Out::admit`, `Out::inside`, `Extent`, `extent`
- `crates/host/src/engine/process.rs`: `SYSEX_BYTES`, `MidiIn::admit_sysex`
- `adapters/juce/HaptoPluginProcessor.cpp`: `addPackets`, `PluginProcessor::addMessage`, `PluginProcessor::prepareToPlay`, `PluginProcessor::processBlock`, `PluginProcessor::isOutRoom`, `PluginProcessor::rankControllers`, `midiOutBytes`, `sysexRoom`, `midiRoom`
- test `crates/host/tests/cabi_midi.rs`: module, `midi_2_in_and_a_sysex_go_through_and_back_out`, `a_sysex_too_long_is_dropped_whole_and_the_note_off_after_it_arrives`, `the_longest_sysex_arrives_and_one_byte_more_does_not`, `a_sysex_that_leaves_no_room_for_the_messages_after_it_is_dropped_and_they_arrive`, `a_sysex_begun_inside_one_going_in_leaves_it_its_room`, `a_message_of_several_packets_goes_out_whole_or_not_at_all`, `a_message_inside_a_sysex_goes_out_and_the_sysex_only_with_room_for_both`, `a_plugin_s_sysex_longer_than_the_limit_in_goes_out_whole_or_not_at_all`, `a_stray_sysex_packet_takes_none_of_the_room_a_sysex_going_out_still_needs`, `a_sysex_begun_inside_one_going_out_leaves_it_its_room`, `a_message_inside_two_sysex_going_out_takes_its_room_once`, `a_message_inside_one_sysex_going_out_after_another_ended_keeps_its_room`, `a_stray_packet_after_a_sysex_going_out_ended_takes_none_of_its_room`, `a_sysex_that_a_message_on_its_group_cuts_short_does_not_go_out`, `a_sysex_that_another_sysex_on_its_group_cuts_short_does_not_go_out`, `the_messages_a_caller_lost_reach_the_plugin_as_lost_messages`
- test `crates/host/tests/alloc_gate.rs`: `midi_through_the_c_interface_with_learn_mapped_and_armed_does_not_allocate`
- `crates/host/include/hapto.h`: module
- `crates/host/src/boundary.rs`: `MainThread::bound`, `MainThread::unbound`, `MainThread::lend`, `MainThread::lend_or_wait`, `MainThread::is_owner`, `MainThread::owned`, `here`, `Wait`, `Lent`, `Refused`
- `crates/host/src/cabi/abi.rs`: `HaptoPlugin`, `HaptoHost`
- `crates/host/src/cabi/instance.rs`: `Instance`, `Callbacks`
- `crates/host/src/cabi/mod.rs`: module, `plugin`, `plugin_moving`, `Table`, `BoundAtCreation`, `create_unbound`, `destroy`, `text`, `export_cabi`
- `crates/host/src/engine/mod.rs`: `LOAN_WAIT`, `Engine`, `Engine::new_unbound`, `Engine::main`, `Engine::idle`, `Engine::host_write`, `Engine::release`, `Engine::leak_refused`
- test `crates/host/src/boundary/loom_models.rs`: `loom_unbound_state_is_lent_to_one_thread_at_a_time`
- test `crates/host/src/boundary/tests.rs`: `unbound_state_is_lent_to_any_thread_for_good`, `unbound_state_lent_out_is_refused_elsewhere_and_lent_again_on_its_thread`, `unbound_state_drops_on_whichever_thread_drops_it`, `a_waiting_loan_takes_unbound_state_once_its_holder_lets_go`, `a_waiting_loan_is_refused_once_its_patience_runs_out`, `bound_state_on_another_thread_is_refused_without_a_wait`
- test `crates/host/src/cabi/tests.rs`: `a_block_is_read_once_so_writing_its_count_changes_nothing_read`, `null_midi_lists_with_counts_above_0_are_read_and_written_as_empty`, `the_exported_table_lends_a_send_plugin_to_any_thread_and_keeps_any_other_where_it_was_made`, `a_moving_plugin_takes_main_thread_calls_from_any_thread_however_many_ticks_ran`, `a_tick_while_an_activation_runs_elsewhere_skips_without_a_fault`, `an_activation_while_a_tick_runs_elsewhere_waits_and_takes_it`, `a_main_thread_call_held_off_past_the_wait_is_refused_and_counted`, `a_destroy_while_another_thread_ticks_leaks_the_instance_without_waiting`, `a_moving_plugin_called_from_inside_its_own_tick_shares_that_tick_s_loan`, `an_instance_bound_to_no_thread_starts_no_timer`, `a_destroy_on_another_thread_leaks_the_plugin_drops_the_processor_and_counts`, `a_destroy_inside_a_tick_ends_the_ticks_calls_to_the_host`, `text_is_cut_at_a_character`
- test `crates/host/src/engine/tests.rs`: `a_plugin_created_on_one_thread_runs_on_the_thread_that_calls_it_first`
- `crates/host/src/cabi/abi.rs`: `HOST_WAITS_FOR_MAIN`, `ABI_VERSION`
- `crates/host/src/cabi/mod.rs`: `on_main`
- `crates/host/src/cabi/instance.rs`: `Callbacks::waits_for_main`
- `crates/host/src/engine/mod.rs`: `HostLink::waits_for_main`, `Engine::should_wait_for_main`
- `crates/host/src/boundary.rs`: `MainThread::is_elsewhere`
- `crates/host/src/main_thread.rs`: module, `is_current`
- test `crates/host/tests/cabi_main_thread.rs`: module, `an_activate_and_a_deactivate_from_another_thread_run_on_the_main_thread`, `an_activate_from_another_thread_is_refused_when_the_main_thread_never_takes_it`, `an_activate_from_another_thread_is_refused_at_once_without_the_flag`, `a_plugin_that_can_move_is_activated_on_the_calling_thread`
- test `crates/host/src/cabi/tests.rs`: `a_call_that_would_wait_for_a_main_thread_that_is_not_the_process_s_is_refused`

### D63. Keeping the C header true

[Record section](decisions.md#d63-keeping-the-c-header-true)

- `.github/workflows/ci.yml`: `header:`
- `crates/host/src/cabi/abi.rs`: `CType`, `CChar`
- `crates/host/src/cabi/header.rs`: `header`
- test `crates/host/src/cabi/tests.rs`: `the_header_declares_every_struct_and_asserts_its_layout`, `the_header_spells_each_type_as_c_does`, `the_header_s_waits_are_the_loan_wait_s_and_the_main_thread_s_own`
- test `xtask/tests/drift.rs`: module

### D64. How the JUCE adapter builds a plugin

[Record section](decisions.md#d64-how-the-juce-adapter-builds-a-plugin)

- `.github/workflows/juce-adapter.yml`: module
- `adapters/juce/HaptoJuce.cmake`: `hapto_add_juce_plugin`, `_hapto_apple_build`
- `crates/host/src/cabi/juce.rs`: `juce_settings`
- `crates/cli/src/juce.rs`: module, `run_juce`, `write_settings_test`, `exported_type`, `cmake`, `adapter`, `adapter_of`
- `crates/cli/template/tests/juce_settings.rs.tmpl`: module
- `crates/cli/src/init.rs`: `COMMON`, `EFFECT`, `INSTRUMENT`, `KindTemplate`
- test `crates/cli/src/init/tests.rs`: `a_new_crate_carries_no_juce_files`
- test `crates/cli/src/juce/tests.rs`: `the_plugin_a_library_exports_through_the_c_interface_is_found_by_its_export`, `a_crate_without_the_settings_test_gets_one_for_the_plugin_it_exports`, `the_adapter_is_the_one_beside_the_hapto_host_the_crate_builds_against`, `an_export_in_a_comment_is_passed_over_for_the_real_one`, `an_export_in_a_form_the_command_does_not_read_says_the_form_it_reads`

### D65. What a host sees through JUCE

[Record section](decisions.md#d65-what-a-host-sees-through-juce)

- `.github/workflows/juce-adapter.yml`: module
- `adapters/juce/HaptoPluginProcessor.cpp`: `PluginProcessor`, `PluginProcessor::processBlock`, `PluginProcessor::processBlockBypassed`, `PluginProcessor::onShowValue`, `PluginProcessor::reportLatency`, `PluginProcessor::timerCallback`, `getValueForText`
- `adapters/juce/HaptoPluginProcessor.h`: module, `getProgramName`
- `crates/host/src/cabi/juce.rs`: `juce_param_id`
- `crates/host/src/plugin.rs`: `Plugin`

### D66. Bytes after the block, and a failed load

[Record section](decisions.md#d66-bytes-after-the-block-and-a-failed-load)

- `crates/host/src/cabi/mod.rs`: `load`
- `crates/host/src/engine/mod.rs`: `Engine::load_saved`
- `crates/host/src/faults.rs`: `Faults::report_refused_load`
- `crates/host/src/state.rs`: `SavedState::load`
- `crates/host/src/vst3/component.rs`: `Component::setState`
- test `crates/host/src/cabi/tests.rs`: `the_first_refused_load_writes_the_reason_and_is_no_fault_through_the_cabi_exporter`
- test `crates/host/src/vst3/tests.rs`: `the_first_refused_load_writes_the_reason_and_is_no_fault_through_the_vst3_exporter`
- test `crates/host/src/engine/tests.rs`: `a_block_padded_with_nuls_loads_and_one_followed_by_anything_else_fails`
- test `crates/host/tests/hostile.rs`: `cut_flipped_and_padded_blocks_keep_every_promise`

### D67. Checking the audio-thread locking rule

[Record section](decisions.md#d67-checking-the-audio-thread-locking-rule)

- `crates/host/src/cabi/mod.rs`: `set`, `reset`
- `crates/host/src/engine/process.rs`: `Engine::process`
- `crates/host/src/vst3/component.rs`: `setProcessing`
- `crates/learn/src/audio.rs`: `LearnAudio`
- `crates/params/src/audio_thread.rs`: module, `enter`, `AudioThreadGuard`, `is_here`, `assert_not_here`
- `crates/params/src/clock.rs`: `RestoreClock::hold_loads`
- `crates/params/src/host_events.rs`: `HostEventDrain`
- `crates/params/src/list.rs`: `List`
- `crates/params/src/param.rs`: `Float`, `Bool`, `Choice`
- `crates/params/src/program.rs`: `Load::restore`
- `crates/params/src/set.rs`: `AudioParams`
- `crates/params/src/value.rs`: `Value`
- `crates/session/src/session.rs`: `Session`
- test `crates/host/src/engine/tests.rs`: `the_block_runs_marked_as_the_audio_thread_and_no_processor_drops_there`
- test `crates/learn/tests/capture.rs`: `dropping_the_audio_side_is_silent_off_the_audio_thread`, `dropping_the_audio_side_is_refused_on_the_audio_thread`
- test `crates/params/tests/audio_thread.rs`: module, `the_mark_belongs_to_its_thread`, `every_checked_call_is_silent_off_the_audio_thread`, `a_panic_while_unwinding_is_not_made_worse`, `the_guard_is_zero_sized_and_nothing_is_ever_refused`
- test `crates/params/tests/typed.rs`: `dropping_a_typed_parameter_under_the_audio_thread_mark_is_a_contract_panic`
- test `crates/session/tests/audio_thread.rs`: module

### D68. Audit items that wait for their code

[Record section](decisions.md#d68-audit-items-that-wait-for-their-code)

- `crates/host/src/engine/automation.rs`: module
- `crates/audio/src/smoother.rs`: `Smoother`, `Smoother::linear`, `Smoother::exponential`, `Smoother::set`, `Smoother::snap`, `Smoother::step`, `Smoother::fill`
- `crates/audio/src/gain.rs`: `db_to_gain`
- test `crates/audio/tests/smoother.rs`: module
- test `crates/audio/tests/alloc_gate.rs`: `a_smoother_allocates_nothing`
- test `examples/gain/tests/gain.rs`: `a_change_of_gain_moves_in_small_steps_and_a_reset_ends_the_move`

### D69. Where a continuous range is checked

[Record section](decisions.md#d69-where-a-continuous-range-is-checked)

- `crates/params/src/decl.rs`: `Range`, `Range::new`, `RangeError`, `Kind::continuous`
- `crates/params/src/declare.rs`: `FloatDecl::checked`, `FloatDecl::check`
- `crates/params/src/declare/rules.rs`: `range`
- `crates/params/src/set.rs`: `RangeRefused`
- test `crates/params/tests/declare.rs`: `a_range_and_a_default_are_refused_by_their_rules`
- test `crates/params/tests/set.rs`: `a_range_is_refused_unless_it_can_be_snapped_to_and_converted`

### D70. Learn's reading of MIDI 1.0 pairs

[Record section](decisions.md#d70-learns-reading-of-midi-10-pairs)

- `crates/learn/src/capture.rs`: module, `Stager::pair_low_byte`, `Stager::newest`, `Stager::offer`, `Resolution::Waiting`, `Arm::capture`, `is_low_byte`
- `crates/learn/src/lib.rs`: module
- `crates/learn/src/mappings.rs`: `Learn::poll`
- `crates/learn/src/source.rs`: `Control::Cc`, `Control::never_binds`
- `crates/learn/src/parse.rs`: module, `parse`
- `crates/ump/src/upgrade.rs`: module, `Numbers::address_byte`, `Numbers::control`, `Numbers::high`, `Number`, `Kind`, `Channel::control_change`
- `crates/ump/src/controller.rs`: module, `RESET_ALL_CONTROLLERS`, `NULL`, `is_parameter_number`
- test `crates/learn/src/parse.rs`: `upgraded_midi_1_parses_as_a_model_of_midi_1_0_reads_it`, `model`
- test `crates/ump/tests/translation.rs`: `an_address_reads_in_either_byte_order`, `a_lone_address_high_byte_keeps_the_low_byte_held`, `data_entry_with_no_number_selected_passes_on_as_controllers`, `reset_all_controllers_forgets_the_address`, `a_low_byte_sent_first_waits_for_its_high_byte`, `a_low_byte_sent_first_is_forgotten_at_the_next_address_byte`, `an_address_sent_again_keeps_its_high_byte_for_the_low_byte`, `a_low_byte_never_takes_another_numbers_high_byte`
- test `crates/learn/tests/capture.rs`: `a_14_bit_controller_pair_learns_its_high_byte`, `a_controller_32_to_63_learns_itself_a_tick_later_unless_its_high_byte_came_just_before`, `an_arm_between_a_pairs_halves_waits_through_polls_and_learns_the_high_byte_that_follows`, `a_capture_held_back_between_a_high_byte_and_its_low_byte_stops_the_pairing`, `data_increment_and_decrement_are_never_learned`
- test `crates/learn/tests/dispatch.rs`: `the_null_parameter_number_selects_nothing`, `a_data_entry_low_byte_sent_first_waits_for_its_high_byte`, `a_waiting_low_byte_waits_for_its_own_numbers_high_byte`, `an_address_sent_again_keeps_its_high_byte_and_forgets_a_low_byte_sent_first`, `an_address_byte_alone_keeps_the_other_byte_held`, `reset_all_controllers_forgets_the_address`, `an_nrpn_address_selects_its_number_whichever_byte_comes_first`, `juces_rpn_generator_reaches_its_nrpn_with_or_without_the_low_byte`, `an_address_byte_held_across_a_data_entry_completes_a_later_address`, `data_increment_and_decrement_use_the_address_and_drive_nothing`, `the_parameter_number_controllers_never_bind`

### D71. Learn after an unreadable midiLearn section

[Record section](decisions.md#d71-learn-after-an-unreadable-midilearn-section)

- `crates/learn/src/mappings/session.rs`: `Learn::restore`
- test `crates/learn/tests/saved.rs`: `a_section_of_another_schema_is_refused_and_clears_the_routing`, `a_session_restore_of_another_schema_stops_the_old_routing_and_keeps_the_section`, `a_refused_section_reports_no_change_to_the_session`
- test `crates/learn/tests/targets.rs`: `a_target_panicking_as_a_restore_closes_its_burst_leaves_learn_usable`

### D72. How much a host may ask

[Record section](decisions.md#d72-how-much-a-host-may-ask)

- `crates/host/src/audio.rs`: `MAX_FRAMES`, `MAX_EVENTS`
- `crates/host/src/cabi/abi.rs`: `MAX_FRAMES`, `MAX_EVENTS`
- `crates/host/src/engine/automation.rs`: module, `POINTS_PER_PARAMETER`, `MAX_SKIPPED_QUEUES`, `Automation::new`, `Points::queue`, `Points::walking`, `Points::skip`
- `crates/host/src/engine/mod.rs`: `Setup::new`
- `crates/host/src/state.rs`: `MAX_STATE_BYTES`, `SavedState::load`
- `crates/host/src/vst3/component.rs`: `read_changes`
- `crates/host/src/vst3/stream.rs`: `read_all`
- `crates/host/src/vst3/component/midi.rs`: `read_controllers`, `queue_at`, `read_point`, `Proxy::may_end_a_sound`, `event_count`
- `crates/host/src/engine/process.rs`: `MidiIn`, `MidiIn::room`, `MidiIn::has_room`, `ENDING_SHARE`, `Arrivals::open`, `Arrivals::push`, `ends_a_sound`
- test `crates/host/src/cabi/tests.rs`: `an_activation_past_the_block_size_limit_builds_for_the_limit`
- test `crates/host/src/engine/automation.rs`: `a_queue_whose_reads_fail_is_read_no_further_than_the_block_has_room`, `a_first_queue_whose_last_read_fails_still_wins_over_a_repeat`, `while_another_block_holds_the_room_a_repeat_stands_and_takes_a_place`, `a_queue_given_no_room_lands_its_last_point_and_counts_only_the_rest_dropped`
- test `crates/host/src/vst3/tests.rs`: `a_host_claiming_more_queues_than_parameters_is_walked_no_further`, `queues_for_ids_the_plugin_does_not_know_never_starve_its_own`, `a_block_moving_every_proxy_of_learn_s_grid_still_reaches_the_plugin_s_own_queue`, `a_parameter_in_two_queues_takes_one_parameter_s_place_and_its_first_queue_wins`, `the_first_queue_for_a_parameter_wins_wherever_the_repeat_comes`, `a_host_claiming_millions_of_queues_it_does_not_know_is_walked_a_bounded_way`, `a_queue_claiming_millions_of_points_it_cannot_give_is_read_as_far_as_there_is_room`, `a_queue_claiming_millions_of_points_is_read_as_far_as_there_is_room`, `a_setup_with_no_block_size_keeps_its_rate_and_one_past_the_limit_is_built_for_the_limit`
- test `crates/host/src/vst3/tests/midi.rs`: `a_host_claiming_more_than_the_block_has_room_for_is_read_as_far_as_there_is_room`, `a_host_whose_reads_fail_is_read_no_further_than_the_block_has_room`, `with_midi_kept_from_a_flush_the_controllers_still_leave_a_note_off_its_room`, `past_the_room_each_controller_s_last_point_arrives_and_a_pedal_is_released`, `a_pedal_s_release_arrives_when_the_host_s_notes_claim_the_whole_room`
- test `crates/host/tests/state.rs`: `a_block_past_the_limit_is_refused_unread`
- test `crates/host/src/engine/process/tests.rs`: `what_ends_a_sound_is_a_note_off_a_pedal_s_release_or_a_channel_mode_message`
- test `crates/host/tests/cabi_midi.rs`: `what_ends_a_sound_arrives_after_dense_midi_fills_the_block`, `a_midi_2_note_on_at_velocity_0_takes_no_room_kept_for_what_ends_a_sound`, `a_note_off_past_a_full_room_in_a_block_of_no_frames_still_arrives`
- test `crates/host/tests/alloc_gate.rs`: `a_block_that_fills_the_room_past_the_part_kept_for_a_note_off_does_not_allocate`, `full_midi_rooms_through_the_c_interface_do_not_allocate`, `full_note_tables_and_sysex_rooms_through_the_vst3_exporter_do_not_allocate`
- test `examples/eq/tests/overflow.rs`: `a_block_with_more_points_than_the_room_allocates_nothing_and_lands_each_last_point`

### D73. What an activation makes of an open setup

[Record section](decisions.md#d73-what-an-activation-makes-of-an-open-setup)

- `crates/host/src/cabi/mod.rs`: `activate`
- `crates/host/src/engine/activation.rs`: `Engine::set_setup`
- `crates/host/src/engine/mod.rs`: `Setup::new`, `Setup::FALLBACK`, `Engine::activate`, `Engine::deactivate`, `Engine::take_back`
- `crates/host/src/vst3/component.rs`: `setupProcessing`, `setActive`
- test `crates/host/src/cabi/tests.rs`: `an_activation_with_no_block_size_takes_the_fallbacks`, `an_activation_drops_a_reset_asked_of_the_processor_it_replaces`
- test `crates/host/src/engine/tests.rs`: `an_activation_while_active_rebuilds_and_recovers_a_panicked_processor`, `a_reset_runs_before_the_next_block_unless_an_activation_replaced_the_processor`
- test `crates/host/src/vst3/tests.rs`: `a_setup_with_no_block_size_keeps_its_rate_and_one_past_the_limit_is_built_for_the_limit`, `a_setup_while_active_counts_at_the_next_activation`

### D74. What export_vst3! refuses to build

[Record section](decisions.md#d74-what-export_vst3-refuses-to-build)

- `.github/workflows/ci.yml`: `linux:`
- `crates/host/src/info.rs`: `first_width`
- `crates/host/src/vst3/component.rs`: `Component::wrap`
- `crates/host/src/vst3/component/buses.rs`: `arrangement`, `channels_of`
- `crates/host/src/vst3/mod.rs`: module, `check_layouts`, `export_vst3`
- test `crates/host/src/vst3/tests.rs`: `every_arrangement_offered_is_one_the_exporter_then_takes`, `a_bus_wider_than_stereo_is_refused_by_name`

### D75. Making a caught fault visible

[Record section](decisions.md#d75-making-a-caught-fault-visible)

- `crates/host/src/engine/mod.rs`: `Engine::report_faults`, `Engine::idle`, `Engine::release`, `Engine::refused`
- `crates/host/src/faults.rs`: module, `boundary_faults`, `Fault`, `Faults::record`, `Faults::report`, `record_fault`
- test `crates/host/src/cabi/tests.rs`: `a_main_thread_call_held_off_past_the_wait_is_refused_and_counted`
- test `crates/host/src/engine/tests.rs`: `a_fault_on_the_audio_path_is_reported_at_the_next_tick_once_per_instance_and_kind`, `a_release_reports_the_faults_no_tick_reported`
- test `crates/host/src/faults/tests.rs`: `an_instance_reports_each_kind_once_and_counts_every_fault`, `a_fault_recorded_on_another_thread_is_reported_on_this_one`, `every_fault_s_text_is_one_line_spaced_once`
- `crates/host/src/faults.rs`: `write_line`

### D76. A panic while edits are told to the host

[Record section](decisions.md#d76-a-panic-while-edits-are-told-to-the-host)

- `crates/params/src/host_events.rs`: `HostEventDrain::drain`, `HostEventDrain::finish`, `Requeue`
- test `crates/params/src/host_events.rs`: `loom_a_drain_racing_a_gesture_hears_one_balanced_bracket`
- test `crates/params/tests/writes.rs`: `a_panicking_emit_leaves_the_rest_for_the_next_drain`, `a_panicking_emit_keeps_a_gestures_end_for_the_next_drain`, `a_finish_whose_end_panics_keeps_the_bracket_open_for_the_next_finish`

### D77. How deep a session section may nest

[Record section](decisions.md#d77-how-deep-a-session-section-may-nest)

- `crates/host/src/state.rs`: `MAX_STATE_BYTES`, `VALUE_BYTES`, `SavedState::declared_bytes`, `SavedState::room_for_extra`, `SavedState::load`, `Unknown::bytes`
- `crates/session/src/session.rs`: `MAX_SECTION_DEPTH`, `MAX_STATE_BYTES`, `within_depth`, `accept`, `Kept`, `Claim::refused`, `State::room_for`, `State::register`, `State::keep`, `State::refuse_past_budget`, `Restored`, `Restored::bytes`, `Session::restore_within`, `Session::store`, `Session::set_budget`
- `crates/session/src/ui.rs`: `UiState::commit`, `Registration::refused`
- test `crates/host/src/state/tests.rs`: `a_declared_value_takes_at_most_value_bytes`
- test `crates/host/tests/state.rs`: `the_deepest_section_a_capture_takes_saves_a_block_that_loads_and_a_deeper_one_is_refused`, `a_capture_that_would_pass_the_load_limit_is_refused_and_the_block_saved_before_stays`, `the_largest_capture_saves_a_block_at_the_limit_that_loads_and_one_byte_more_is_refused`, `the_unknown_keys_a_load_kept_take_their_share_of_the_limit`, `a_block_within_the_limit_that_would_save_back_past_it_is_refused_and_changes_nothing`, `a_capture_taken_before_the_saved_state_is_made_is_judged_when_it_is_made`, `a_capture_taken_after_the_saved_state_is_made_is_refused_as_it_is_taken`, `a_restored_section_the_saved_state_drops_stays_dropped_through_its_apply`, `a_load_sets_its_budget_with_its_sections_so_an_apply_that_grows_is_refused_and_the_rest_stays`
- test `crates/session/tests/budget.rs`: module, `the_largest_capture_that_fits_fills_the_budget_exactly_and_one_byte_more_is_refused`, `escapes_in_keys_and_sections_are_counted_as_a_save_writes_them`, `every_section_shares_the_budget_those_no_participant_holds_included`, `a_registration_whose_capture_has_no_room_saves_nothing_under_its_key`, `a_restore_is_never_refused_and_a_capture_no_larger_than_what_it_replaces_is_taken`, `a_recapture_after_an_apply_that_has_no_room_keeps_the_restored_section`, `a_session_no_saved_state_set_a_budget_for_takes_sections_up_to_the_whole_block`, `a_lowered_budget_drops_the_sections_past_it_in_registration_order_and_refuses_them`, `a_lowered_budget_drops_a_restored_section_waiting_for_its_apply_and_the_apply_with_it`, `sections_no_participant_holds_are_judged_in_key_order_whatever_order_they_came_in`, `a_restored_section_a_lowered_budget_drops_is_not_applied_to_a_later_registration`
- test `crates/session/tests/depth.rs`: module, `a_section_at_the_depth_limit_saves_a_block_that_loads`, `a_section_past_the_limit_is_refused_and_the_previous_one_stays_saved`, `a_tree_of_sixty_two_levels_is_refused`, `a_restored_section_whose_recapture_is_too_deep_stays_as_restored`

### D78. Protocol versions

[Record section](decisions.md#d78-protocol-versions)

- `crates/bridge/protocol-shape.txt`: module
- `crates/bridge/src/protocol.rs`: `PROTOCOL_VERSION`, `PageMessage::decode`, `NativeMessage::Reject`
- `crates/bridge/tests/fixtures/messages.json`: module
- `page/src/client.ts`: `createClient`
- test `crates/bridge/src/protocol.rs`: `a_ready_of_a_newer_page_decodes_whatever_else_it_says`
- test `crates/bridge/tests/fixtures_messages.rs`: module, `what_the_native_side_refuses_it_refuses`, `what_the_native_side_tolerates_decodes_as_listed`
- test `crates/bridge/tests/protocol_version.rs`: `the_message_shapes_and_the_protocol_version_change_together`
- test `page/test/client.test.ts`: `a reject fails the client with the native side's version and reason`, `stops when a snapshot of another version fails the client`
- test `page/test/fixture.test.ts`: module

### D79. The page client before the native side answers

[Record section](decisions.md#d79-the-page-client-before-the-native-side-answers)

- `page/src/client.ts`: `READY_RETRY_MS`, `createClient`
- `page/src/hooks.ts`: `useCommand`
- test `page/test/client.test.ts`: `repeats until a snapshot arrives`, `does not repeat when the first ready is answered at once`, `does not repeat when the first ready is rejected at once`, `stops when the client is disposed`, `stops when a reject fails the client`
- test `page/test/useCommand.test.ts`: `a change of name starts clean, and a late reply to the old name stays out`

### D80. Upgrading an older saved block

[Record section](decisions.md#d80-upgrading-an-older-saved-block)

- `crates/host/src/parts.rs`: `Parts::for_plugin`
- `crates/host/src/plugin.rs`: `Plugin::SCHEMA_VERSION`, `Plugin::migrate`
- `crates/host/src/state.rs`: `STATE_VERSION`, `LastLoad::versions`, `Migration`, `SavedState::with_migration`, `SavedState::save`, `SavedState::load`, `Unknown`
- test `crates/host/src/engine/tests.rs`: `Renamed`, `the_plugin_s_migration_upgrades_an_older_block`
- test `crates/host/tests/state.rs`: `an_older_block_is_migrated_before_it_loads_and_one_that_cannot_be_changes_nothing`, `a_newer_builds_block_keeps_its_version_and_values_through_an_older_builds_save`, `a_fresh_state_and_one_that_loaded_an_older_block_save_their_own_version`, `unknown_top_level_keys_are_kept_saved_after_extra_in_key_order_and_replaced_by_the_next_load`, `a_block_within_the_limit_that_would_save_back_past_it_is_refused_and_changes_nothing`, `the_migration_runs_only_for_a_block_of_an_older_plugin_version_and_gets_that_version`
- `crates/host/src/state/preset.rs`: `SavedState::load_preset`
- test `crates/host/tests/presets.rs`: `a_preset_from_an_older_schema_loads_through_the_migration`, `a_user_preset_from_an_older_schema_loads_through_the_migration`

### D81. A registration made while a panic unwinds

[Record section](decisions.md#d81-a-registration-made-while-a-panic-unwinds)

- `crates/session/src/ui.rs`: `Passing`, `Passing::new`, `Passing::drop`, `SessionUi::register`, `SessionUi::tick`
- test `crates/session/tests/session.rs`: `a_pass_a_panic_escapes_is_owed_again_and_later_restores_still_apply`, `a_registration_made_while_unwinding_owes_no_pass`

### D82. When learn runs a target's own code

[Record section](decisions.md#d82-when-learn-runs-a-targets-own-code)

- `crates/learn/src/mappings.rs`: `Learn::unmap`
- `crates/learn/src/mappings/session.rs`: `Learn::restore`
- test `crates/learn/tests/targets.rs`: `a_target_panicking_as_a_restore_closes_its_burst_leaves_learn_usable`, `a_target_panicking_as_a_restore_leaves_the_audio_side_on_the_new_table`, `a_target_panicking_as_it_unmaps_leaves_the_table_published_and_saved`

### D83. A control's drag and one-shot set

[Record section](decisions.md#d83-a-controls-drag-and-one-shot-set)

- `page/src/hooks.ts`: `useParam`, `onDrag`, `setValue`
- test `page/test/useParam.test.ts`: `brackets one drag into begin, set..., end in order`, `setValue outside a drag sends only a set`

### D84. The saved block's two versions

[Record section](decisions.md#d84-the-saved-blocks-two-versions)

- `crates/host/src/state.rs`: `STATE_VERSION`, `HAPTO_VERSION`, `PLUGIN_VERSION`, `Versions`, `Versions::newest`, `LastLoad::versions`, `SavedState::versions`, `SavedState::new`, `SavedState::save`, `SavedState::load`, `versions`, `whole`, `LoadError::BadVersion`, `LoadError::BadPluginVersion`
- test `crates/host/tests/state.rs`: `a_block_is_version_parameters_extra_in_that_order_with_each_value_typed_by_kind`, `each_version_saves_as_the_higher_of_the_blocks_and_this_builds_on_its_own`, `the_migration_runs_only_for_a_block_of_an_older_plugin_version_and_gets_that_version`, `a_block_without_a_plugin_version_is_at_0`, `a_save_writes_both_versions_first_whatever_order_the_block_held_them_in`, `a_version_past_u64s_range_or_written_as_a_float_still_loads`, `a_refused_block_says_which_check_it_failed`, `the_largest_capture_saves_a_block_at_the_limit_that_loads_and_one_byte_more_is_refused`
- test `crates/host/tests/hostile.rs`: `block`, `check`

### D85. A migration that cannot upgrade a block

[Record section](decisions.md#d85-a-migration-that-cannot-upgrade-a-block)

- `crates/host/src/state.rs`: `Migrate`, `Migration`, `SavedState::with_migration`, `SavedState::load`, `LoadError::MigrationFailed`, `LoadError::source`
- test `crates/host/tests/state.rs`: `a_migrations_error_fails_the_load_with_its_reason_and_changes_nothing`, `an_older_block_is_migrated_before_it_loads_and_one_that_cannot_be_changes_nothing`, `hostile_blocks_through_a_migration_keep_every_promise`

### D86. The AU codes

[Record section](decisions.md#d86-the-au-codes)

- `crates/host/src/info.rs`: `AuCodes`, `PluginInfo::au_codes`
- `crates/host/src/cabi/juce.rs`: `juce_settings`
- `examples/eq/hapto-juce.cmake`: `HAPTO_PLUGIN_CODE`, `HAPTO_PLUGIN_MANUFACTURER_CODE`
- test `xtask/tests/drift.rs`: `every_generated_file_is_current`

### D87. The main bus in `ProcessSetup`

[Record section](decisions.md#d87-the-main-bus-in-processsetup)

- `crates/host/src/audio.rs`: `ProcessSetup::layout`, `ProcessSetup::new`, `Block::audio`
- `crates/host/src/engine/process.rs`: `Active::new`
- test `crates/host/src/cabi/tests.rs`: `an_instrument_plays_with_no_input_or_a_narrower_one`, `activation_builds_a_processor_for_the_setup_and_layout`
- test `crates/host/src/vst3/tests.rs`: `layouts_follow_the_declaration`

### D88. A call a test host was refused

[Record section](decisions.md#d88-a-call-a-test-host-was-refused)

- `crates/host/src/vst3/test_host.rs`: `Refused`, `Refused::check`, `REFUSALS`, `TestHost::load`, `Blocks::send`
- `crates/host/src/cabi/test_host.rs`: `Refused`, `Refused::check`, `TestHost::activate`, `TestHost::load`
- `crates/host/src/au/test_host.rs`: `Refused`, `Refused::check`, `REFUSALS`, `TestHost::load`
- test `crates/host/src/engine/tests.rs`: `Shell::Refused`, `a_block_padded_with_nuls_loads_and_one_followed_by_anything_else_fails`
- test `crates/host/src/vst3/tests.rs`: `the_host_writes_through_process_and_through_the_controller`, `layouts_follow_the_declaration`, `a_panicking_entry_point_answers_an_error`, `state_round_trips_through_streams_on_any_thread`, `a_setup_with_no_block_size_keeps_its_rate_and_one_past_the_limit_is_built_for_the_limit`
- test `crates/host/src/cabi/tests.rs`: `activation_builds_a_processor_for_the_setup_and_layout`, `a_panic_in_activate_or_idle_is_answered`, `the_saved_block_round_trips_and_a_stranger_changes_nothing`, `an_instrument_plays_with_no_input_or_a_narrower_one`

### D89. How plugin code names a parameter

[Record section](decisions.md#d89-how-plugin-code-names-a-parameter)

- `crates/params/src/param.rs`: module, `Float`, `Bool`, `Choice`, `Float::get`, `Bool::get`, `Choice::get`, `Choices`, `AnyParam`, `Writable`, `Bind`, `BindError`, `ParamSet::bind`
- `crates/params/src/set/param_cell.rs`: module, `ParamCell`, `ParamCell::serial`, `SERIALS`
- `crates/params/src/set.rs`: `ParamSet::cell`, `ParamSet::owns`
- `crates/params/src/changes.rs`: module, `Changes`, `Changes::new`, `Changes::moved`, `stamp`, `mix`
- `crates/params/src/ui.rs`: `UiParams::write`, `UiState::find`
- `examples/gain/src/lib.rs`: `Mode`, `GainParams`, `GainProcessor::retune`
- `examples/eq/src/lib.rs`: `EqProcessor::retune`
- `examples/eq/src/params.rs`: `EqParams`, `BandParams`
- test `crates/params/tests/typed.rs`: module, `a_parameter_bound_to_another_kind_is_refused_with_its_key`, `a_key_nothing_is_declared_under_is_refused_by_name`, `a_choice_whose_enum_has_other_labels_is_refused_with_its_key`, `each_parameter_reads_with_get_what_the_ui_wrote`, `a_typed_parameter_and_its_id_read_one_store`, `a_parameter_outlives_its_set_and_still_reads_its_store`, `a_clone_is_the_same_parameter_and_two_parameters_are_not`, `a_write_through_another_sets_ui_is_a_contract_panic_and_changes_nothing`, `a_group_moves_once_per_write_to_a_member_and_never_for_another`, `a_group_asked_about_other_parameters_than_last_time_moves`, `reads_and_the_group_check_run_under_the_audio_thread_mark`, `dropping_a_typed_parameter_under_the_audio_thread_mark_is_a_contract_panic`, `typed_parameters_and_a_group_check_cross_threads_whatever_the_enum`
- test `crates/params/src/changes.rs`: `no_two_small_groups_share_an_identity`
- test `crates/params/src/param.rs`: `the_last_parameter_dropped_frees_its_store_after_the_set_has_gone`, `decoding_is_total_and_inverts_encoding_on_stored_values`
- test `crates/params/tests/drops.rs`: `the_last_typed_parameter_drops_on_a_worker_after_its_set`
- test `crates/params/tests/alloc_gate.rs`: `typed_reads_and_the_group_check_do_not_allocate`

### D90. How a plugin declares its parameters

[Record section](decisions.md#d90-how-a-plugin-declares-its-parameters)

- `crates/params/src/declare.rs`: module, `FloatDecl`, `BoolDecl`, `ChoiceDecl`, `FloatDecl::checked`, `BoolDecl::checked`, `ChoiceDecl::checked`, `Declaration`, `Params`, `Declarer`, `Declarer::add`, `Declarer::extend`, `Declarer::store`, `ParamSet::declare`, `STAND_IN`
- `crates/params/src/declare/rules.rs`: module, `and`, `key`, `group`, `labels`, `range`
- `crates/params/src/set.rs`: `ParamSetBuilder::add_cell`, `ParamSetBuilder::check`, `DeclError::rule`, `DefaultOutsideRange`
- `crates/params/src/set/param_cell.rs`: `ParamCell::place`, `ParamCell::placed`, `ParamCell::id`
- test `crates/params/tests/declare.rs`: module, `each_declaration_makes_the_parameter_a_person_would_declare_by_hand`, `a_struct_lists_in_the_builders_order_and_each_id_is_its_keys`, `a_key_is_refused_by_the_rules_a_table_row_meets`, `what_only_the_whole_set_shows_is_refused_when_it_is_built`, `a_group_and_a_choices_labels_are_refused_by_their_rules`, `a_range_and_a_default_are_refused_by_their_rules`, `the_first_refusal_wins_and_declare_runs_to_its_end`, `one_key_in_two_nested_structs_is_refused_when_the_set_is_built`, `asking_for_an_id_inside_declare_is_a_contract_panic`, `extend_over_a_table_gives_the_set_from_decls_gives`, `a_struct_of_no_parameters_makes_an_empty_set`, `a_declared_parameter_reads_writes_and_reports_changes`, `checked_names_the_rule_a_declaration_breaks`
- test `crates/params/src/declare/refusals.rs`: module, `RangeBackwards`, `DefaultOutside`, `EmptyKey`, `KeyWithSlash`, `KeyTooLong`, `OneLabel`, `LabelsDifferInCase`, `FloatGivenBool`, `ChoiceGivenOtherEnum`, `BypassOnFloat`
- test `crates/params/src/declare/rules.rs`: `whitespace_is_read_as_trim_reads_it`, `the_key_length_rule_states_the_longest_key`, `a_char_is_split_off_as_str_chars_reads_it`

### D91. Who builds a plugin's parts

[Record section](decisions.md#d91-who-builds-a-plugins-parts)

- `crates/host/src/cabi/juce.rs`: `juce_settings`
- `crates/host/src/engine/mod.rs`: `Engine::new_unbound`, `Engine::build`, `Engine::tick`, `Engine::activate`, `Main::on_thread`, `OnThread`
- `crates/host/src/engine/process.rs`: `Active::learn`, `pieces`
- `crates/host/src/faults.rs`: module, `report_refused_declarations`, `report_unticked_parts`
- `crates/host/src/cabi/test_host.rs`: `cabi_test_host`, `BoundTestHost`, `Table::test_host`
- test `crates/cli/template/tests/juce_settings.rs.tmpl`: `the_c_interface_makes_an_instance`
- test `crates/cli/template/effect/tests/plugin.rs.tmpl`: `the_c_interface_makes_an_instance`
- test `crates/cli/template/instrument/tests/plugin.rs.tmpl`: `the_c_interface_makes_an_instance`
- `crates/host/src/parts.rs`: module, `Parts`, `Parts::for_plugin`, `Parts::undo`, `Parts::midi_learn`, `Parts::learn`, `Ticked`, `Ticked::tick`, `Driver`, `Driver::of`, `Driver::tick`, `Driver::learn_audio`, `Driver::has_work`
- `crates/host/src/state/run_time.rs`: `RunTimeSaved::is_empty`
- `crates/host/src/plugin.rs`: `Plugin`, `Plugin::Params`, `Plugin::new`, `Plugin::activate`, `Plugin::idle`, `Processor::process`
- `examples/eq/src/lib.rs`: `ExampleEq`
- `examples/eq/src/params.rs`: `EqParams`, `BandParams::declare`
- `examples/gain/src/lib.rs`: `Gain`, `GainParams`
- test `crates/host/src/cabi/tests.rs`: `Unbuilt`, `a_refused_declaration_builds_no_instance_and_says_why_through_the_cabi_exporter`, `Busy`, `an_unbound_instance_holds_no_driver_and_no_timer`, `a_tick_while_the_plugin_is_busy_skips_hapto_s_tick_and_its_idle`, `SelfActivating`, `an_activation_refused_while_the_plugin_is_busy_ticks_no_parts`, `SendLearner`, `a_test_host_made_as_the_export_makes_it_meets_the_refusal_of_a_send_plugin`, `the_c_interface_refuses_a_send_plugin_whose_dropped_parts_have_work`, `learn_undo_a_saved_value_or_a_parameter_made_at_run_time_is_work_for_a_tick`, `Learner`, `a_release_refused_on_another_thread_drops_learn_s_audio_side_there`
- test `crates/host/src/engine/process/tests.rs`: `a_learned_controller_is_written_before_the_processor_reads_in_its_own_block`, `a_controller_in_a_later_piece_is_read_by_every_piece_of_its_block`, `a_controller_a_block_brings_while_a_target_is_armed_is_learned_at_the_next_poll`
- test `crates/host/src/engine/tests.rs`: `Restoring`, `Idleless`, `Learning`, `Unlearned`, `the_parameters_new_is_handed_are_the_ones_the_host_writes`, `hapto_ticks_the_parts_before_the_plugin_s_idle`, `a_plugin_that_writes_no_idle_still_has_its_parts_ticked`, `a_plugin_that_turned_nothing_on_reports_nothing_as_it_ticks`, `each_activation_takes_learn_s_audio_side_and_drops_the_last_off_the_audio_thread`, `an_activation_takes_no_audio_side_of_learn_while_learn_is_off`, `Released`, `Making`, `the_engine_keeps_the_parts_that_the_plugin_dropped_until_the_instance_ends`
- test `crates/host/src/engine/tests/before_activation.rs`: module, `Sessioned`, `a_load_before_an_activation_plays_in_the_first_block`, `an_activation_while_active_applies_a_load_made_since_the_last`, `a_load_an_activation_applied_is_applied_once_and_never_told`, `a_participant_busy_at_an_activation_takes_the_load_at_the_next_tick`, `a_change_an_activation_captures_is_told_at_the_next_tick_and_not_inside_it`, `Brittle`, `a_panic_in_an_activation_s_tick_is_a_fault_and_the_activation_goes_on`
- test `crates/host/src/standalone/tests.rs`: `Trimmed`, `a_load_before_an_activation_plays_in_the_first_block`
- test `crates/host/src/vst3/tests.rs`: `Unbuilt`, `a_refused_declaration_builds_no_instance_and_says_why_through_the_vst3_exporter`
- test `crates/host/tests/alloc_gate.rs`: `an_idle_tick_of_a_plugin_s_parts_does_not_allocate`, `an_idle_tick_through_the_engine_does_not_allocate`, `a_block_through_the_engine_with_learn_on_does_not_allocate`
- test `crates/host/tests/plugin.rs`: `one_tick_applies_a_restore_saves_a_learned_mapping_and_records_a_gesture`, `learn_is_refused_to_a_plugin_that_takes_no_midi`, `the_driver_hands_out_learn_s_audio_side_while_learn_is_on_and_keeps_the_parts`, `a_plugin_that_drops_its_parts_in_new_still_saves_records_undo_and_learns`, `Forgetful`, `LetsGo`, `parts_dropped_after_new_still_save_through_an_exporter_and_are_no_fault`
- test `crates/host/tests/saved_values.rs`: `a_participant_may_make_a_saved_value_and_sync_from_an_apply_the_tick_runs`

### D92. When a saved plain value is captured

[Record section](decisions.md#d92-when-a-saved-plain-value-is-captured)

- `crates/host/src/parts.rs`: `Parts::saved_value`, `Parts::sync`, `Driver::tick`
- `crates/host/src/parts/saved.rs`: module, `Synced`, `ValueSection`, `SavedValue`, `SavedValue::register`, `SavedValue::sync`
- `examples/gain/src/lib.rs`: `Gain`
- test `crates/host/tests/saved_values.rs`: module, `a_saved_value_loads_into_a_second_instance`, `a_block_saved_without_the_key_loads_the_default`, `a_new_instance_starts_with_what_a_block_saved_without_the_key_loads`, `a_section_of_the_wrong_shape_fails_its_apply_and_stays_saved`, `a_save_holds_the_value_from_before_a_change_until_a_tick_or_a_sync`, `a_value_written_from_another_thread_is_captured_at_the_next_tick`, `a_load_is_captured_once_by_its_apply_and_a_later_change_again`, `a_value_another_apply_writes_after_its_own_is_captured_at_the_tick`, `a_second_save_under_one_key_is_refused`, `a_value_serde_cannot_write_as_json_is_a_contract_panic`
- test `examples/gain/tests/gain.rs`: `the_label_saves_and_loads_back`, `undo_and_redo_restore_the_label_and_its_saved_state`

### D93. A derive that writes `declare`

[Record section](decisions.md#d93-a-derive-that-writes-declare)

- `crates/macros/src/lib.rs`: module, `derive_params`, `params`, `row`, `known`, `Item`, `OPTIONS`, `FLAGS`, `is_flag`
- `crates/params/src/declare.rs`: `Declared`, `key_is_new`
- `crates/params/src/declare/rules.rs`: `same`
- `examples/eq/src/params.rs`: `EqParams`
- `examples/gain/src/lib.rs`: `GainParams`
- test `crates/macros/src/lib.rs`: `the_options_and_flags_are_the_declarations_methods`, `a_misspelt_option_lists_the_options`, `a_mark_reads_arguments_options_and_flags`
- test `crates/params/tests/derive.rs`: module, `a_derived_struct_declares_what_the_one_written_by_hand_declares`, `a_derived_struct_and_one_written_by_hand_hold_each_other`, `a_key_two_structs_share_is_refused_when_the_set_is_built`, `a_struct_of_no_fields_declares_an_empty_set`
- test `crates/params/src/declare/derive_refusals.rs`: module, `FloatArgumentsOnBool`, `OptionTheKindLacks`, `FlagTheKindLacks`, `MisspeltOption`, `ChoiceGivenOtherEnum`, `ArgumentAfterOption`, `RangeBackwards`, `DefaultOutside`, `KeyWithSlash`, `KeyTwice`, `NeitherParameterNorStruct`, `MarkOnOtherType`, `OnEnum`, `OnTupleStruct`, `OnGenericStruct`

### D94. A derive that writes `Choices`

[Record section](decisions.md#d94-a-derive-that-writes-choices)

- `crates/macros/src/lib.rs`: `derive_choices`
- `crates/macros/src/choices.rs`: module, `choices`, `label`, `misplaced_marks`
- `crates/params/src/declare.rs`: `label_is_valid`, `discriminant_is_position`
- `crates/params/src/declare/rules.rs`: `labels`, `label_among`
- `examples/gain/src/lib.rs`: `Mode`
- test `crates/params/tests/derive.rs`: `a_derived_enum_maps_as_its_twin_written_by_hand`, `a_mark_gives_a_variant_s_label_and_a_variant_without_one_shows_its_name`, `written_discriminants_that_are_the_positions_compile_and_map`
- test `crates/params/src/declare/derive_refusals.rs`: `ChoicesOnStruct`, `ChoicesOnUnion`, `VariantWithFields`, `GenericEnum`, `OneVariant`, `DiscriminantNotPosition`, `PaddedLabel`, `EmptyLabel`, `LabelsDifferInCase`, `MarkNotAString`, `TwoMarks`, `MarkOnEnum`

### D95. Mistakes panic, failures return a `Result`

[Record section](decisions.md#d95-mistakes-panic-failures-return-a-result)

- `crates/host/src/parts.rs`: `Parts::undo`, `Parts::midi_learn`, `Parts::saved_value`
- `examples/gain/src/lib.rs`: `Gain`
- test `crates/host/tests/plugin.rs`: `learn_is_refused_to_a_plugin_that_takes_no_midi`, `learn_turned_on_twice_panics`, `undo_panics_while_the_plugin_s_own_history_is_alive`

### D96. Parameters made at run time

[Record section](decisions.md#d96-parameters-made-at-run-time)

- `crates/host/src/engine/mod.rs`: `Engine::save`, `Engine::record_saved_faults`, `Engine::tick`
- `crates/host/src/faults.rs`: module, `boundary_faults`, `SharedPath`, `NoRoom`
- `crates/host/src/parts.rs`: `Parts::declare`, `Parts::add`, `Parts::maker`, `Parts::undo`, `Parts::saved_value`, `Ticked::tick`, `Driver::tick`
- `crates/host/src/parts/run_time.rs`: module, `Maker`, `Maker::declare`, `Maker::add`, `Maker::name`, `Ticked::assign_held`, `Ticked::capture_learned`
- `crates/host/src/state.rs`: `SavedState::save`, `SavedState::load`, `value_json`, `value_number`
- `crates/host/src/state/run_time.rs`: module, `RunTimeSaved`, `RunTimeSaved::held_values`, `RunTimeSaved::name`, `RunTimeSaved::hold`, `RunTimeSaved::settle`, `RunTimeSaved::write`, `RunTimeSaved::take_faults`, `Loaded::read`, `Loaded::bytes`, `entry_bytes`, `path`, `Named::replaced_by_a_restore`, `Inner::sweep`
- `crates/learn/src/lib.rs`: `encode_mapping`, `decode_mapping`
- `crates/learn/src/mappings.rs`: `Learn::take_in`, `Learn::let_go`, `Learn::key`, `Learn::mappings`, `Learn::run_time_mappings`, `Learn::revision`, `Learn::publish`
- `crates/learn/src/mappings/session.rs`: `Learn::save`, `Learn::restore`
- `crates/learn/src/table.rs`: `Route`
- `crates/learn/src/target.rs`: `TargetId`, `RunTimeId`, `ToTarget`, `erased`
- `crates/params/src/clock.rs`: `RestoreWriter::stored_count`
- `crates/params/src/declare.rs`: `HeldValues`, `RunTime`, `RunTime::store`, `Declarer::run_time`, `Declarer::run_time_one`, `Declarer::extend`
- `crates/params/src/events.rs`: `RunTimeRecord`
- `crates/params/src/param.rs`: `ParamRef`, `WeakParamRef`, `ParamRef::made_by`, `AnyParam::erased`, `Writable`, `Named`, `Naming`
- `crates/params/src/program.rs`: `Load::restore_run_time`
- `crates/params/src/set.rs`: `INSTANCES`, `next_instance`, `ParamSet::instance`, `ParamSet::made`, `AudioParams::learned_write_made`
- `crates/params/src/set/param_cell.rs`: `LISTED`, `ParamCell::run_time`, `ParamCell::hold`, `ParamCell::let_go`, `ParamCell::held`, `ParamCell::is_run_time`, `ParamCell::learned_write`, `ParamCell::id`
- `crates/params/src/ui.rs`: module, `Which`, `GestureState`, `UiState::find`, `UiState::close`, `UiParams::begin`, `UiParams::is_open`, `UiParams::shown`, `UiParams::would_change`, `UiParams::replay_run_time`, `GestureRecords::next_run_time`, `Gesture::id`, `Edit::write`
- `crates/params/src/value.rs`: `Value`
- `crates/session/src/ui.rs`: module, `SessionUi::tick`, `SessionUi::covered`
- `crates/undo/src/enroll.rs`: `Replayed`, `ParamStep::replay`, `History::tick`
- test `crates/host/src/state/run_time/tests.rs`: module, `a_save_writes_the_entries_that_fit_in_path_order_and_flags_the_rest`, `an_entry_with_no_room_is_passed_over_and_a_later_one_that_fits_is_written`, `a_load_counts_its_entries_at_least_as_long_as_a_save_writes_them_back`, `a_takeover_is_a_fault_unless_a_restores_apply_replaces_another_passes_parameter`, `nothing_named_or_held_writes_no_section_and_counts_nothing`
- test `crates/host/tests/alloc_gate.rs`: `an_idle_tick_with_ten_thousand_parameters_made_at_run_time_does_not_allocate`
- test `crates/host/tests/run_time.rs`: module, `never_a_host_parameter`, `instant_a_write_reaches_the_next_block_with_no_tick`, `undoable_add_edit_remove_in_one_history`, `a_step_never_keeps_a_parameter_alive`, `midi_learnable_in_the_block_the_controller_arrives_in`, `saved_groups_values_and_mappings_load_into_a_second_instance`, `told_to_no_host`, `nothing_to_handle_and_a_source_mistake_panics_with_the_fix`, `a_declare_after_a_load_is_born_holding_the_saved_value`, `a_private_parameter_made_once_is_restored_at_the_tick_that_applies_a_load`, `a_load_into_a_running_instance_writes_none_of_the_old_tree`, `an_owner_the_apply_kept_takes_the_blocks_values_and_mappings`, `a_held_up_load_still_reaches_its_owners_and_then_lets_its_entries_go`, `a_load_stored_while_a_pass_runs_waits_for_a_pass_that_began_after_it`, `a_save_between_a_load_and_its_tick_writes_the_loaded_section`, `a_load_into_a_learned_instance_at_its_ceiling_brings_back_every_mapping`, `the_tree_registered_before_or_after_learn_gives_the_same_load_at_the_ceiling`, `a_declare_a_load_lands_inside_counts_as_declared_before_the_load`, `a_load_stored_in_the_tick_before_its_pass_brings_back_every_mapping`, `a_save_inside_the_pass_holds_the_mapping_of_a_group_the_pass_declared`, `a_shared_path_is_one_fault_and_saves_the_later_and_a_load_declaring_again_is_none`, `a_declare_between_a_load_and_its_tick_is_no_shared_path_fault`, `a_block_that_repeats_an_owner_is_one_shared_path_fault`, `another_instances_parameter_is_refused_through_this_ones_ui`
- test `crates/learn/tests/alloc_gate.rs`: `dispatch_to_parameters_made_at_run_time_neither_allocates_nor_frees`
- test `crates/learn/tests/targets.rs`: `typed_parameters_listed_and_made_at_run_time_are_targets`, `a_run_time_mapping_is_left_out_of_learns_section_and_cleared_by_its_restore`, `another_instances_run_time_parameter_is_an_unknown_target`, `learn_lets_a_parameter_go_at_the_poll_after_the_plugin_does`, `a_capture_for_a_parameter_the_plugin_let_go_of_maps_nothing`
- test `crates/params/src/set/tests.rs`: `a_cell_and_its_arc_counts_stay_under_224_bytes`
- test `crates/params/tests/run_time.rs`: module, `a_typed_value_reaches_both_kinds_through_each_call`, `a_gesture_on_a_parameter_made_at_run_time_has_no_id_and_tells_the_host_nothing`, `a_parameter_made_at_run_time_is_born_holding_its_held_value`, `the_plugin_holds_a_parameter_until_its_last_typed_one_drops`, `the_id_of_a_parameter_made_at_run_time_is_a_contract_panic_naming_the_fix`, `a_user_write_while_a_restore_applies_names_the_fix_for_a_parameter_made_at_run_time`, `another_instances_parameter_is_a_contract_panic_and_changes_nothing`, `another_instances_parameter_is_refused_and_changes_nothing`, `a_mistake_in_a_struct_made_at_run_time_panics_with_the_fix`
- test `crates/session/tests/session.rs`: `a_finished_pass_covers_the_stored_count_it_began_at`

### D97. A plugin's identity in its manifest

[Record section](decisions.md#d97-a-plugins-identity-in-its-manifest)

- `Cargo.toml`: `toml`
- `crates/host/Cargo.toml`: `[package.metadata.hapto]`, `manifest`
- `crates/macros/src/lib.rs`: `manifest_info`
- `crates/macros/src/manifest.rs`: module, `expand`, `written_once`, `refusal`, `info`, `identity`, `Reader`, `uuid`, `is_plain_version`
- `crates/host/src/vst3/component.rs`: `class_id`
- test `crates/host/src/vst3/tests.rs`: `the_class_id_is_laid_out_as_this_system_s_vst3_reads_one`, `as_written`
- `examples/eq/Cargo.toml`: `[package.metadata.hapto]`
- `examples/eq/src/lib.rs`: `ExampleEq::INFO`
- `examples/gain/Cargo.toml`: `[package.metadata.hapto]`
- `examples/gain/src/lib.rs`: `Gain::INFO`
- test `crates/macros/src/manifest.rs`: `the_categories_and_features_name_the_hosts_variants`, `a_manifest_reads_as_the_plugins_identity`, `every_mistake_is_refused_on_its_line`, `a_manifest_without_the_table_is_refused`, `a_version_with_a_pre_release_part_is_refused`, `a_field_the_manifest_gives_is_refused_in_rust`, `a_uuid_reads_as_its_bytes`
- test `crates/host/src/info/manifest_refusals.rs`: module, `FieldTheManifestGives`, `FieldInNeither`
- test `examples/gain/tests/gain.rs`: `the_manifest_gives_the_identity_hosts_know_the_gain_by`

### D98. A page write naming an unknown key

[Record section](decisions.md#d98-a-page-write-naming-an-unknown-key)

- `crates/bridge/src/dispatcher.rs`: `Refusals`, `Dispatcher::receive`, `Dispatcher::listed`
- test `crates/bridge/tests/dispatcher.rs`: `a_write_naming_a_key_the_plugin_does_not_list_is_dropped_and_counted`, `what_the_native_side_refuses_is_dropped_unanswered_and_counted`

### D99. A call across page sessions

[Record section](decisions.md#d99-a-call-across-page-sessions)

- `crates/bridge/src/dispatcher.rs`: `Call`, `Answer`, `Answer::send`, `Answered`, `Dispatcher::invoke`, `Dispatcher::tick`, `Dispatcher::ready`
- test `crates/bridge/tests/dispatcher.rs`: `an_answer_for_a_page_session_that_ended_is_dropped`, `an_answer_dropped_unsent_answers_with_an_error`

### D100. A plugin's editor and its tick

[Record section](decisions.md#d100-a-plugins-editor-and-its-tick)

- `crates/host/src/editor.rs`: module, `Editor`, `Size`, `EditorParts`, `EditorParts::of`, `EditorParts::info`, `EditorParts::ui`, `EditorParts::call`
- `crates/host/src/boundary/window.rs`: `ParentWindow`
- `crates/host/src/plugin.rs`: `Plugin::editor`
- `crates/host/src/engine/mod.rs`: `Engine::editor`, `Engine::build`, `Engine::tick`, `Engine::tick_editors`, `OnThread`
- `crates/host/src/parts.rs`: `Parts::info`
- `crates/webview/src/lib.rs`: `Page::new`
- `crates/host/src/engine/editor.rs`: module, `EditorSlot`, `EditorSlot::open`, `EditorSlot::tell`, `EditorSlot::tick`, `Panicked`
- test `crates/host/src/engine/tests.rs`: `an_editor_writes_through_its_parts_after_the_plugin_dropped_them`, `Undoable`, `two_editors_write_as_a_user_and_undo_records_one_step`
- test `crates/host/src/standalone/tests.rs`: `an_editor_writes_through_its_parts_after_the_plugin_dropped_them`
- test `crates/host/src/vst3/view/tests.rs`: `a_plugin_with_no_editor_offers_no_view`, `attaching_tells_the_editor_its_scale_and_size_then_opens_it`, `a_tick_reaches_an_open_editor_and_not_a_closed_one`, `two_views_each_have_an_editor_of_their_own`, `an_editor_whose_tick_panics_is_closed_and_the_others_tick_on`

### D101. The VST3 editor view

[Record section](decisions.md#d101-the-vst3-editor-view)

- `crates/host/src/vst3/view.rs`: module, `View`, `View::call`, `View::call_held`, `View::retire`, `ComponentRef`, `View::rect`, `View::size`, `View::ask_to_resize`, `create`, `is_offered`, `is_platform_type`
- `crates/host/src/vst3/view/win32.rs`: module, `PLATFORM_TYPE`, `TAKES_SCALE`, `parent_window`
- `crates/host/src/vst3/view/x11.rs`: module, `PLATFORM_TYPE`, `TAKES_SCALE`, `parent_window`
- `crates/host/src/vst3/view/appkit.rs`: module, `PLATFORM_TYPE`, `TAKES_SCALE`, `parent_window`
- `crates/host/src/vst3/view/none.rs`: module, `PLATFORM_TYPE`, `TAKES_SCALE`
- `crates/host/src/vst3/component.rs`: `Component::wrap`, `Component::this`
- `crates/host/src/vst3/component/controller.rs`: `EDITOR`
- `crates/host/src/engine/editor.rs`: `EditorSlot::close`, `EditorSlot::catch_up`, `Opened`
- `crates/host/src/faults.rs`: `NoEditor`, `Faults::record_with_reason`
- `crates/host/src/vst3/test_host/view.rs`: `TestView`, `Frame`
- `crates/host/src/vst3/test_host/window.rs`: `HiddenWindow`
- `crates/host/src/vst3/test_host/window/win32.rs`: `Window::hidden`, `Window::child`
- `crates/host/src/vst3/test_host/window/x11.rs`: module, `Window::hidden`, `Window::child`, `Window::shown_children`
- `crates/host/src/vst3/test_host/window/appkit.rs`: module, `Window::hidden`, `Window::child`, `Window::shown_children`
- test `crates/host/src/vst3/tests.rs`: `with_no_window_type_a_plugin_with_an_editor_offers_no_view`
- test `crates/host/src/vst3/view/tests.rs`: `the_view_attaches_to_this_systems_window_only`
- test `crates/host/src/vst3/view/tests.rs`: module, `the_instance_released_before_its_view_lives_until_the_view_goes`, `a_view_released_while_attached_closes_its_editor`, `an_editor_that_panics_as_it_drops_is_a_fault_and_the_host_goes_on`, `an_editor_that_panics_in_close_and_as_it_drops_is_two_faults_and_the_host_goes_on`, `a_view_call_from_another_thread_is_refused_and_counted`, `an_editor_that_fails_to_open_is_a_fault_with_its_reason`, `an_editor_that_panics_in_open_is_a_fault_and_stays_closed`, `a_resize_and_a_tick_from_inside_open_wait_until_it_returns`, `a_removal_from_inside_open_closes_the_editor_once_it_returns`, `an_attach_after_a_removal_inside_open_is_refused_and_counted`, `an_attach_while_the_editor_closes_is_refused_and_counted`, `an_attach_after_a_removal_inside_a_tick_is_refused_and_counted`, `a_view_the_host_releases_from_inside_open_lets_its_editor_go_after_it`, `a_new_scale_while_open_asks_the_frame_for_the_editors_size_there`, `a_resize_reaches_the_editor_in_logical_pixels`

### D102. A page's files and a build without them

[Record section](decisions.md#d102-a-pages-files-and-a-build-without-them)

- `crates/build/src/lib.rs`: module, `embed_page`, `Error`, `build`, `warning`, `Built`, `File`, `walk`, `str_of`, `list_text`, `LIST_FILE`, `LIST_VARIABLE`
- `crates/webview/src/assets.rs`: `Asset`, `include_page`, `page`, `serve`, `content_type`, `page_url`, `dev_url`, `SCHEME`
- `crates/webview/src/wry_page.rs`: `builder`, `ORIGIN`
- `crates/webview/src/lib.rs`: module, `Page`, `Page::into_editor`
- `crates/webview/build.rs`: module, `main`
- `examples/gain/build.rs`: `main`
- `examples/gain/src/lib.rs`: `Gain::editor`
- `.github/workflows/ci.yml`: `page:`
- test `crates/build/src/tests.rs`: `every_file_below_the_folder_is_listed_by_its_served_path_in_order`, `files_and_folders_whose_names_start_with_a_dot_are_left_out`, `each_file_is_an_asset_that_includes_its_own_path`, `a_list_of_no_files_is_an_empty_array`, `a_quote_or_a_backslash_in_a_path_is_escaped`, `a_path_that_is_not_utf8_is_an_error_that_names_it_in_both_forms`, `an_io_error_names_its_path`, `a_built_page_is_listed_and_each_of_its_folders_is_watched`, `a_page_not_built_is_an_empty_list_that_watches_the_page_folder`, `a_built_page_with_no_index_is_left_out_and_every_build_warns`, `a_crate_with_no_page_folder_is_a_mistake_in_its_build_script`
- test `crates/webview/src/lib.rs`: `a_page_with_no_files_is_an_editor_only_where_a_dev_server_serves_it`
- test `crates/webview/src/assets.rs`: `the_root_and_each_file_are_served_with_their_content_type`, `anything_else_is_not_found`, `a_name_with_a_space_or_a_letter_outside_ascii_is_served_from_its_escaped_path`, `the_kinds_of_file_a_page_build_writes_have_their_content_types`, `the_embedded_page_at_the_scheme_unless_a_dev_server_is_given`
- test `crates/webview/src/wry_page.rs`: `the_page_built_in_is_the_page_at_the_engine_s_origin`
- test `examples/gain/tests/page.rs`: `the_built_page_renders_and_calls_the_plugin_once_answered`

### D103. The WebView's data folder

[Record section](decisions.md#d103-the-webviews-data-folder)

- `crates/host/src/data_folder.rs`: module, `data_folder`, `plugin_folder`, `NoDataFolder`, `user_data`, `runtime_folder`, `xdg`
- `crates/webview/src/platform.rs`: `WebEngine::FOLDER`, `WebEngine::fallback`
- `crates/webview/src/platform/windows.rs`: `WebView2::FOLDER`, `WebView2::fallback`
- `crates/webview/src/platform/linux.rs`: `WebKitGtk::FOLDER`, `WebKitGtk::fallback`, `Helper::running`
- `crates/webview/src/platform/macos.rs`: `WkWebView::FOLDER`, `WkWebView::fallback`, `store_id`
- `crates/webview/src/helper.rs`: `DataFolder`, `DataFolder::new`, `lock`, `temporary_folder`, `temporary_name`, `is_temporary_name`, `remove_left_behind`, `LeftBehind`, `left_behind`, `LOCK`, `TEMPORARY`
- `crates/webview/src/editor.rs`: `engine_folder`, `PageEditor::new`, `PageEditor::open`
- `crates/standalone/src/session.rs`: `Session::open`
- test `crates/host/src/data_folder/tests.rs`: `each_system_s_data_folder_comes_from_its_own_variable`, `an_unset_empty_or_relative_xdg_folder_falls_back_to_the_home_s`, `an_unset_or_empty_variable_names_no_folder_and_the_error_names_it`, `the_plugins_folder_is_its_own_below_the_base`
- test `crates/webview/src/editor.rs`: `the_engine_keeps_its_data_in_its_own_folder_in_the_plugins`
- test `crates/webview/src/platform/windows.rs`: `webview2_s_folder_keeps_its_name`
- test `crates/webview/src/platform/linux.rs`: `webkitgtk_s_folder_keeps_its_name`
- test `crates/webview/src/platform/macos.rs`: `wkwebview_s_folder_keeps_its_name`
- test `crates/webview/src/helper.rs`: `a_second_helper_on_a_locked_folder_keeps_its_data_apart_and_removes_it`, `a_temporary_folder_that_no_helper_holds_is_removed`, `a_temporary_folder_without_a_lock_file_is_removed`, `checking_a_folder_without_a_lock_file_makes_no_lock_file`, `a_helper_removes_its_folder_while_another_checks_it`, `only_a_whole_temporary_name_counts`, `a_plugin_s_folder_whose_name_starts_like_a_temporary_one_stays`, `a_lock_file_that_isn_t_a_regular_file_is_no_lock`, `a_lock_file_that_is_a_symlink_is_no_lock`, `a_symlink_with_a_temporary_folder_s_name_stays`, `helpers_remove_their_folders_while_another_removes_those_left_behind`, `a_folder_whose_lock_file_can_t_be_opened_stays`
- test `crates/host/src/data_folder/tests.rs`: `the_runtime_folder_is_xdg_s_unless_it_is_unset_empty_or_relative`
- test `crates/webview/tests/hidden_window/page.rs`: `sixteen_editors_open_in_one_process`
- `crates/host/src/presets/library.rs`: `PresetLibrary::folder`

### D104. The WebView's messages and what it takes

[Record section](decisions.md#d104-the-webviews-messages-and-what-it-takes)

- `crates/webview/src/editor.rs`: module, `ToPage`, `deliver`, `PageEditor::open`, `PageEditor::close`, `PageEditor::tick`
- `crates/webview/src/wry_page.rs`: module, `builder`, `ORIGIN`, `with_devtools`, `respond`, `answer`, `FAILED`, `NO_CONTEXT_MENU`
- `crates/webview/src/native.rs`: module, `script`, `Native`, `Native::new`, `Native::deliver`, `Native::end_session`
- `crates/webview/src/platform.rs`: module, `WebEngine`
- `crates/webview/src/platform/windows.rs`: `WebView2::open`, `set_scale`, `StartWindow`, `post_quit_again`
- `crates/webview/src/platform/macos.rs`: `WkWebView::open`
- `crates/webview/src/platform/linux.rs`: `WebKitGtk::open`, `WebKitGtk::evaluate`, `WebKitGtk::poll`, `Helper::receive`, `Helper::route`
- `crates/webview/src/helper.rs`: `Pages::open`, `ToEditor::send`, `Pages::apply`, `OpenPage::evaluate`
- test `crates/webview/tests/hidden_window/page.rs`: `a_page_has_the_size_that_it_was_opened_and_placed_with`, `a_page_whose_host_s_window_closes_as_it_starts_fails_to_open`, `a_quit_as_a_page_starts_still_reaches_the_host_s_loop`, `a_page_opens_in_a_window_of_another_dpi_awareness`
- test `crates/webview/src/wry_page.rs`: `the_page_built_in_is_the_page_at_the_engine_s_origin`
- test `crates/webview/src/wry_page.rs`: `a_file_is_served_and_a_panic_while_serving_answers_500`
- test `crates/webview/src/editor.rs`: `closing_the_editor_ends_the_pages_session`
- test `crates/webview/src/native.rs`: `a_message_reaches_the_transport_as_a_javascript_string`, `a_page_call_waits_in_the_editors_parts_and_nothing_answers_it_until_it_runs`
- `crates/webview/src/assets.rs`: `is_page`, `origin`
- `page/src/transport.ts`: `webviewTransport`, `WebViewGlobals`
- test `crates/webview/tests/hidden_window/main.rs`: module
- test `crates/webview/tests/hidden_window/page.rs`: `a_page_in_a_hidden_window_is_answered_and_its_set_reaches_the_parameter`, `a_page_whose_data_folder_cant_be_made_fails_to_open_and_shows_nothing`
- test `crates/webview/src/assets.rs`: `only_the_page_is_the_page`, `a_dev_servers_page_is_the_page_only_when_it_is_given`
- test `page/test/webviewTransport.test.ts`: `sends each message as JSON text through ipc`, `delivers what the native side posts to every listener, in order`, `carries a client's handshake both ways`

### D105. The module stays loaded once an editor has opened

[Record section](decisions.md#d105-the-module-stays-loaded-once-an-editor-has-opened)

- `crates/host/src/engine/module.rs`: module, `keep_loaded`, `on_entry`
- `crates/host/src/vst3/mod.rs`: `enter_module`, `plugin_factory`
- `crates/host/src/engine/timer/windows.rs`: `Handle::detach`
- `crates/host/src/engine/timer/run_loop.rs`: `Handle::detach`
- `crates/host/src/engine/editor.rs`: module, `EditorSlot::open`
- `crates/host/src/editor.rs`: `Editor`
- `crates/host/src/vst3/mod.rs`: module

### D106. Page-bound values

[Record section](decisions.md#d106-page-bound-values)

- `crates/bridge/src/protocol.rs`: `PageMessage::SetValue`, `NativeMessage`, `NativeMessage::Value`, `NativeMessage::Snapshot`, `NativeMessage::Channel`, `NativeMessage::Event`, `ValueState`, `ValueState::value`, `same_json`, `json_text`, `CallResult`, `CallResult::Ok`, `EncodeError`
- `crates/bridge/src/dispatcher.rs`: `Bound`, `Bound::read`, `json`, `BoundValues`, `BoundValues::value`, `Shown`, `Refusals`, `Answer::send`, `Channels::message`, `Dispatcher::new`, `Dispatcher::tick`, `Dispatcher::ready`, `Dispatcher::set_value`, `Dispatcher::value_state`, `Dispatcher::event`
- `crates/host/src/commands/private.rs`: `Encoded`, `Task`, `AsResult::encode`, `AsValue::encode`, `encode`
- `crates/host/src/commands/calls.rs`: `Reply`, `Reply::result`, `Reply::message`
- `crates/host/src/commands/channel.rs`: `Channel::send`
- `crates/host/src/mailbox.rs`: `Returned`
- `crates/host/src/parts.rs`: `read_back`, `Driver::call`, `Driver::messages`, `Driver::hear`
- `crates/macros/src/commands.rs`: `Command::now`
- `crates/webview/src/native.rs`: `PageReply`
- `crates/webview/src/lib.rs`: `Page::values`
- `page/src/client.ts`: `bindValue`, `BoundValue`
- `page/src/held.ts`: `ValueWrite`, `HeldValue`
- `page/src/hooks.ts`: `useValue`, `UseValueResult`
- `page/src/native.ts`: `isValueState`
- `examples/gain/src/lib.rs`: `Gain::editor`
- test `crates/bridge/tests/dispatcher.rs`: `a_ready_of_this_version_is_answered_with_every_parameter_and_value_in_order`, `a_load_an_undo_and_the_plugins_own_write_of_a_value_reach_the_page_at_the_next_tick_once`, `a_set_value_is_the_users_write_one_undo_step_and_is_answered`, `a_set_value_of_the_wrong_type_stores_nothing_is_counted_and_answered_with_the_value_held`, `a_set_value_naming_a_key_the_plugin_does_not_bind_is_dropped_and_counted`, `a_second_ready_answers_with_the_values_as_they_are_then`, `a_value_bound_twice_panics`, `an_f32_reaches_the_page_as_its_own_shortest_text`, `an_f64_reaches_the_page_with_its_full_precision`, `a_value_that_serde_cannot_write_panics_in_a_debug_build`, `a_value_that_serde_cannot_write_is_null_in_a_release_build`, `a_non_finite_float_reaches_the_page_as_null`, `a_structs_fields_come_in_declaration_order_and_a_btree_maps_keys_sorted`, `an_f32_reaches_the_page_as_the_same_text_on_every_path`, `an_events_non_finite_float_reaches_the_page_as_null`, `an_event_that_serde_cannot_write_fails_and_posts_nothing`
- test `crates/bridge/tests/frame_text.rs`: module, `a_frame_reaches_the_page_as_the_text_that_serde_writes_for_its_type`, `a_frames_size_and_the_time_to_send_it`
- test `crates/bridge/src/protocol.rs`: `a_value_state_is_encoded_with_its_text_as_it_is`, `value_states_are_equal_when_their_values_are_the_same_json`, `a_value_too_deep_to_parse_equals_only_its_own_text`, `a_decoded_value_message_equals_the_one_encoded`, `a_reply_a_channels_message_and_an_event_are_encoded_with_their_text_as_it_is`, `messages_are_equal_when_they_are_the_same_json`, `a_message_too_deep_to_parse_equals_only_its_own_text`, `a_message_compares_each_text_that_it_carries_as_the_text_alone_compares`, `a_decoded_reply_channels_message_and_event_equal_the_ones_encoded`
- test `crates/host/tests/commands.rs`: `a_result_reaches_the_reply_as_the_json_text_that_serde_writes_for_it`, `a_test_reads_a_result_as_the_page_reads_its_text`, `a_test_that_cannot_read_a_result_back_panics`
- test `crates/host/src/commands/channel.rs`: `a_message_crosses_as_the_json_text_that_serde_writes_for_it`, `a_message_that_does_not_encode_fails_after_the_page_is_gone`
- test `crates/webview/src/native.rs`: `each_path_reaches_the_page_as_the_text_that_serde_writes`
- test `crates/bridge/tests/alloc_gate.rs`: `a_tick_with_nothing_moved_does_not_allocate`
- test `crates/webview/tests/hidden_window/page.rs`: `a_page_in_a_hidden_window_is_answered_and_its_set_reaches_the_parameter`
- test `page/test/useValue.test.ts`: module
- test `page/test/client.test.ts`: `caches the snapshot's values and later value messages`, `onValue fires for each later value of its key only, never a parameter's of the same name`, `writes before the snapshot wait, the latest of a key replacing the rest until a held call`
- test `page/test/held.test.ts`: `held writes and barriers keep their order, gestures, values at each barrier and bound`, `a value's key never meets a parameter's of the same name`

### D107. The keyboard goes back to the host

[Record section](decisions.md#d107-the-keyboard-goes-back-to-the-host)

- `page/src/keys.ts`: module, `HAND_BACK`, `needsKeys`, `watchKeys`, `KeyScope`, `POINTER_INPUTS`
- `page/src/transport.ts`: `webviewTransport`, `WebViewGlobals`, `isKeyScope`
- `crates/webview/src/editor.rs`: module, `from_page`, `hand_back`, `HandBack`, `PageEditor::open`
- `crates/webview/src/platform.rs`: `WebEngine::focus_host`
- `crates/webview/src/platform/windows.rs`: `WebView2::focus_host`
- `crates/webview/src/platform/linux.rs`: `WebKitGtk::focus_host`
- `crates/webview/src/platform/macos.rs`: `WkWebView::focus_host`
- `crates/webview/src/helper.rs`: `take_keys_at_a_click`, `select_keys`, `Keyboard`, `Keyboard::give_to_page`, `Keyboard::give_to_host`, `Keyboard::send`, `XEmbed`
- `crates/webview/src/native.rs`: `HAND_BACK`, `Native::in_command`
- `crates/host/src/editor.rs`: `EditorParts::in_command`
- `crates/webview/src/lib.rs`: module
- `crates/webview/tests/fixtures/shell.json`: module
- `examples/gain/page/src/Gain.tsx`: `LabelField`
- test `crates/webview/src/editor.rs`: `the_hand_back_reaches_no_dispatcher_and_any_other_text_does`, `a_hand_back_with_no_webview_open_does_nothing`, `a_hand_back_while_a_command_runs_is_dropped`
- test `crates/host/tests/commands.rs`: `the_parts_say_a_command_runs_only_while_one_does`
- test `crates/webview/tests/hidden_window/page.rs`: `a_key_over_the_page_reaches_the_host_unless_the_page_holds_the_keyboard`, `the_hand_back_makes_the_host_s_view_the_first_responder`, `keyboard`
- test `crates/webview/src/native.rs`: `the_hand_back_is_the_fixtures_text`
- test `page/test/keys.test.ts`: module
- test `page/test/webviewTransport.test.ts`: `the hand-back is the shell fixture's text`, `gives the keyboard back through ipc, before the snapshot too, never held by the client`, `watches nothing outside a plugin's window, with no ipc`, `the memory transport gives nothing back`

### D108. The host is told of state it does not list

[Record section](decisions.md#d108-the-host-is-told-of-state-it-does-not-list)

- `crates/host/src/engine/mod.rs`: `Engine`, `HostLink::state_changed`, `Engine::tell_host`, `Engine::take_unlisted`, `Engine::linked`
- `crates/host/src/engine/presets.rs`: `Programs`, `Engine::choose_factory`, `Engine::select_requested`, `Engine::take_preset_named`
- `crates/host/src/vst3/component.rs`: `state_changed`
- `crates/host/src/cabi/instance.rs`: `state_changed`
- `crates/host/src/cabi/abi.rs`: `RESTART_STATE`, `ABI_VERSION`
- `adapters/juce/HaptoPluginProcessor.cpp`: `PluginProcessor::onRestart`
- `crates/host/src/state.rs`: `SavedState::take_changed`, `SavedState::load`
- `crates/host/src/state/run_time.rs`: `RunTimeSaved::set_all_learned`, `RunTimeSaved::settle_learned`, `RunTimeSaved::take_learned_changed`, `RunTimeSaved::hold`
- `crates/host/src/parts/run_time.rs`: `Ticked::assign_held`
- `crates/session/src/session.rs`: `Session::take_changed`, `same`
- `crates/session/src/ui.rs`: `UiState::capture`
- `crates/params/src/host_events.rs`: `MIDI_CHANGE_TICKS`, `HostQueue::mark_unlisted`, `HostQueue::mark_midi_change`, `HostEventDrain::tick`, `HostEventDrain::take_midi_change`
- `crates/params/src/set.rs`: `ParamSet::take_unlisted`, `ParamSet::mark_midi_change`, `ParamSet::forget_untold`, `AudioParams::changed_by_midi`
- `crates/params/src/ui.rs`: `UiState::write`
- test `crates/host/src/engine/tests/told.rs`: module
- test `crates/host/src/engine/tests/shown.rs`: `reaper_is_shown_nothing_and_every_other_host_is`
- test `crates/host/src/vst3/tests/presets.rs`: `a_program_change_event_loads_its_preset_and_moves_the_program`
- test `crates/host/src/vst3/tests/registered.rs`: `a_host_that_read_the_list_is_shown_what_it_writes_to_a_tied_parameter`
- test `crates/host/src/vst3/tests.rs`: `values_that_move_while_no_handler_is_linked_are_told_to_the_next_one`
- test `crates/host/src/cabi/tests/shown.rs`: module
- test `crates/host/src/au/tests/presets.rs`: `a_program_change_loads_its_preset_and_names_it_present`
- test `crates/host/tests/registered_routing.rs`: `a_tied_controller_moves_its_parameter_in_its_block_and_leaves_the_block`
- test `crates/host/src/vst3/tests/told.rs`: module
- test `crates/host/src/cabi/tests/told.rs`: module
- test `crates/host/src/state/run_time/tests.rs`: `a_captured_mapping_that_differs_is_a_change_unless_a_load_holds_or_left_it`
- test `crates/session/tests/changed.rs`: module
- test `crates/params/tests/run_time.rs`: `an_edit_to_a_parameter_made_at_run_time_leaves_a_mark_and_no_other_write_does`

### D109. The plugin author's command

[Record section](decisions.md#d109-the-plugin-authors-command)

- `crates/cli/src/main.rs`: module, `Cli`, `Command`, `command_line`, `main`, `parse_as`
- test `crates/cli/src/tests.rs`: `the_declarations_are_sound`, `each_command_is_read_by_its_name_and_says_its_help`
- `crates/cli/src/workspace.rs`: `Workspace::find`, `Workspace::plugin`, `Package::plugin`, `Workspace::warn_of_another_version`, `locked_version`
- `crates/cli/src/bundle.rs`: module, `Line`, `build`, `build_native`, `cargo_build`, `quoted`, `Bundle`, `file_name`, `module_of`, `Bundle::install`, `Bundle::installed`, `copy_error`, `mirror`, `copy_file`
- `crates/cli/src/bundle/layout.rs`: module, `Folder`, `Layout`, `PE`, `ELF`, `MACH_O`, `Place`, `Layout::of`, `Layout::paths`, `Layout::install_folder`
- `crates/cli/src/bundle/mach_o.rs`: module, `MINIMUM_MACOS`, `TARGETS`, `Kind`, `CREATOR`, `Universal`, `Universal::new`, `Universal::of`, `Universal::build`, `Universal::build_module`, `Universal::write_info_and_sign`, `Universal::plist`, `check_targets`
- test `crates/cli/src/bundle/mach_o/tests.rs`: `the_bundle_takes_the_plugin_s_id_and_a_version_of_numbers`, `a_plugin_with_no_id_has_no_macos_bundle`, `the_plist_names_the_bundle_and_escapes_its_text`, `plutil_accepts_the_plists`
- `crates/cli/src/bundle/plist.rs`: module, `Value`, `Value::write`, `document`, `escape_xml`
- `crates/cli/src/bundle/format.rs`: module, `Format`, `Arch`, `Format::of_system`, `Format::read_file`, `Format::read`
- `crates/cli/src/tool.rs`: `Artifact`, `Artifact::read`, `build`
- `crates/cli/src/page.rs`: `build`, `install`, `packages`, `scripts`
- `crates/cli/src/validate.rs`: module, `Options`, `PLUGINVAL_ARGS`, `pluginval_command`, `Validator`, `run_validator`, `program`, `pluginval_to_run`, `FIND_PLUGINVAL`
- `crates/cli/src/juce.rs`: `Options`, `settings_test`
- `crates/cli/src/tool.rs`: `generating_test`, `in_ci`, `executable`
- test `crates/cli/src/tool/tests.rs`: `ci_is_set_only_by_a_value`, `a_binary_is_found_by_its_name_with_its_executable`
- `crates/cli/src/page_bindings.rs`: module, `ARG`, `FILE`, `HEADER`, `Stale`, `Stale::of_ci`, `Writer`, `Writer::new`, `Writer::build`, `Writer::write`, `Writer::check`, `Writer::bindings`, `bindings_path`, `update`, `matches`
- test `crates/cli/src/page_bindings/tests.rs`: `a_file_is_current_only_when_it_holds_what_the_app_writes`, `a_stale_file_is_written_over_unless_ci_is_set`, `a_missing_file_is_written_with_its_folder`, `a_current_file_passes_and_is_not_written_again`, `a_stale_file_fails_and_stays_or_is_written_over`, `an_app_that_fails_or_is_missing_is_named_and_leaves_no_file`, `each_kind_s_bindings_start_with_its_header`, `the_file_that_this_command_reads_is_the_one_the_app_writes`
- `crates/cli/src/workspace.rs`: `Plugin::standalone_bin`
- `crates/cli/src/check.rs`: module, `Options`, `run`
- `crates/standalone/src/options.rs`: `Command`, `Command::parse`, `USAGE`
- test `crates/standalone/src/options/tests.rs`: `the_page_bindings_are_written_when_their_flag_comes_alone_with_its_folder`
- `crates/standalone/src/page_bindings.rs`: module, `bindings`, `write`
- test `crates/standalone/src/page_bindings/tests.rs`: `the_bindings_hold_each_declaration_and_value`, `the_bindings_are_written_into_the_folder_that_the_command_line_names`
- test `crates/standalone/tests/app.rs`: `writes_the_page_bindings_and_exits`
- `crates/standalone/src/lib.rs`: `run`
- `.github/workflows/ci.yml`: `validators:`
- `crates/cli/src/dev.rs`: module, `Line`, `App::of`, `Copies`, `RELAUNCH`, `Ended`, `Ended::of`, `Seen`, `Build`, `Next`, `after_build`, `build_app`, `app_command`, `PageSource`, `page_source`, `in_app`, `Running::ended`, `Running::quit`, `check_system`, `APP_SYSTEMS`, `helper_failed`, `Built`, `keep`
- `crates/cli/src/helper.rs`: module, `HELPER`, `needed_by`, `webview_of`, `build_beside`, `put_beside`
- `crates/cli/src/tool.rs`: `Artifact::is`
- `crates/cli/src/serve.rs`: module, `Options`, `run`
- `crates/cli/src/watch.rs`: module, `Watch::fingerprint`, `TEMPORARY`, `WORKSPACE`, `walk`
- `crates/cli/src/info.rs`: module, `OLDEST_RUST`, `OLDEST_NODE`, `OLDEST_PIPEWIRE`, `OLDEST_MACOS`, `OLDEST_WEBVIEW2`, `WEBVIEW2_KEYS`, `SDK_KEY`, `XKBCOMMON_X11`, `run`, `System`, `Need`, `Need::line`, `Found`, `Problem`, `Verdict`, `Verdict::fails`, `Line`, `Version`, `Version::parse`, `Version::is_at_least`, `first_version`, `found_tool`, `found_query`, `program_exists`, `check`, `find_rust`, `find_msvc`, `find_build_tools`, `find_windows_sdk`, `find_webview2`, `find_rust_targets`, `find_libraries`, `find_shared`, `find_libclang`, `is_libclang`, `lists`, `find_pluginval`, `report`, `outcome`
- `crates/cli/src/info/machine.rs`: module, `Machine`, `RunError`, `ThisMachine`
- `crates/cli/src/info/needs.rs`: module, `Library`, `LIBRARIES`, `rust`, `msvc_toolchain`, `msvc`, `windows_sdk`, `cc`, `xcode_tools`, `rust_targets`, `node`, `npm`, `webview2`, `macos`, `pkg_config`, `xkbcommon_x11`, `pipewire`, `libclang`, `pluginval`
- test `crates/cli/src/info/tests.rs`: `Fake`, `node_s_floor_is_the_one_of_each_major_version_that_vite_8_takes`, `a_tool_s_line_says_whether_it_is_there_new_enough_and_usable_and_what_to_do`, `a_library_s_line_says_the_same_and_names_its_package_on_debian_and_ubuntu`, `a_tool_that_isn_t_there_is_missing_and_one_that_failed_is_unusable`, `each_system_checks_its_own_tools_in_the_order_a_new_machine_installs_them`, `a_machine_with_nothing_lacks_every_tool_and_can_t_check_linux_s_libraries`, `windows_needs_the_msvc_toolchain_its_build_tools_and_an_sdk_for_the_processor`, `a_mac_needs_both_rust_targets_and_xcode_s_tools_that_run`, `linux_s_libraries_are_read_through_pkg_config_and_ldconfig`, `libclang_counts_only_with_clang_s_headers_or_where_libclang_path_points`, `pluginval_is_found_as_the_validator_s_command_starts_it`, `the_report_aligns_its_columns_and_says_what_to_do_below_each_line_that_is_not_ok`, `the_command_fails_only_when_something_that_hapto_needs_is_wrong`, `this_machine_has_the_rust_and_the_linker_that_built_these_tests`, `the_floors_that_this_command_copies_are_the_ones_hapto_holds`
- `crates/cli/src/page.rs`: `DevServer::start`, `server_args`, `DevServer::wait`, `PAGE_DEV_URL`, `prepare`, `claim`, `linked`
- `crates/cli/src/init.rs`: module, `Options`, `Identity::new`, `folder_name`, `class_id`, `subtype`, `au_code`, `write`, `checkout`, `crate_name`, `COMMON`, `is_page_file`, `KindTemplate`, `EFFECT`, `INSTRUMENT`, `Kind`, `Kind::template`, `Template`, `Template::files`, `Template::takes`, `Options::template`, `NewCrate`, `NewCrate::new`, `NewCrate::render`, `placeholder`, `sections`, `MADE`, `TAKEN`, `KEYWORDS`, `CRATES`, `cd_line`
- `crates/cli/template/Cargo.toml.tmpl`: `[package.metadata.hapto]`, `[profile.release]`
- test `crates/cli/src/init/tests.rs`: `a_folders_name_gives_the_crate_its_type_and_its_names`, `names_the_template_cannot_take_are_refused`, `names_the_generated_code_could_not_compile_are_refused`, `every_hapto_crate_a_template_depends_on_is_a_refused_name`, `a_folder_git_alone_holds_takes_the_new_crate`, `the_folder_s_name_is_read_from_a_dot_or_a_dot_dot_too`, `every_type_a_template_file_imports_is_taken`, `init_refuses_a_name_the_bundle_or_the_module_cannot_take`, `a_vendor_with_no_letters_cannot_make_the_default_id`, `the_au_subtype_is_drawn_at_random_and_the_manufacturer_is_the_vendor_s`, `each_init_writes_a_fresh_version_4_class_id`, `every_placeholder_of_every_file_is_filled`, `a_new_crate_is_written_only_into_a_new_or_empty_folder`, `the_folder_and_flags_are_read`, `a_page_s_sections_are_written_with_the_page_alone`, `every_section_of_every_file_is_closed`, `each_kind_is_written_with_its_own_files_and_the_page_s_when_asked`, `every_kind_placeholder_is_one_a_shared_file_names`, `the_flags_choose_the_template`, `each_kind_refuses_the_names_of_its_own_code`, `a_crate_without_its_page_names_no_web_view`, `every_file_in_the_template_folder_is_written`, `every_taken_name_is_one_a_template_file_uses`, `each_kind_s_page_controls_parameters_that_it_declares`, `every_template_builds_and_passes_its_tests`, `a_new_effect_s_release_bundle_names_no_folder_of_its_author_s`, `the_next_step_quotes_a_folder_with_a_space_and_skips_the_one_it_ran_in`
- test `crates/cli/src/page/tests.rs`: `a_package_the_page_links_by_file_is_found`, `a_port_something_listens_on_is_refused`, `a_port_that_nothing_listens_on_is_claimed`, `a_held_port_is_refused_before_the_page_s_packages_are_installed`, `the_dev_server_keeps_to_its_port_and_never_clears_the_terminal`
- test `crates/cli/src/dev/tests.rs`: `host_is_the_dev_host_and_names_no_host_of_its_own`, `the_app_reads_its_page_from_this_server_or_from_none`, `the_relaunch_code_and_the_page_variable_are_the_ones_the_app_uses`, `an_app_closed_while_it_rebuilt_ends_the_session`, `the_standalone_app_runs_with_its_dev_session`, `a_crate_with_no_standalone_binary_is_told_how_to_add_one`, `each_run_is_a_fresh_numbered_copy_of_the_build`, `only_a_clean_close_ends_the_session_and_a_crash_waits_for_a_build`, `a_debug_app_takes_its_page_from_the_server_and_a_release_one_built_in`, `copies_an_earlier_session_left_are_cleared_and_one_still_there_is_passed`, `dev_refuses_a_system_that_the_app_does_not_run_on_before_it_starts_anything`
- test `crates/cli/src/dev/tests.rs`: `the_names_that_this_command_copies_are_the_ones_the_app_s_crates_hold`, `a_helper_that_fails_to_build_stops_only_the_dev_host`, `the_session_starts_the_app_from_its_own_copy_of_each_build`
- test `crates/cli/src/helper/tests.rs`: `the_hapto_webview_that_a_build_links_is_found_by_its_manifest`, `the_helper_goes_beside_the_app_again_only_when_it_was_rebuilt`
- test `crates/cli/src/serve/tests.rs`: `with_no_arguments_it_serves_the_found_crate_on_the_dev_port`, `the_crate_and_port_are_read_and_bad_ones_refused`
- test `crates/cli/src/watch/tests.rs`: `a_written_added_or_removed_source_changes_the_fingerprint`, `the_page_and_target_are_not_watched`, `an_editor_s_temporary_files_are_not_watched_but_an_included_one_is`, `a_file_swapped_for_one_as_old_changes_the_fingerprint`, `the_workspace_s_own_files_are_watched_too`
- `.cargo/config.toml`: `hapto = "run --quiet --package cargo-hapto --"`
- test `crates/cli/src/workspace/tests.rs`: `with_no_name_the_plugin_is_the_one_the_folder_is_in_or_the_only_one`, `a_crate_that_is_no_plugin_is_refused_by_name`, `the_locked_version_is_the_one_line_after_the_name`
- test `crates/cli/src/page/tests.rs`: `packages_are_installed_only_when_missing_or_stale`, `a_page_with_no_lockfile_resolves_its_packages`, `a_page_is_type_checked_before_it_is_built`
- test `crates/cli/src/bundle/tests.rs`: `build_checks_what_the_bundle_needs_before_it_starts_anything`, `the_module_is_the_one_cargo_wrote_for_the_cdylib`, `a_held_module_says_to_quit_the_host_on_windows`, `a_name_no_file_can_hold_still_lays_the_bundle_out_in_its_folder`, `a_name_is_written_as_a_file_name_or_refused`, `an_install_leaves_the_file_that_a_host_holds_as_it_was`, `an_install_removes_what_the_new_bundle_lacks`, `a_refused_system_copy_needs_root_off_windows_and_an_administrator_on_it`, `a_path_in_the_root_commands_means_nothing_to_the_shell`
- test `crates/cli/src/bundle/layout/tests.rs`: `the_bundle_holds_the_module_under_its_architecture`, `each_format_has_its_own_bundle_layout`, `each_install_folder_is_under_its_variable_or_at_its_path`
- test `crates/cli/src/bundle/format/tests.rs`: `each_format_s_machine_number_reads_as_its_processor`, `a_module_for_another_processor_is_refused_with_its_machine`, `a_32_bit_or_big_endian_elf_module_is_refused`, `unknown_or_truncated_headers_are_refused`, `each_system_builds_modules_of_its_own_format`, `a_module_built_here_reads_as_this_system_s`
- test `crates/cli/src/tool/tests.rs`: `a_binary_s_executable_and_freshness_are_read`, `a_library_s_files_are_read`, `a_message_that_names_no_artifact_is_passed_over`
- `crates/cli/template/build.rs.tmpl`: `hapto_build::embed_page`
- `crates/cli/template/page/vite.config.ts.tmpl`: `@hapto/page/vite`
- `page/vite/index.js`: `hapto`, `TARGET`
- test `page/test/vite.test.ts`: `a page gets a relative base, a target for every web view and React's dedupe`, `a base and a target that the page sets are kept, and its dedupe adds to React's`, `a page built with the plugin loads its files from relative URLs`
- `.github/workflows/ci.yml`: `template:`

### D110. The standalone exporter and app

[Record section](decisions.md#d110-the-standalone-exporter-and-app)

- `crates/host/src/standalone.rs`: module, `Standalone`, `Standalone::activate`, `Standalone::tick`, `Standalone::editor`, `Standalone::load`, `LoadRefused`, `StandaloneAudio::process`, `StandaloneBlock`, `StandaloneBlock::new`, `StandaloneBlock::with_midi`, `StandaloneEditor::open`, `StandaloneEditor::set_scale`, `MAX_CHANNELS`, `Link`, `partly_overlapping`
- `crates/host/src/engine/mod.rs`: `Engine::editor`, `Engine::tick_editors`
- `crates/host/src/engine/editor.rs`: `EditorSlot::takes_scale`, `EditorSlot::set_scale`
- test `crates/host/src/engine/editor/tests.rs`: `a_scale_that_is_no_positive_number_is_refused_by_the_slot_itself`
- `crates/standalone/src/lib.rs`: module, `main`, `App::run`, `end`
- test `crates/standalone/tests/app.rs`: `on_windows`, `wait_for_good_at_exit`, `writes_the_page_bindings_and_exits`
- `crates/standalone/src/keyboard.rs`: module, `Note`, `Posted`, `Link`, `Sender`, `KeysIn`, `KeysIn::join`, `Lights`
- `crates/standalone/src/keyboard/window.rs`: module, `Keyboard`, `CLOSED`
- test `crates/standalone/src/keyboard/tests.rs`: module
- test `crates/standalone/src/block/tests.rs`: `the_keyboard_s_notes_reach_the_plugin_ahead_of_the_inputs_midi`
- test `crates/standalone/tests/alloc_gate.rs`: `the_apps_callback_plays_the_keyboard_into_the_plugin_and_does_not_allocate`, `the_dev_hosts_callback_plays_the_keyboard_through_each_format_and_does_not_allocate`
- `crates/standalone/build.rs`: module, `SYSTEMS`
- `crates/standalone/Cargo.toml`: `[target.'cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))'.dependencies]`
- test `crates/standalone/src/tests.rs`: `the_dependency_table_names_the_systems_that_the_build_script_lists`
- `crates/standalone/src/app.rs`: `run`, `start_audio`, `load_saved`, `App`, `App::check_audio`, `App::look`, `App::open_audio`, `App::stop_audio`, `App::silence`, `Audio`, `minimized`, `EditorShown`, `title`, `TICK`, `KEEP`, `quit_when_stdin_closes`, `tick_from_a_thread`, `quit_at_signals`, `Wake`, `App::periodic`, `TitleShows`, `silence_note`, `App::retitle`, `App::finish`, `App::exiting`
- `crates/standalone/src/block.rs`: `Player`, `Player::play`, `Player::of_app`, `Render`
- `crates/standalone/src/app.rs`: `BLOCK`
- `crates/standalone/src/device.rs`: `AudioSystem`, `AudioSystem::open_default_output`, `Output::start`, `Playing`, `Playing::error`, `DeviceError`, `Heard`, `KINDS`, `Answer`, `answer`, `Output::id`, `AudioSystem::default_output_id`, `LOOK`, `Look`, `look`, `say_once`, `text`
- `crates/standalone/src/session.rs`: module, `Session::open`, `Session::saved_block`, `Session::hold`, `Session::keep`, `Kept`, `write_whole`, `Session::saved_path`, `Session::held_note`
- `crates/standalone/src/signal.rs`: `Signal`, `Generator::fill`, `LEVEL`
- `examples/gain/src/bin/standalone.rs`: `main`
- test `crates/host/src/standalone/tests.rs`: `a_block_before_an_activation_is_silence_and_after_it_plays`, `channels_past_the_most_are_passed_over`, `inputs_that_are_one_buffer_play_and_ones_that_share_part_of_one_do_not`, `the_editor_opens_in_the_apps_window_ticks_with_the_app_and_closes_as_it_drops`, `a_teardown_frees_the_plugin_only_once_no_audio_side_is_left`, `an_editor_may_outlive_the_app_and_frees_the_plugin_as_it_drops`, `a_teardown_while_the_audio_thread_plays_leaks_the_engine_and_silences_it`, `a_migration_that_panics_refuses_the_load_and_counts_a_fault`, `an_activation_that_panics_is_refused_as_a_panic`, `an_editor_that_panics_as_it_drops_is_a_fault_and_the_app_goes_on`, `a_plugin_that_panics_as_it_drops_is_a_fault_and_the_app_goes_on`, `a_panic_while_the_editor_opens_is_refused_as_one`, `an_open_refused_while_the_editor_is_still_in_a_call_is_a_fault`, `a_scale_that_is_no_positive_number_is_passed_over`, `a_block_of_no_frames_does_not_play_and_its_outputs_are_silence`, `a_plugin_with_no_channels_plays_its_midi_for_the_frames_it_is_given`
- test `crates/standalone/src/block/tests.rs`: `the_sound_is_the_same_whatever_the_cut`, `a_mono_plugin_plays_on_every_channel_and_a_missing_output_is_silent`, `a_plugin_with_no_channels_is_given_each_blocks_frames_and_its_midi`
- test `crates/standalone/src/session/tests.rs`: `a_kept_block_is_there_at_the_next_run`, `an_unchanged_block_is_not_written_again`, `a_held_session_writes_nothing_over_its_block`, `a_block_that_cannot_be_read_is_held_not_taken_for_none`
- test `crates/standalone/src/device/tests.rs`: `each_kind_of_error_either_plays_on_or_opens_the_default_again`, `each_kind_survives_the_atomic_and_an_unknown_place_reads_as_other`, `a_device_that_went_away_says_so_and_every_other_kind_keeps_cpal_s_text`, `a_look_keeps_moves_stops_opens_or_waits_by_the_two_ids`, `a_failure_repeated_at_every_look_is_said_once_and_again_when_it_changes`
- test `crates/standalone/src/app/tests.rs`: `a_block_the_plugin_refuses_is_kept_as_it_was`, `a_block_the_plugin_takes_is_kept_as_it_changes`, `a_minimized_window_s_size_is_none_to_hand_an_editor`, `the_window_s_title_says_what_it_shows_of_the_editor`, `the_window_s_title_counts_the_faults_beside_what_else_it_says`, `the_window_s_title_says_the_audio_stopped_until_it_plays_again`, `an_effect_s_inputs_are_said_to_hear_silence_and_an_instrument_s_are_not`, `a_refused_block_s_line_says_where_it_is_and_how_to_start_afresh`, `a_block_the_plugin_takes_says_nothing`
- `crates/standalone/Cargo.toml`: `features = ["realtime"]`

### D111. The dev host

[Record section](decisions.md#d111-the-dev-host)

- `crates/standalone/src/dev_host/mod.rs`: module, `run`, `start_again`, `DevHost::periodic`, `DevHost::tick`, `DevHost::look`, `DevHost::handle`, `DevHost::show`, `DevHost::keep`, `DevHost::finish`
- `crates/standalone/src/dev_host/hosted.rs`: module, `Hosted`, `Param`, `kind_text`, `Vst3`, `Vst3Audio`, `Cabi`, `CabiAudio`, `MAX_CHANGES`
- `crates/standalone/src/dev_host/pending.rs`: module, `Pending::set`, `Pending::take`
- `crates/standalone/src/dev_host/audio.rs`: module, `Device`, `System`, `Audio::open`, `Audio::start_first`, `Audio::start`, `Audio::play`, `Audio::check`, `Audio::look`, `Audio::move_on`, `Audio::start_again`, `Audio::halt`, `Audio::adopt`, `Audio::stopped`, `Audio::running`, `Audio::change`, `Audio::reactivate`, `Audio::stop`, `Audio::resume`, `Audio::set_signal`, `Audio::restart`, `Audio::silence`, `Audio::events`
- `crates/standalone/src/dev_host/mod.rs`: `DevHost::keep_audio`
- test `crates/standalone/src/dev_host/audio/tests.rs`: `a_start_the_plugin_refuses_brings_back_the_settings_that_last_ran`, `kept_settings_the_plugin_refuses_fall_back_to_the_device_s_own`, `a_plugin_refused_even_at_the_device_s_own_settings_still_lets_the_dev_host_start`, `a_device_that_does_not_start_leaves_the_plugin_stopped`, `an_error_the_device_plays_on_after_is_only_logged`, `a_new_default_while_processing_moves_the_plugin_there_and_reactivates_it`, `a_new_default_that_lacks_the_rate_takes_its_own_and_the_settings_are_kept`, `an_error_drops_the_stream_and_the_next_look_opens_the_default`, `no_default_stops_processing_with_the_note_and_a_new_one_starts_it_again`, `a_start_that_fails_after_a_move_is_tried_at_each_look_and_logged_once`, `after_stop_a_new_default_is_taken_and_not_started_and_start_plays_on_it`, `a_stop_a_start_or_a_reactivation_ends_the_wait_for_a_device`, `once_the_plugin_plays_again_a_later_refusal_is_not_tried_at_a_look`, `a_move_clears_the_note_of_an_earlier_refusal`
- `crates/standalone/src/dev_host/hosted.rs`: `Hosted::stop`
- `crates/standalone/src/settings.rs`: module, `Settings`, `Blocks`, `offered`, `STANDARD_RATES`, `MAX_BLOCKS`
- `crates/standalone/src/block.rs`: module, `Plan`, `Plan::recent`, `RECENT`, `Cut::next`, `preview`, `Player::play_block`
- `crates/standalone/src/device.rs`: `Output::rates`, `Output::start`
- `crates/standalone/src/session.rs`: `Session::audio`, `Session::set_audio`
- `crates/standalone/src/dev_host/panel.rs`: module, `Page`, `BAR_PAGE`, `SETTINGS_PAGE`, `Panel::open`, `Panel::place`, `Panel::poll`
- `crates/standalone/src/dev_host/mod.rs`: `DevHost::panel_messages`
- `crates/webview/src/panel.rs`: module, `Panel`, `Panel::open`, `Panel::poll`
- test `crates/webview/tests/hidden_window/page.rs`: `a_panel_s_page_reaches_its_tool_and_stays_on_its_page`
- `crates/standalone/src/dev_host/layout.rs`: module, `lay_out`, `window_for`, `BAR`, `NO_EDITOR`, `SETTINGS`
- `crates/standalone/src/dev_host/windows.rs`: module, `DevHost::open_window`, `DevHost::open_settings`, `DevHost::settings_event`, `DevHost::resized`, `DevHost::follow_the_view`, `fit`
- `crates/standalone/src/dev_host/bar.html`: module
- `crates/standalone/src/dev_host/message.rs`: `BarShown`, `BarShown::status`
- `crates/standalone/src/dev_host/mod.rs`: `SettingsWindow`, `Told`, `PageState`
- `crates/standalone/src/dev_host/settings.html`: module
- `crates/standalone/src/dev_host/activity.rs`: module, `Activity`, `Entry`, `What`, `KEPT`
- `crates/standalone/src/dev_host/saved.rs`: module, `FirstLoad`, `FirstLoad::of`, `FirstLoad::holds`, `LastSave`, `LastSave::fresh`, `LastSave::recent`
- `crates/standalone/src/dev_host/learned.rs`: module, `learned`
- `crates/standalone/src/signal.rs`: `Signal::index`, `Generator::set`
- `crates/host/src/vst3/test_host/window.rs`: module, `ChildWindow`, `ChildWindow::new`, `ChildWindow::place`
- test `crates/host/src/vst3/view/tests.rs`: `the_view_opens_in_a_child_window_a_host_places_in_its_own`
- `crates/standalone/src/dev_host/message.rs`: `Message::read`, `Shown::script`, `AudioChange`, `AudioChange::apply`
- `crates/standalone/src/dev_host/format.rs`: `Format`, `Call`
- `crates/standalone/src/session.rs`: `RELAUNCH`, `Session::format`, `Session::set_format`
- `crates/host/src/vst3/test_host/view.rs`: `TestView::attach`
- `crates/cli/src/dev.rs`: `RELAUNCH`, `App::of`
- test `crates/standalone/src/dev_host/pending/tests.rs`: `a_change_reaches_the_next_block_once_by_its_host_id`, `changes_past_the_room_wait_for_the_next_block`
- test `crates/standalone/src/dev_host/message/tests.rs`: `a_set_and_a_switch_are_read`, `what_is_shown_reaches_the_page_as_one_update`
- test `crates/standalone/src/dev_host/layout/tests.rs`: `the_view_fills_the_window_below_the_bar`, `with_no_view_the_bar_fills_the_window`, `the_window_fits_the_view_with_the_bar_above`
- test `crates/standalone/src/dev_host/message/tests.rs`: `the_bar_shows_the_format_the_audio_and_the_faults`
- test `crates/standalone/src/session/tests.rs`: `the_dev_hosts_format_is_kept`, `the_dev_hosts_audio_settings_are_kept`
- test `crates/standalone/src/dev_host/hosted/tests.rs`: `a_change_of_rate_and_maximum_reactivates_the_plugin_in_each_format`, `awkward_blocks_play_with_no_fault_in_each_format`, `each_format_lists_the_parameters_by_kind_with_hapto_s_host_ids`, `a_block_that_is_not_a_saved_one_is_refused_in_each_format`, `a_plugin_stopped_twice_starts_again_with_no_fault_in_each_format`, `a_control_moved_while_processing_is_stopped_lands_in_each_format`
- test `crates/standalone/src/settings/tests.rs`: `only_the_standard_rates_the_device_takes_are_offered`, `kept_settings_come_back_only_when_the_device_still_takes_them`
- test `crates/standalone/src/block/tests.rs`: `the_sound_is_the_same_whatever_the_cut`, `the_preview_is_what_a_player_cuts`, `as_the_device_asks_cuts_each_buffer_at_the_maximum`, `awkward_blocks_hold_one_frame_none_and_one_past_the_maximum`, `a_plan_changed_while_blocks_play_cuts_the_next_ones`, `a_signal_changed_while_blocks_play_reaches_the_next_block`, `the_plan_keeps_the_latest_lengths_the_last_one_last`, `as_the_device_asks_cuts_at_a_maximum_past_the_part_size`, `awkward_blocks_stay_within_a_maximum_of_one_frame`
- test `crates/standalone/src/dev_host/message/tests.rs`: `audio_settings_a_signal_and_processing_are_read`, `one_audio_setting_is_read_alone_and_changes_only_itself`, `a_page_says_when_it_is_ready`
- test `crates/standalone/src/dev_host/activity/tests.rs`: `entries_are_stamped_from_the_start_and_numbered_in_order`, `the_log_keeps_the_latest_entries`
- test `crates/standalone/src/dev_host/saved/tests.rs`: `a_session_with_no_block_loads_nothing`, `a_block_of_the_plugin_s_own_version_loads_as_it_is`, `an_older_block_is_upgraded_and_says_from_which_version`, `a_refused_block_is_held_as_it_was`, `a_block_that_could_not_be_read_is_held`, `the_block_is_saved_at_most_once_a_keep_unless_asked_afresh`
- test `crates/standalone/src/dev_host/learned/tests.rs`: `each_mapping_reaches_the_parameter_its_key_names`, `a_block_with_no_mappings_learned_nothing`, `a_mapping_with_a_group_past_any_number_is_passed_over`
- test `crates/standalone/src/dev_host/format/tests.rs`: `an_edit_carries_its_parameter_and_its_value`, `a_dirty_call_says_whether_the_state_changed`, `a_restart_names_the_flags_it_knows_and_shows_the_rest_in_hex`
- test `crates/cli/src/dev/tests.rs`: `the_dev_host_is_the_same_binary_with_its_feature_and_flag`

### D112. The block's audio and the layout as a type

[Record section](decisions.md#d112-the-blocks-audio-and-the-layout-as-a-type)

- `crates/audio/src/audio.rs`: `Audio`, `Audio::new`, `Audio::frames_mut`, `Audio::channels`, `Audio::channels_mut`, `Audio::channel_mut`, `Audio::as_any_layout`, `Audio::peak`, `AnyFrames`, `BusFrames`, `bus_frames`
- `crates/audio/src/buf.rs`: `AudioBuf`
- `crates/audio/src/frame.rs`: `Frame`
- `crates/audio/src/layout.rs`: `Width`, `Layout`, `Bus`, `Mono`, `Stereo`, `StereoOut`, `MonoToStereo`, `NoAudio`, `AnyLayout`, `MAX_CHANNELS`, `buses`
- `crates/host/src/audio.rs`: `Block`, `ProcessSetup`
- `crates/host/src/engine/process.rs`: `pieces`
- `crates/host/src/info.rs`: `widths`, `offered`, `PluginInfo`
- `crates/host/src/plugin.rs`: `Processor`
- `crates/macros/src/manifest.rs`: `defaults`, `left_out`
- test `crates/audio/tests/audio.rs`: module, `stereo_frames_come_in_time_order_left_then_right`, `new_refuses_a_count_the_layout_does_not_fix`, `a_typed_layout_lends_its_audio_to_code_for_any_layout`, `peak_is_nan_when_a_sample_is`, `a_bus_hands_its_channels_out_by_place`, `a_bus_frame_holds_each_of_its_channels_in_order`, `the_widest_bus_s_frame_holds_all_sixteen_channels_in_order`, `a_bus_holds_the_larger_of_its_counts`
- test `crates/audio/tests/alloc_gate.rs`: `walking_audio_allocates_nothing`
- test `crates/audio/benches/iai.rs`: module, `gain_by_frame`, `gain_by_channel`, `gain_in_one_call`, `a_mono_source_into_every_channel`
- test `crates/macros/src/manifest.rs`: `fields_left_out_take_their_defaults`
- test `crates/host/src/info/manifest_refusals.rs`: `FieldInNeither`
- test `crates/host/src/info.rs`: `widths_listed_beside_a_typed_layout_are_refused`, `any_layout_with_no_width_listed_is_refused`, `a_width_of_more_channels_than_audio_holds_is_refused`
- test `crates/host/src/cabi/tests.rs`: `a_typed_bus_wider_out_than_in_plays_at_its_own_width`

### D113. The audio types' crate

[Record section](decisions.md#d113-the-audio-types-crate)

- `crates/audio/src/lib.rs`: module
- `crates/host/src/lib.rs`: module
- `scripts/check-core-deps.py`: `LAYERS`

### D114. MIDI 2.0 inside

[Record section](decisions.md#d114-midi-20-inside)

- `crates/ump/src/lib.rs`: module, `Origin`
- `crates/ump/src/voice.rs`: `ChannelVoice`, `ChannelMessage`
- `crates/ump/src/midi1.rs`: module, `Midi1Voice`, `Midi1Message`
- `crates/ump/src/upgrade.rs`: module, `Upgrade`, `Numbers::control`, `Channel::translate`, `Channel::control_change`, `Sender::refine`, `Entry::message`
- `crates/ump/src/downgrade.rs`: module, `Downgrade`, `Downgrade::translate`
- `crates/ump/src/upgrade.rs`: `Sender::control`
- `crates/host/src/engine/process.rs`: `MidiIn`, `fill`, `install`, `Active::into_parts`
- `crates/host/src/engine/mod.rs`: `Engine::activate`, `Engine::deactivate`
- `crates/host/src/plugin.rs`: `Plugin::activate`
- `crates/host/src/standalone.rs`: `StandaloneAudio::process`
- `crates/ump/src/scale.rs`: module
- `crates/ump/src/bytes.rs`: module, `ByteStream`, `Bytes`
- `crates/learn/src/parse.rs`: module, `parse`, `Value::nrpn`, `Value::normalized`
- `crates/learn/src/source.rs`: `Control::Cc`
- `crates/learn/src/audio.rs`: `LearnAudio::process`
- test `crates/ump/tests/translation.rs`: module, `midi_1_comes_back_from_midi_2_as_it_was_sent`, `a_high_byte_alone_goes_out_at_its_own_frame`, `a_high_byte_alone_goes_out_before_the_channel_s_later_messages`, `an_mpe_zone_s_configuration_goes_out_before_its_member_s_note`, `a_pair_a_block_cuts_goes_out_as_one_block_sends_it`, `a_low_byte_joins_its_high_byte_only_as_the_packet_just_sent`, `a_high_byte_sent_alone_is_marked_apart_from_a_low_byte_of_0`, `bank_select_passes_on_and_rides_the_next_program_change`, `a_program_change_from_midi_1_keeps_its_bank_when_its_controllers_are_dropped`, `a_bank_byte_sent_alone_selects_a_bank_with_its_partner_at_0`, `increment_and_decrement_are_controllers_of_their_own`, `what_midi_1_cannot_carry_is_dropped_and_counted`, `a_packet_midi_1_has_no_bytes_for_is_dropped_and_counted`, `a_controller_6_or_38_goes_out_after_the_null_number`
- test `crates/midi/tests/send.rs`: `a_parameter_number_goes_out_as_its_own_message_and_not_as_four_controllers`
- test `crates/ump/tests/streams.rs`: module, `what_the_downgrade_sends_upgrades_to_the_same_messages`, `a_receiver_of_the_downgrade_ends_each_block_where_the_sender_put_it`, `any_stream_cut_into_blocks_anywhere_upgrades_as_one_block_does`
- test `crates/ump/tests/bytes.rs`: module, `a_stream_reads_as_its_messages_however_it_is_cut`, `real_time_bytes_anywhere_leave_the_rest_alone`, `a_sysex_of_every_length_goes_out_six_bytes_at_a_time_and_writes_back`
- test `crates/learn/src/parse.rs`: `upgraded_midi_1_parses_as_a_model_of_midi_1_0_reads_it`
- test `crates/learn/tests/dispatch.rs`: `a_coarse_binding_reads_the_high_byte_of_every_data_entry_as_seven_bit`, `every_fourteen_bit_nrpn_value_reads_centre_anchored_fine_or_coarse`, `controllers_0_and_32_from_midi_1_drive_their_bindings`, `data_entry_with_no_number_selected_drives_its_binding`, `midi_1_handed_to_learn_unupgraded_is_a_contract_panic`
- test `crates/learn/tests/capture.rs`: `a_low_byte_of_0_a_block_after_its_high_byte_learns_14_bit`, `controllers_0_and_32_from_midi_1_learn`, `data_entry_with_no_number_selected_learns`
- test `crates/host/tests/cabi_midi.rs`: `what_the_host_s_midi_1_selected_outlives_an_activation`, `a_high_byte_at_a_block_s_end_is_refined_by_its_low_byte_in_the_next`

### D115. The computer's MIDI devices

[Record section](decisions.md#d115-the-computers-midi-devices)

- `crates/midi-devices/src/lib.rs`: module, `OnItsThread`, `OneThreadAtATime`
- `crates/midi-devices/src/id.rs`: `DeviceId`, `named`, `Device::pair_among`, `DeviceId::other_direction`, `numbered_counterpart`, `Entity`, `Device::with_entity`
- test `crates/midi-devices/src/id/tests.rs`: module, `an_input_pairs_with_its_own_port_first_then_a_name_then_winmms_numbers`, `only_winmms_pattern_of_a_number_and_a_name_counts_as_numbered`, `a_source_and_a_destination_named_by_direction_pair_by_their_entity`, `two_devices_of_one_name_pair_each_with_its_own_ports`, `an_entity_of_two_sources_and_two_destinations_pairs_them_by_index`, `an_uneven_entitys_extra_ports_pair_with_its_last_port_the_other_way`, `a_port_whose_entity_has_no_port_the_other_way_pairs_by_its_name`, `a_port_whose_partner_is_missing_below_the_others_pairs_with_no_other_device`, `a_port_whose_partner_is_missing_above_the_others_pairs_with_nothing`, `an_input_that_the_list_doesnt_hold_pairs_only_by_its_port_or_winmms_number`, `a_virtual_endpoint_keeps_the_rules_by_port_and_name`
- `crates/midi-devices/src/devices.rs`: `Devices`, `Devices::tick`, `Looks`
- `crates/midi-devices/src/inputs.rs`: `Inputs`, `Inputs::open`, `Inputs::slot`, `Inputs::device`, `InputsReader::read`, `InputsReader::read_with_slots`, `ran`, `ready`, `inside_sysex`, `frame`, `MAX_INPUTS`, `BURST`, `Lane::take`, `Lane::read`, `Lane::lose`
- `crates/midi-devices/src/held.rs`: module, `Held`, `Held::read`, `Held::read_refused`, `Held::release`, `Group`, `Group::pedals`, `Pedal`, `Pedal::of`, `Pedal::controller`, `Ending`, `Ending::midi1`, `Ending::midi2`, `Ended`
- test `crates/midi-devices/src/held.rs`: module
- `crates/midi-devices/src/ports.rs`: `Ports`, `Ports::index_of`, `Ports::device_at`, `InputSlot`, `OutputSlot`
- test `crates/midi-devices/src/ports.rs`: `each_device_is_found_in_the_slot_that_it_opened_in`
- test `crates/midi-devices/tests/losses.rs`: module
- `crates/ump/src/upgrade.rs`: `Upgrade::reset`
- `crates/midi-devices/src/ring.rs`: module, `Mark`, `Producer::push`, `Producer::close`, `Producer::renew`, `Consumer::peek_at`, `Consumer::take_loss_at_end`, `Consumer::has_loss_at_end`, `Consumer::reading`, `Reading`
- `crates/midi-devices/src/winmm/mod.rs`: module, `listed`, `placed`, `interface`, `index_of`, `retry`
- test `crates/midi-devices/src/winmm/tests.rs`: module, `a_port_keeps_its_id_while_its_device_turns_another_off_and_on`, `ports_of_one_name_are_told_apart_by_their_order`
- `crates/midi-devices/src/winmm/reads.rs`: module, `Reads`, `Reads::within`, `SLOW_READ`
- `crates/midi-devices/src/winmm/watch.rs`: `Watch`, `changed`
- `crates/midi-devices/src/winmm/input.rs`: module, `Shared::message`, `Shared::cut`, `Shared::into_producer`, `Shared::take_producer`, `Shared::has_left`, `Input::shut`, `ASK_EVERY`, `hand_back`, `callback`
- `crates/ump/src/bytes.rs`: `ByteStream::cut`
- test `crates/ump/tests/bytes.rs`: `a_cut_ends_a_sysex_that_began_and_drops_one_that_did_not`
- `crates/midi-devices/src/outputs.rs`: `Outputs`, `Outputs::open`, `Outputs::slot`, `Outputs::device`, `OutputsWriter`, `OutputsWriter::write`, `OutputsWriter::write_to`, `OutputsWriter::hand`, `OutputsWriter::untranslated`, `MAX_OUTPUTS`
- `crates/midi-devices/src/outputs/feed.rs`: module, `Takes`, `Sink`, `ByteSink`, `Next`, `STILL_ON`, `Feed`, `Feed::new`, `Feed::step`, `Feed::close`, `Feed::send`, `Feed::pass`, `Feed::release`, `takes_packet`
- `crates/midi-devices/src/outputs/sysex.rs`: `SYSEX_BYTES`, `OutgoingSysex`, `OutgoingSysex::join`, `OutgoingSysex::cut`
- test `crates/midi-devices/src/outputs/feed/tests.rs`: module
- test `crates/midi-devices/src/outputs/sysex.rs`: module
- `crates/midi-devices/src/winmm/output.rs`: module, `Sender::short`, `Sender::sysex`, `Sender::piece`, `pieces`, `again_if_busy`, `PIECE`, `Output::shut`, `send`, `RESET_WAIT`, `CLOSE_WAIT`
- `crates/midi-devices/src/thread.rs`: module, `Thread`, `Thread::join_within`, `Join`
- test `crates/midi-devices/src/thread.rs`: module
- `crates/midi-devices/build.rs`: module
- `crates/midi-devices/src/windows_backend/signal.rs`: module, `Signal`, `Timer::wait`, `raise_priority`
- `crates/standalone/src/midi.rs`: module, `ROOM`, `Midi::streams`, `Midi::stop`, `Midi::watch`, `Midi::tick`, `listed`, `follow`, `none_passes`, `say_none`, `drop_lines`, `look_at_drops`, `Said`, `Retry`, `LEFT_WAIT`, `RETRY`, `DROPS_LOOK`, `OUT_ROOM`
- test `crates/standalone/src/midi.rs`: `a_device_is_said_open_or_refused_once_until_it_changes`, `an_input_holds_whole_the_longest_sysex_that_a_plugin_reads`, `a_device_kept_out_after_it_left_is_neither_listed_nor_named`, `a_device_that_another_app_holds_is_tried_until_it_opens`, `a_direction_whose_filter_passes_no_device_says_so_and_names_them`, `a_refused_device_is_tried_a_second_later_until_every_one_opens`, `each_kind_of_drop_is_said_once_until_its_count_moves`, `the_drops_are_looked_at_once_a_second_at_most`
- `crates/standalone/src/app.rs`: `start_audio`, `App::silence`
- `crates/standalone/src/routing.rs`: `Filters`, `plan`
- `crates/standalone/src/lib.rs`: `App`
- test `crates/standalone/src/tests.rs`: `what_the_builder_says_reaches_the_apps_filters`
- `crates/standalone/src/block.rs`: `Render`, `Dropped`, `Player::new`, `Player::dropped`, `Player::with_midi`, `Player::with_midi_out`, `Player::block_start`, `Player::input_until`, `Player::play_at`
- test `crates/midi-devices/src/inputs/tests.rs`: module, `each_run_of_packets_names_the_slot_of_the_input_that_it_came_from`, `the_notes_that_a_close_ends_belong_to_the_closed_devices_slot`, `the_note_offs_that_a_full_block_owed_belong_to_their_inputs_slot`, `the_note_offs_of_a_loss_at_the_blocks_end_belong_to_their_inputs_slot`
- test `crates/midi-devices/src/winmm/input/tests.rs`: module
- test `crates/midi-devices/src/outputs/tests.rs`: module
- test `crates/midi-devices/src/winmm/output/tests.rs`: module
- test `crates/midi-devices/src/windows_backend/signal/tests.rs`: module
- test `crates/midi-devices/tests/by_hand.rs`: module, `is_synth`, `every_input_shows_the_output_that_pairs_with_it`, `a_packet_names_its_input_and_a_send_to_one_slot_reaches_that_output_alone`
- test `crates/midi-devices/src/backend_tests.rs`: `read_slots_until`
- test `crates/midi-devices/src/coremidi/tests.rs`: `each_packet_names_the_slot_of_the_source_that_it_came_from`, `a_send_to_one_slot_reaches_that_destination_alone`, `a_virtual_endpoint_is_listed_by_its_name_in_its_direction_and_in_no_entity`, `each_device_keeps_its_entity_and_a_source_pairs_with_its_entitys_destination`
- test `crates/midi-devices/src/alsa/tests.rs`: `each_packet_names_the_slot_of_the_device_that_it_came_from`, `a_send_to_one_slot_reaches_that_port_alone`
- test `crates/midi-devices/src/midi_services/tests.rs`: `each_packet_names_the_slot_of_the_input_that_it_came_from`, `a_send_to_one_slot_reaches_that_output_alone`
- `crates/host/src/standalone.rs`: `StandaloneAudio::process`
- test `crates/host/src/standalone/tests.rs`: `what_the_plugin_sends_comes_back_at_its_frames_of_the_block_once_it_has_played`
- test `crates/midi-devices/src/devices.rs`: `a_notice_brings_four_looks_each_wait_twice_the_last`, `with_no_notice_the_list_is_read_every_two_seconds`
- test `crates/midi-devices/src/ring.rs`: `loom_the_audio_thread_takes_what_the_device_pushed_in_order_and_whole`, `loom_a_clear_racing_a_push_leaves_whole_packets_in_order`, `loom_every_packet_the_length_counts_reads_whole_by_its_place`, `loom_a_packet_a_new_device_pushed_comes_with_its_generation`, `loom_a_mark_is_read_with_the_entry_it_belongs_to`
- test `crates/midi-devices/tests/alloc_gate.rs`: module, `reading_each_packets_slot_does_not_allocate`, `writing_blocks_to_one_output_does_not_allocate`
- test `crates/standalone/src/block/tests.rs`: `the_apps_midi_inputs_reach_the_plugin_in_its_blocks`, `each_blocks_midi_is_due_where_its_frames_fall_in_the_devices_buffer`, `each_block_of_a_buffer_reads_its_own_share_of_the_time_since_the_last`, `the_spacing_holds_across_a_buffers_parts_and_its_queue`, `the_player_counts_what_the_apps_midi_dropped_for_the_main_thread`
- test `crates/standalone/src/routing/tests.rs`: module

### D116. MIDI in musicians' terms

[Record section](decisions.md#d116-midi-in-musicians-terms)

- test `crates/midi/tests/block.rs`: `a_message_sent_reads_back_as_itself`, `a_sysex_split_across_two_blocks_comes_whole_in_the_second`, `a_new_sysex_on_its_group_cuts_the_one_under_way_short`
- `crates/midi/src/values.rs`: `NoteId::own`, `Key::new`, `Key::from_wire`
- test `crates/midi/src/values.rs`: `a_key_past_127_is_none_and_a_packet_s_key_is_masked`
- `crates/midi/src/message.rs`: `NoteOn::with_key`, `NoteOn::with_id`, `NoteOn::with_pitch`, `NoteOff::attribute`, `NoteKey::new`
- test `crates/midi/tests/decode.rs`: `a_note_off_keeps_its_attribute_in_and_out`
- `crates/midi/src/controller.rs`: `Controller::registered`
- `crates/midi/src/encode.rs`: `bend_range`, `registered`, `NO_VELOCITY`, `velocity`, `pitch_7_25`
- test `crates/midi/tests/send.rs`: module, `a_note_moved_to_another_key_moves_its_own_pitch_with_it`, `a_nan_pitch_is_the_key_s_own_and_a_nan_velocity_the_one_of_no_velocity`, `a_note_of_the_plugins_own_never_meets_a_hosts_or_a_made_up_one`, `a_bend_range_carries_its_cents_and_a_nan_is_none`, `a_registered_controller_that_holds_a_number_goes_out_with_it_in_its_top_7_bits`, `a_registered_controller_on_the_bend_range_is_refused`
- `crates/ump/src/lib.rs`: `Origin`
- test `crates/midi/tests/decode.rs`: `a_note_its_host_named_keeps_that_id_and_its_note_off_ends_it_alone`, `a_notes_own_message_its_host_named_finds_that_note_and_not_the_newest`, `a_stale_note_off_under_the_pedal_ends_the_note_that_sounds_on_its_key`, `a_notes_own_message_its_host_named_names_it_after_the_table_gave_its_place_up`
- test `crates/host/src/vst3/tests/midi.rs`: `a_stale_note_off_under_the_pedal_ends_the_note_sounding_on_its_key`, `a_note_s_expressions_after_its_note_off_reach_the_plugin_under_its_id`
- `crates/midi/src/lib.rs`: module
- `crates/midi/src/values.rs`: `Key`, `Group`, `Channel`, `Program`, `Centred`, `Pedal`, `Pitch`, `NoteId`
- `crates/midi/src/message.rs`: `Message`, `NoteOn`, `NoteOff`, `NoteKey`
- `crates/midi/src/decoder.rs`: `Decoder`, `Decoder::decode`, `Messages`, `Decoder::note_on`, `Decoder::note_off`, `Decoder::forget`
- `crates/midi/src/controller.rs`: module, `Controller`, `Address`, `ControllerValue`, `Controller::read`, `Controller::read_note`, `Controller::message`, `sent`, `number`, `name`
- test `crates/midi/tests/controller.rs`: module
- `crates/midi/src/midi.rs`: module, `MidiList`, `Midi`, `MidiOut`, `Dropped`, `Midi::dropped`
- test `crates/midi/tests/block.rs`: `a_blocks_losses_are_counted_apart_by_what_they_can_leave_sounding`, `a_sysex_past_the_decoded_message_room_counts_as_a_sysex`
- `crates/midi/src/encode.rs`: module, `encode`
- test `crates/midi/tests/decode.rs`: module, `each_mode_message_and_all_sound_off_end_their_channel_s_notes_in_its_group`, `a_note_s_reset_alone_is_for_its_key`, `a_value_between_the_ends_and_the_centre_reads_as_its_share`, `a_note_off_ends_the_notes_its_key_has`, `a_notes_own_message_that_no_host_named_is_for_its_key_and_names_no_note`, `a_cymbal_choked_after_its_note_off_takes_its_keys_pressure`, `a_sysex_too_long_cut_short_or_begun_elsewhere_is_dropped_and_counted`, `each_message_is_one_line_in_musicians_numbers`, `a_note_past_a_full_table_takes_the_oldest_notes_place`, `all_notes_off_ends_its_channels_notes_in_the_table_and_no_others`
- test `crates/midi/tests/alloc_gate.rs`: module

### D117. An instrument's voices

[Record section](decisions.md#d117-an-instruments-voices)

- `crates/midi/src/voices/mod.rs`: module, `Voice`, `Voice::start`
- `crates/midi/src/voices/poly.rs`: module, `Poly`, `Poly::play`, `Poly::handle`, `Poly::render`
- `crates/midi/src/voices/tracker.rs`: `NoteTracker::start`, `NoteTracker::strike_again`, `NoteTracker::each_note`, `NoteTracker::each_note_and_key`, `NoteTracker::detach`, `NoteTracker::reset_key`
- `crates/midi/src/voices/tracker/note.rs`: module, `Hold`, `Hold::Struck`, `Sounding::rank`, `Sounding::takes`
- `crates/midi/src/voices/state.rs`: module, `ChannelState`, `NoteControls`, `Keys`, `NOTE_CONTROLS`
- `crates/midi/src/voices/expression.rs`: module, `Expression`, `Expression::get`
- `crates/midi/src/voices/audio.rs`: module, `VoiceAudio`, `VoiceFrame`
- `crates/midi/src/voices/tuning.rs`: module, `Tuning`
- `crates/midi/src/voices/mpe.rs`: module, `Zones`, `Zones::configure`, `Zones::members`, `Zones::changes`, `master_of`
- `crates/midi/src/voices/poly.rs`: `Poly::with_mpe`
- `crates/midi/src/voices/tracker.rs`: `NoteTracker::with_mpe`
- `crates/midi/src/voices/tracker/note.rs`: `Shared::reaches`, `Shared::sustain`, `Sounding::key_up`
- `crates/midi/src/voices/tracker/channel.rs`: module, `NoteTracker::bend_range`, `NoteTracker::end_changed_zone`
- `crates/midi/src/voices/state.rs`: `Kept`
- `crates/midi/src/voices/poly.rs`: `Poly::reset`
- `crates/midi/src/voices/tracker.rs`: `NoteTracker::reset`
- `crates/midi/src/voices/state.rs`: `ChannelState::rest`, `Keys::centre_bends`
- `examples/synth/src/lib.rs`: `SynthProcessor`
- `examples/midi-probe/src/lib.rs`: `Probe`
- `crates/cli/template/instrument/src/lib.rs.tmpl`: `self.voices.reset()`
- `crates/cli/template/instrument/src/lib.rs.tmpl`: `bypass`, `block.audio.clear()`
- test `crates/cli/template/instrument/tests/plugin.rs.tmpl`: `a_note_let_go_while_bypassed_is_silent_once_the_bypass_ends`
- test `crates/midi/src/voices/tests.rs`: `a_reset_ends_every_note_and_keeps_what_a_sender_sets_once`
- test `crates/midi/src/voices/tests.rs`: `a_key_the_sostenuto_holds_rings_on_when_struck_again`, `a_note_whose_key_is_struck_again_is_damped_whatever_its_pedals_do`, `repeats_with_the_pedal_changed_between_them_leave_one_voice_ringing`
- test `crates/midi/tests/tracker.rs`: `a_message_reaches_only_the_notes_of_its_own_group_and_channel`, `the_sostenuto_pedal_holds_only_the_keys_that_are_down_as_it_goes_down`, `a_key_struck_again_keeps_the_sostenuto_pedal_s_hold_from_any_of_its_notes`, `a_note_off_releases_both_of_a_key_s_notes_with_its_id`, `a_note_that_its_host_names_starts_from_none_of_its_key_s_controllers`, `a_master_s_pedals_and_all_notes_off_reach_its_members_notes`, `a_member_s_note_is_held_until_its_own_pedal_and_its_master_s_are_up`
- `crates/midi/src/voices/tracker.rs`: `notes_for`
- test `crates/midi/src/voices/tests.rs`: `a_host_s_id_used_again_names_its_newest_note`, `a_note_off_ends_the_note_its_id_names_on_its_key`
- test `crates/midi/tests/alloc_gate.rs`: `playing_voices_does_not_allocate`
- test `examples/synth/tests/host.rs`: module, `a_note_held_as_the_host_stops_is_silent_when_it_starts_again`, `a_pedal_down_as_the_host_stops_is_up_when_it_starts_again`
- `crates/midi/src/voices/expression.rs`: `Sources`
- test `crates/midi/src/voices/tests.rs`: `mpe_is_off_until_the_plugin_turns_it_on`, `a_configuration_message_moves_the_zones_and_resets_their_bend_ranges`, `a_channel_that_leaves_a_zone_returns_to_rest_with_a_range_of_2`, `mpe_turned_off_returns_each_member_channel_to_rest_with_a_range_of_2`
- test `crates/midi/src/voices/tests.rs`: `an_mpe_note_keeps_its_channel_s_expression_from_its_note_off`, `a_zone_change_ends_the_notes_that_a_master_s_pedal_holds`, `a_zone_change_ends_the_notes_that_a_master_s_sostenuto_holds`, `a_zone_change_ends_the_notes_on_the_zone_it_changes`, `a_bend_range_on_one_member_channel_sets_its_whole_zone`, `a_note_that_a_zone_change_ends_keeps_its_channel_s_expression`, `a_kept_bend_stays_where_it_was_when_the_zone_s_range_changes`
- test `crates/midi/src/voices/mpe.rs`: `a_change_touches_the_channels_of_the_zone_it_changes_before_and_after`
- test `crates/host/tests/mpe.rs`: module, `each_note_follows_the_member_channel_it_was_played_on`
- test `crates/midi/src/voices/tests.rs`: `a_per_note_message_that_names_no_note_reaches_every_note_on_its_key`, `a_detached_note_keeps_its_values_when_its_key_s_change`, `a_reset_that_names_no_note_resets_the_notes_on_its_key`
- test `crates/midi/src/voices/tests.rs`: `a_key_s_per_note_controllers_carry_to_its_next_note_until_it_is_reset`, `a_key_s_next_note_starts_unpressed`, `a_note_on_s_own_pitch_beats_the_one_its_key_was_left_at`
- test `examples/synth/tests/synth.rs`: `a_key_s_next_note_starts_unpressed`
- test `examples/midi-probe/tests/probe.rs`: `a_keys_pressure_that_no_host_named_reaches_the_note_on_it`
- `crates/audio/src/frame.rs`: `AddSample`
- `crates/audio/src/audio.rs`: `Audio::reborrow`
- `crates/host/src/spans.rs`: module
- `crates/host/src/play.rs`: module, `Play`, `Sound`, `HostNote`, `Play::with_plugin`, `Play::tick_until`, `Play::with_patience`, `Play::render_through`, `Sound::rms`, `Play::message`
- `crates/host/src/engine/mod.rs`: `Engine::with_plugin`
- test `crates/host/tests/play.rs`: module
- test `examples/gain/tests/gain.rs`: `the_gain_applies_to_audio_played_through_it`
- test `examples/synth/tests/synth.rs`: `the_sound_is_the_same_whatever_the_block_size`, `a_phrase_sounds_the_same_however_the_host_sends_it`
- test `examples/synth/tests/host.rs`: `a_named_phrase_sounds_the_same_through_vst3_and_through_play`
- test `examples/synth/tests/alloc_gate.rs`: module
- test `crates/midi/src/voices/tests.rs`: module
- test `crates/midi/src/voices/audio.rs`: `a_note_has_the_same_power_wherever_it_is_panned`, `the_gains_are_the_cosine_and_the_sine_of_the_note_s_place`

### D118. The computer's MIDI devices on Linux

[Record section](decisions.md#d118-the-computers-midi-devices-on-linux)

- `crates/midi-devices/src/lib.rs`: module
- `crates/midi-devices/src/id.rs`: `Places`
- `crates/midi-devices/src/alsa/mod.rs`: module, `list`, `find`, `is_at`, `listed`, `is_listed`, `name`, `key`, `without_process`, `card_key`, `without_bus`, `usb_key`
- `crates/midi-devices/src/alsa/seq/mod.rs`: module, `Client`, `Client::open`, `Client::with_input_room`, `Client::for_device`, `Client::is_connected`, `Caps`, `ROOM`
- `crates/midi-devices/src/alsa/seq/event.rs`: `Client::read`, `Client::send_sysex`, `SendError`, `Parser`, `classify`, `OVERRUN`
- `crates/midi-devices/src/alsa/seq/list.rs`: `Client::ports`
- `crates/midi-devices/src/alsa/seq/ump.rs`: module, `Ump`, `ump`
- `crates/midi-devices/src/alsa/input.rs`: module, `Input`, `open_client`, `read`, `Reading`, `Reading::lose`, `Reading::into_producer`
- `crates/midi-devices/src/alsa/output.rs`: module, `Output`, `Output::close`, `Sender`, `Sender::sysex`, `Sender::send`, `Line::wait_for`, `Line::send`, `Room`, `Pace`, `send`, `CLOSE_WAIT`
- `crates/midi-devices/src/alsa/backlog.rs`: module, `Backlog`
- `crates/midi-devices/src/alsa/watch.rs`: `Watch`, `watch`
- `crates/midi-devices/src/alsa/worker.rs`: `Waiter`, `Waiter::wait`, `spawn`
- `crates/midi-devices/src/worker.rs`: module, `Worker`, `Stop`
- `crates/midi-devices/src/alsa/signal.rs`: `Signal`
- test `crates/midi-devices/src/alsa/tests.rs`: module
- test `crates/midi-devices/src/alsa/input.rs`: `a_loss_ends_nothing_itself_and_forgets_a_midi_1_sysex_under_way`, `a_close_leaves_a_sysex_under_way_with_no_end`
- test `crates/midi-devices/src/backend_tests.rs`: module
- test `crates/midi-devices/src/alsa/output.rs`: `a_card_is_kept_half_a_page_ahead_of_a_cable`, `a_virtual_card_takes_a_dense_stream_on_time_and_keeps_room_free`, `only_a_virtual_card_gets_a_virtual_cards_room`, `an_app_is_kept_100_events_ahead`, `the_longest_piece_fits_what_the_kernel_holds`, `a_device_that_says_it_is_full_is_given_time_to_drain`

### D119. The app, the dev host and the VST3 editor on Linux

[Record section](decisions.md#d119-the-app-the-dev-host-and-the-vst3-editor-on-linux)

- `crates/standalone/src/device.rs`: `Backend`, `Backend::has_output`, `BackendOutput`, `Play`, `Client`, `PIPEWIRE`, `CLIENTS`, `AudioSystem`, `AudioSystem::new`, `AudioSystem::default_output_id`, `AudioSystem::open_default_output`, `names`, `OutputId`, `Output`, `Heard::report`, `Reader`, `Reader::newest`
- `crates/standalone/src/device/cpal.rs`: module, `host_named`, `names`, `System`, `System::new`, `System::open_default_output`, `default_device_id`, `Device`, `Device::rates`, `Device::start`
- `crates/standalone/src/device/pipewire.rs`: module, `POSITIONS`, `TIMEOUT`, `OLDEST`, `connect`, `check_version`, `Plugin`, `System`, `System::has_output`, `System::default_output_id`, `System::open_default_output`, `Node`, `Node::start`, `Stream`, `is_running`, `sockets`, `connection`, `run`, `properties`, `on_state`, `process`, `frame_limit`, `fill`, `audio_format`, `Graph`, `Rates`, `Rates::with`, `Rates::graph_rate`, `is_audio_output`, `is_settings`, `read_graph`, `listen_to_settings`, `roundtrip`
- `crates/standalone/src/device/no_pipewire.rs`: module, `connect`
- test `crates/standalone/src/device/tests.rs`: `a_host_is_named_in_any_case`, `an_unknown_audio_system_lists_the_available_ones`, `a_build_without_pipewire_says_what_pipewire_needs`, `a_reported_error_is_read_once_and_only_the_newest_is_read`
- test `crates/standalone/src/device/pipewire/tests.rs`: `the_socket_is_looked_for_in_the_runtime_folder_and_then_in_the_system_s`, `an_absolute_remote_is_the_socket_and_an_empty_variable_is_unset`, `a_forced_rate_comes_before_the_graph_s_own_and_the_default_comes_last`, `a_value_that_isn_t_a_rate_clears_it_and_other_keys_are_ignored`, `only_the_frames_that_pipewire_requests_are_played`, `a_buffer_that_isn_t_aligned_for_floats_gets_nothing`, `the_node_starts_once_it_is_paused_or_streaming_or_fails_to`, `after_the_start_an_error_plays_on_and_a_disconnect_reopens`, `the_app_s_node_plays_and_stops_again_and_again`
- `crates/cli/src/dev.rs`: `Line`, `App::of`, `FEATURED_AUDIO`
- test `crates/cli/src/dev/tests.rs`: `the_app_that_plays_through_pipewire_is_built_with_its_feature`, `the_names_that_this_command_copies_are_the_ones_the_app_s_crates_hold`
- `.github/actions/linux-lane/action.yml`: `hapto-standalone/pipewire`
- `crates/host/src/data_folder.rs`: `user_data`
- `crates/webview/Cargo.toml`: `helper`, `hapto-webview-helper`
- `crates/webview/src/bin/hapto-webview-helper.rs`: module, `main`
- `crates/webview/src/lib.rs`: `Page::with_hardware_acceleration`
- `crates/webview/src/platform/linux.rs`: module, `WebKitGtk`, `WebKitGtk::drop`, `Helper`, `Helper::start`, `Helper::open_page`, `Helper::drop`, `HELPERS`, `HOST_ONLY`, `command`, `exits_within`, `x11_window`, `Answer`, `Connection`, `Connection::new`, `Connection::send`, `Connection::answer`, `Connection::route`, `Connection::close_page`, `Connection::stopped`, `Connection::end`, `Connection::drop`, `set_helper`, `program`, `module`, `TIMEOUT`, `CLOSE_TIMEOUT`
- `crates/webview/src/helper.rs`: module, `run`, `serve`, `connect`, `read_setup`, `start_gtk`, `Pages`, `Pages::run`, `Pages::poll`, `OpenPage`, `OpenPage::place`, `OpenPage::close`, `sync`, `plug_in`, `show`, `is_on_server`, `asset`, `DataFolder`, `lock`, `UNSCALED_DPI`
- `crates/standalone/build.rs`: `SYSTEMS`
- `crates/standalone/Cargo.toml`: `xkbcommon-dl`, `dev-host`, `pipewire`
- `crates/standalone/src/lib.rs`: `run`, `App::with_audio`
- `crates/standalone/src/app.rs`: `check_xkbcommon_x11`
- test `crates/standalone/tests/app.rs`: `plays_and_keeps_its_block_once_stdin_closes`, `Run`
- `crates/host/src/vst3/test_host.rs`: `TestHost::fire_run_loop_timers`
- test `crates/host/src/vst3/tests.rs`: `firing_the_host_s_run_loop_ticks_the_plugin_only_on_linux`
- `crates/standalone/src/dev_host/hosted.rs`: `Vst3::tick`
- `.github/actions/linux-lane/action.yml`: `hapto-example-gain/standalone`
- `crates/webview/src/wire.rs`: module, `HELPER`, `PROTOCOL`, `Frame`, `Frame::decode`, `Setup`, `Start`, `PageId`, `Request`, `Request::page`, `Open`, `Place`, `FromHelper`, `read_on_a_thread`, `write_frame`, `read_frame`
- `crates/webview/src/platform.rs`: `WebEngine::poll`, `Load`, `Load::new`
- `crates/webview/src/editor.rs`: `PageEditor::load`
- `.github/actions/linux-lane/action.yml`: `hapto-webview/helper`
- test `crates/webview/tests/hidden_window/page.rs`: `exporter`, `a_page_in_a_mapped_window_draws_its_pixels`
- test `crates/webview/src/platform/linux.rs`: `this_code_s_module_is_the_running_test`, `a_frame_to_a_helper_that_has_gone_is_an_error_and_ends_the_connection`
- test `crates/webview/src/wire.rs`: `every_frame_reads_back_as_it_was_written`, `the_reader_passes_on_each_frame_wakes_after_each_and_then_disconnects`, `a_frame_cut_short_out_of_turn_or_of_another_version_is_an_error`, `a_length_longer_than_what_arrives_is_an_error`, `a_signal_while_a_frame_is_awaited_does_not_end_the_read`
- test `crates/webview/src/platform/linux.rs`: `a_close_waits_for_its_own_answer_and_routes_the_rest_to_their_pages`, `the_helper_starts_without_the_host_s_library_paths_and_draws_in_software_by_default`
- test `crates/webview/tests/hidden_window/page.rs`: `the_helper_is_built_under_the_name_that_the_editor_looks_for`
- test `crates/webview/tests/hidden_window/page.rs`: `a_page_smaller_than_gtk_s_default_keeps_its_size`

### D120. The app, the dev host and the VST3 editor on macOS

[Record section](decisions.md#d120-the-app-the-dev-host-and-the-vst3-editor-on-macos)

- `crates/webview/build.rs`: `SYSTEMS`
- `crates/webview/src/platform/macos.rs`: module, `WkWebView`, `WkWebView::open`, `WkWebView::place`, `WkWebView::poll`, `check_parent`, `bounds`, `store_id`
- test `crates/webview/src/platform/macos.rs`: `a_folder_names_its_store_by_a_version_8_uuid_of_its_path`
- `crates/host/src/vst3/view/appkit.rs`: module, `PLATFORM_TYPE`, `TAKES_SCALE`, `parent_window`
- `crates/host/src/vst3/view.rs`: `View::setContentScaleFactor`
- `crates/host/src/boundary/window.rs`: `ParentWindow::new`, `ParentWindow::drop`
- test `crates/host/src/vst3/view/tests.rs`: `a_mac_host_s_scale_is_refused_and_the_editor_keeps_its_points`
- test `crates/webview/tests/hidden_window/page.rs`: `a_page_opens_only_in_a_view_in_a_window`, `the_hand_back_makes_the_host_s_view_the_first_responder`, `keyboard`
- `crates/host/src/vst3/test_host/window/appkit.rs`: module, `Window`, `Window::hidden`, `Window::child`, `Window::place`
- test `crates/webview/tests/hidden_window/main.rs`: `main`
- `.github/workflows/ci.yml`: `The page in a real web engine`
- `crates/cli/src/dev.rs`: `APP_SYSTEMS`, `check_system`
- `crates/host/src/vst3/test_host/window.rs`: `ChildWindow::units_per_logical_pixel`
- `crates/host/src/vst3/test_host/window/appkit.rs`: `IN_PIXELS`
- `crates/standalone/src/dev_host/layout.rs`: `Rect::scaled`, `unscaled`
- test `crates/standalone/src/dev_host/layout/tests.rs`: `a_rectangle_in_a_child_window_s_units_scales_each_side`, `a_length_scaled_into_a_child_window_s_units_comes_back_unchanged`
- `crates/standalone/src/dev_host/mod.rs`: `DevHost::exiting`
- test `crates/cli/src/dev/tests.rs`: `dev_refuses_a_system_that_the_app_does_not_run_on_before_it_starts_anything`
- `crates/standalone/src/app.rs`: `App::exiting`
- test `crates/standalone/tests/app.rs`: `on_macos`, `plays_and_keeps_its_block`, `Quit`, `send_quit_event`, `runs`, `Home`, `command`, `close_stdin`, `watch`, `Seen::check`
- `crates/standalone/Cargo.toml`: `[target.'cfg(target_os = "macos")'.dev-dependencies]`
- `.github/workflows/ci.yml`: `An audio output for the app's test`, `template:`, `The app's crate where the app doesn't run`
- `.github/actions/macos-audio-output/action.yml`: module
- `THIRD-PARTY-NOTICES`: `A standalone app on macOS`
- `crates/cli/src/bundle/mach_o.rs`: module, `Universal`, `Universal::build`, `Universal::write_info_and_sign`
- test `crates/cli/src/workspace/tests.rs`: `the_plugin_s_id_and_version_are_read_from_the_metadata`
- `crates/cli/src/bundle/layout.rs`: `MACH_O`
- `.github/workflows/ci.yml`: `The targets of a universal module`, `validators:`

### D121. The computer's MIDI devices on macOS

[Record section](decisions.md#d121-the-computers-midi-devices-on-macos)

- `crates/midi-devices/build.rs`: module
- `crates/midi-devices/src/lib.rs`: module
- `crates/midi-devices/src/coremidi/mod.rs`: module, `list`, `find`, `devices_of`
- `crates/midi-devices/src/coremidi/client.rs`: module, `Client`, `get`, `ask`, `create`, `check`, `check_with`, `InputPort::connect`, `OutputPort`
- `crates/midi-devices/src/coremidi/watch.rs`: module, `looked`, `notified`, `changes_list`, `Watch`
- `crates/midi-devices/src/coremidi/endpoint.rs`: `Endpoint::listed`, `Shown`, `Endpoint::shown_id`, `Endpoint::is_listed`, `Endpoint::is_in_another`, `is_one_group`, `Endpoint::all`, `Endpoint::read`, `READS`, `Endpoint::key`, `Endpoint::entity`, `in_entity`, `count_in_entity`, `Endpoint::protocol`, `Presence::find`, `Presence::has_left`
- test `crates/midi-devices/src/coremidi/endpoint.rs`: `only_an_endpoint_for_one_group_may_be_left_out`
- `crates/midi-devices/src/coremidi/events.rs`: module, `for_each_packet`, `Outgoing`, `LIST_WORDS`
- `crates/midi-devices/src/group.rs`: `on_group_1`
- `crates/midi-devices/src/coremidi/input.rs`: module, `Input`, `Reading::read`, `Reading::into_producer`
- `crates/midi-devices/src/coremidi/output.rs`: module, `Output`, `run`, `Sender`, `Sender::send`, `Line::add`, `Line::flush`
- `crates/midi-devices/src/coremidi/signal.rs`: `Signal`, `Signal::wait`
- `crates/midi-devices/src/coremidi/time.rs`: module, `instant`
- `crates/midi-devices/src/worker.rs`: module, `Worker`, `Stop`
- test `crates/midi-devices/src/coremidi/tests.rs`: module, `a_list_read_while_endpoints_come_and_go_lists_none_that_has_gone`, `reads_while_earlier_endpoints_go`, `a_list_read_while_earlier_endpoints_go_holds_every_endpoint_that_stays`, `each_read_of_coremidis_list_holds_every_endpoint_that_stays_while_earlier_ones_go`, `a_live_endpoint_whose_name_is_gone_is_listed_with_an_empty_name`, `a_client_or_a_port_that_coremidi_does_not_know_left_and_a_new_client_is_made`
- test `crates/midi-devices/src/backend_tests.rs`: module
- test `crates/midi-devices/src/coremidi/events.rs`: `messages_at_one_stamp_share_a_packet_and_a_later_stamp_starts_one`, `a_packet_holds_at_most_64_words_and_a_list_at_most_64_kib`
- test `crates/midi-devices/src/group.rs`: `a_message_of_a_type_with_a_group_moves_to_group_1`
- test `crates/midi-devices/src/coremidi/time.rs`: `ticks_and_nanoseconds_convert_at_the_hosts_rate`, `a_packet_with_no_stamp_came_now_and_a_later_one_keeps_its_time`

### D122. The Audio Units exporter

[Record section](decisions.md#d122-the-audio-units-exporter)

- `crates/host/Cargo.toml`: `au`
- `crates/host/build.rs`: module
- `crates/host/src/au_export.rs`: module, `export_au`
- `crates/host/src/au/mod.rs`: module, `type_code`, `takes_midi`, `check`
- `crates/host/src/main_thread.rs`: module, `run`, `PATIENCE`
- `crates/host/src/au/instance.rs`: module, `Instance`, `Instance::call`, `Instance::call_main`, `Instance::enter`, `Instance::set_bypass`, `factory`, `open`, `close`
- `crates/host/src/au/selectors.rs`: module, `lookup`, `initialize`, `uninitialize`, `schedule_parameters`, `ParameterEvent`
- `crates/host/src/au/midi.rs`: module, `midi_event`, `sysex`, `midi_event_list`, `read_event_list`
- `crates/host/src/boundary/queue.rs`: module, `Queue`
- `crates/host/src/au/swap.rs`: module, `Swap`
- `crates/host/src/au/listeners.rs`: module, `Listeners`, `Listeners::notify`
- `crates/host/src/au/buses.rs`: module, `Format`, `default_width`, `channel_infos`, `set_format`, `Instance::connect`
- `crates/host/src/au/render.rs`: module, `render`, `Buffers`, `this_thread`, `play`, `Rendering`
- `crates/host/src/au/protocol.rs`: module, `MidiProtocol`, `MidiProtocol::for_host`, `MidiProtocol::offered_to`, `ProtocolSet`, `Instance::midi_protocol`, `Instance::latched_protocol`, `Instance::set_host_protocol`, `Instance::mark_initialized`, `Instance::mark_uninitialized`, `Instance::changes_protocol`
- `crates/host/src/au/midi_out.rs`: module, `sends_midi`, `PacketCallback`, `EventListFn`, `Callbacks`, `Instance::set_event_list_callback`, `Instance::set_packet_callback`, `Instance::wait_for_render`, `write_outputs`, `buffer_size_hint`, `in_either_protocol`, `Lists`, `Lists::send`, `Lists::sort`, `Lists::send_midi_1`, `Lists::send_midi_2`, `Lists::send_packets`, `Lists::reset`
- `crates/host/src/au/midi_out/lists.rs`: module, `EventList`, `PacketList`, `ALIGNED`, `LIST_BYTES`
- `crates/host/src/au/properties/place.rs`: module, `Scope`, `Place`, `Access`, `Shape`, `check_place`
- `crates/host/src/au/data.rs`: module, `AnyBitPattern`, `InData`, `OutData`
- `crates/host/src/au/properties.rs`: module, `Property`
- `crates/host/src/au/params.rs`: module, `info`, `display`, `string_from_value`, `value_from_string`
- `crates/host/src/au/host.rs`: module, `Host`, `Gestures`, `Host::MIDI_CI_REPLY_BUDGET`
- `crates/host/src/au/state.rs`: module, `save`, `restore`
- `crates/host/src/au/view.rs`: module, `OWNER`, `token`, `cocoa_view_info`, `instance_of`, `description`, `open_in`, `page_parent`, `new_view`, `did_move_to_window`
- `crates/host/src/au/test_host.rs`: module, `TestHost`, `Handle`, `Output`, `Told`, `Refused`, `TestHost::told`, `TestHost::view`, `HiddenWindow`, `HiddenWindow::new`, `class_in`
- `crates/host/src/au/test_host/midi.rs`: module, `MidiOut`, `MidiOutCallback`, `Recorder`, `TestHost::set_host_protocol`, `TestHost::midi_protocol`, `TestHost::midi_list`, `TestHost::record_midi_out`, `TestHost::set_midi_out_in_component`, `TestHost::midi_out`
- `crates/host/src/engine/mod.rs`: `Engine::release`, `Engine::close_editors`, `Engine::open_editor`, `Engine::keep_editor`
- `crates/host/src/engine/editor.rs`: `EditorSlot::release`, `EditorSlot::is_released`, `EditorSlot::place_again`
- `crates/host/src/engine/mod.rs`: `Engine::opened_editor`, `Engine::is_released`
- test `crates/host/src/engine/editor/tests.rs`: `release_marks_the_slot_as_released`, `placing_again_tells_an_open_editor_the_size_that_it_was_told_already`
- `crates/host/src/engine/process.rs`: `MidiIn::add_dropped_sysex`, `sysex_data`
- `crates/host/src/boundary/window.rs`: `ParentWindow::app_kit`
- `.github/workflows/ci.yml`: `Clippy (the Audio Units exporter alone)`
- test `crates/host/src/au/tests.rs`: `the_effect_plays_its_input_through_the_processor`, `each_kind_of_plugin_is_a_component_of_its_own_type`, `a_render_needs_an_initialized_instance_and_no_more_frames_than_the_maximum_per_slice`, `the_most_frames_per_slice_a_host_may_set_is_hapto_s_limit`, `a_format_changes_only_while_uninitialized`, `properties_check_their_scope_and_element`, `midi_reaches_the_processor_as_midi_2_at_its_frame`, `a_sysex_from_audiotoolbox_past_the_limit_is_dropped_whole_and_counted`, `the_sysex_selector_refuses_a_sysex_before_initialize_and_drops_and_counts_one_past_the_limit`, `the_midi_event_selector_queues_a_message_at_its_frame_and_refuses_a_byte_that_starts_none`, `an_instance_initialized_again_renders_and_hears_no_midi_from_before`, `an_event_list_is_read_by_its_counts_and_a_message_its_packet_cuts_short_is_dropped`, `an_effect_offers_no_midi_selectors`, `a_main_thread_selector_on_another_thread_is_refused_and_counted_as_a_fault`, `the_instance_s_timer_ticks_the_plugin_on_the_run_loop_of_the_thread_that_opened_it`, `a_bypass_with_no_parameter_passes_the_input_through_drops_midi_and_ends_with_a_reset`, `a_bypass_parameter_and_the_bypass_property_follow_each_other`, `scheduled_parameter_events_land_at_once_and_a_ramp_at_its_end`, `a_unit_takes_its_input_from_another_unit_s_output_but_not_from_its_own`, `a_render_into_buffers_with_no_data_fills_the_component_s_own`, `the_first_render_error_waits_until_the_host_reads_it`, `an_instrument_with_an_input_bus_renders_silent_input_while_nothing_feeds_it`
- test `crates/host/src/au/tests/listeners.rs`: `listeners_hear_a_set_property_and_notifications_surround_a_render`, `a_property_listener_hears_a_set_only_when_the_value_changed`, `a_listener_that_an_earlier_listener_removed_during_the_notification_is_not_called`, `a_listener_is_removed_with_its_data_or_with_any_data_it_was_added_with`, `a_render_notification_is_added_once_for_its_data_and_removed_with_it`
- test `crates/host/src/au/tests/params.rs`: `parameters_are_listed_in_declaration_order_with_their_ranges_and_units`, `a_parameter_s_text_shows_a_given_value_or_the_current_one_and_text_reads_back_as_a_value`, `a_host_reads_and_writes_parameters_in_the_global_scope_and_writes_only_finite_values`, `a_skewed_range_shows_on_the_display_curve_whose_middle_lies_nearest_its_own`, `a_unit_that_audio_units_has_no_code_for_is_a_custom_unit_with_its_name`, `the_c_name_holds_as_much_of_the_name_as_fits_before_its_nul`
- test `crates/host/src/au/tests/properties.rs`: `the_export_check_refuses_an_effect_with_no_layout_that_has_inputs`, `the_export_check_passes_an_instrument_with_no_inputs_and_an_effect_with_some`, `the_supported_channel_counts_leave_out_the_layouts_with_no_inputs_where_there_is_an_input_bus`, `an_effect_whose_first_layout_has_no_inputs_starts_its_input_bus_at_the_first_that_has`, `a_bus_s_sample_rate_is_its_format_s_and_changes_only_while_uninitialized`, `a_format_the_component_does_not_take_is_refused_and_a_layout_the_plugin_lacks_fails_initialize`, `while_a_connection_feeds_the_input_the_input_s_format_and_rate_are_the_source_s`, `a_connection_that_changes_the_input_s_format_notifies_its_listeners_before_the_connection_s`, `the_host_s_callbacks_read_back_as_set_with_zeros_past_what_an_older_host_passed`, `offline_rendering_is_a_setting_whose_listeners_hear_each_change`, `whether_the_component_keeps_buffers_of_its_own_is_set_for_each_bus_while_uninitialized`, `a_component_that_takes_midi_offers_midi_2_and_only_an_instrument_counts_its_instruments`, `the_latency_and_the_tail_are_in_seconds_at_the_output_s_rate_and_an_endless_tail_is_infinity`, `a_property_read_with_no_buffer_returns_its_size_and_one_into_a_short_buffer_its_first_bytes`, `a_property_set_needs_data_exactly_when_it_has_a_size_and_enough_of_it`
- test `crates/host/src/au/tests/render.rs`: `a_render_takes_no_more_frames_than_the_buffers_that_initialize_built`, `a_render_whose_input_pull_fails_still_plays_the_block_on_silent_input`, `an_effect_that_nothing_feeds_plays_silent_input_and_returns_no_connection`, `a_render_of_another_bus_or_with_no_time_or_buffers_is_refused`, `a_block_that_did_not_play_is_marked_as_silence_and_one_that_played_is_not`, `an_input_that_its_source_marks_as_silence_is_silence`, `uninitialize_from_a_render_notification_is_refused_and_leaves_the_instance_initialized`, `uninitialize_from_the_input_callback_is_refused_and_leaves_the_instance_initialized`
- test `crates/host/src/au/tests/state.rs`: `the_class_info_restores_the_state_it_was_read_with`, `a_class_info_of_version_0_or_1_restores_and_one_of_another_version_is_refused`, `a_class_info_without_hapto_s_block_restores_the_parameter_data_as_an_untitled_preset`, `a_class_info_restore_prefers_hapto_s_block_then_juce_s_then_the_parameter_data`, `the_present_preset_is_a_name_the_host_sets_and_a_factory_preset_is_refused`, `a_change_of_state_during_the_plugin_s_own_gestures_is_announced_as_the_last_one_ends`
- test `crates/host/src/au/tests/view.rs`: `only_a_plugin_with_an_editor_offers_a_view`, `the_view_factory_describes_itself_with_the_plugin_s_name`, `a_host_on_another_thread_finds_the_same_view_with_no_fault_and_no_new_editor`
- test `crates/host/src/au/tests/midi.rs`: module, `a_midi_1_event_list_sent_before_initialize_by_a_host_with_no_protocol_is_upgraded_too`, `a_midi_2_event_list_from_a_midi_2_host_reaches_the_processor_as_it_came`, `a_midi_1_event_list_from_a_midi_1_host_reaches_the_processor_upgraded_as_before`, `on_macos_26_3_a_midi_2_host_s_midi_1_reaches_the_processor_by_coremidi_s_rules`, `on_macos_26_3_audiotoolbox_refuses_each_callback_from_a_host_of_the_other_kind`, `a_burst_of_replies_goes_out_96_packets_a_render_and_each_reply_whole_in_one`
- test `crates/host/src/au/tests/midi/protocol.rs`: module, `an_uninitialized_component_reports_midi_2_unless_the_host_set_midi_1`, `initialize_latches_the_host_s_protocol_until_uninitialize`, `a_protocol_that_the_host_sets_while_the_processor_is_built_is_latched`, `the_component_takes_every_host_protocol_at_any_time_and_refuses_a_read_of_it`, `a_change_of_the_reported_protocol_notifies_its_listeners`, `uninitialize_notifies_only_when_the_value_set_meanwhile_changes_the_reported_protocol`, `a_host_that_set_no_protocol_reads_the_new_one_in_its_listener_at_initialize_and_uninitialize`, `an_instance_that_a_listener_initializes_again_at_uninitialize_renders`, `an_instance_that_a_listener_uninitializes_at_initialize_can_be_initialized_again`, `a_plugin_that_only_sends_midi_notifies_no_change_of_a_protocol_that_it_does_not_have`, `a_render_under_way_at_uninitialize_sends_its_midi_in_the_latched_protocol`
- test `crates/host/src/au/tests/midi/out.rs`: module, `a_midi_2_host_s_event_list_callback_gets_the_plugin_s_midi_2_as_it_was_sent`, `a_midi_1_host_s_event_list_callback_gets_the_plugin_s_midi_downgraded_by_the_engine`, `a_host_that_sets_no_protocol_gets_midi_1_bytes_through_the_packet_list_callback`, `a_callback_that_a_host_sets_after_initialize_gets_the_next_render_s_midi_out`, `the_component_calls_the_event_list_s_block_alone_while_both_callbacks_are_set`, `each_callback_passes_output_0`, `each_of_the_component_s_callbacks_gets_the_render_s_time_stamp_and_the_midi_out_in_time_order`, `many_packets_at_one_frame_keep_the_order_sent`, `a_block_that_fills_a_list_goes_out_in_several_calls_and_loses_nothing`, `nothing_goes_out_and_a_loss_is_counted_when_the_downgrade_drops_every_message`, `an_event_list_carries_what_its_protocol_allows_and_counts_a_reserved_type_as_lost`, `a_midi_2_event_list_takes_midi_1_s_channel_voice_messages_upgraded_with_each_group_s_state`, `a_message_on_a_sysex_s_group_ends_it_in_a_packet_list_and_the_sysex_counts_as_lost`, `a_packet_list_holds_each_group_s_sysex_whole_and_every_group_in_one_byte_stream`, `a_sysex_that_spans_renders_goes_out_whole_in_the_last_unless_a_reset_comes_between`, `the_longest_sysex_goes_out_whole_in_a_packet_list`, `the_packets_of_a_list_that_its_callback_refuses_count_as_lost`, `a_callback_cleared_while_a_render_is_under_way_is_not_called_once_the_clear_returns`, `a_plugin_that_sends_midi_names_one_output_and_one_that_sends_none_offers_no_callbacks`
- test `crates/host/src/au/midi_out/tests.rs`: module, `an_event_list_reads_back_as_the_event_list_selector_reads_a_host_s`, `a_packet_list_puts_each_packet_where_midi_packet_next_finds_it`, `a_full_list_refuses_the_next_message_and_an_empty_one_takes_it`, `the_order_is_by_frame_and_then_by_the_order_sent`, `a_list_takes_a_packet_that_ends_at_its_last_byte`, `each_list_holds_the_bytes_that_coremidi_s_own_calls_write`
- test `crates/host/tests/au_view.rs`: module, `a_view_opens_the_editor_passes_it_the_host_s_sizes_and_closes_it_when_freed`, `the_editor_waits_until_the_host_puts_the_view_in_a_window`, `a_view_that_moves_to_another_window_keeps_its_editor_and_tells_it_its_size`, `a_view_out_of_its_window_keeps_its_editor_and_is_placed_again_when_it_returns`, `an_editor_that_fails_to_open_in_the_window_counts_a_fault`, `closing_the_instance_closes_the_editor_of_a_view_that_the_host_still_holds`, `a_view_put_in_a_window_after_the_instance_closed_opens_nothing`, `a_view_put_in_a_window_after_a_close_that_leaked_the_engine_opens_nothing`, `an_instance_closed_inside_its_editor_s_open_is_left_alone`, `each_view_has_an_editor_of_its_own_and_the_first_is_the_one_made_at_open`, `a_plugin_that_makes_no_editor_offers_no_view`, `an_initialize_and_an_uninitialize_from_another_thread_run_on_the_main_thread`, `an_initialize_from_another_thread_is_refused_when_the_main_thread_never_takes_it`, `a_change_of_the_protocol_notifies_on_the_thread_that_made_the_call`
- test `crates/host/src/engine/tests.rs`: `through_every_shell`, `Editing`, `a_release_closes_each_editor_that_a_view_still_holds_open`
- test `crates/host/src/boundary/loom_models.rs`: `loom_the_midi_queue_hands_each_packet_that_fits_over_once_and_in_order`
- test `crates/host/tests/alloc_gate.rs`: `a_render_through_the_audio_units_exporter_does_not_allocate`, `a_render_that_sends_midi_out_through_the_audio_units_exporter_does_not_allocate`, `renders_that_fill_a_list_or_send_the_longest_sysex_do_not_allocate`
- `crates/host/src/au/presets.rs`: module
- test `crates/host/src/au/tests/presets.rs`: module

### D123. The Audio Units bundle

[Record section](decisions.md#d123-the-audio-units-bundle)

- `crates/host/src/au_export.rs`: `export_au`
- `crates/host/src/au/record.rs`: module, `record`, `record_len`, `tag`
- `crates/cli/src/bundle.rs`: `build`, `Bundles`, `ComponentBundle`, `Bundles::install`, `ComponentBundle::install`, `REGISTRAR`, `rescan`, `InstallError`, `RootCopy`, `joined`, `needs_root`, `root_commands`, `Bundle::warn_if_installed`, `Site`, `Site::lay_out`, `Site::remove`, `remove_dir`
- `crates/cli/src/bundle/component.rs`: module, `SEGMENT`, `SECTION`, `FORMAT`, `FACTORY`, `Component`, `Component::read`, `Component::parse`, `Component::entry`, `Component::codes`, `version_number`
- `crates/cli/src/bundle/format/section.rs`: module, `mach_o_section`, `section_of`, `name`
- `crates/cli/src/bundle/layout.rs`: `COMPONENT`, `Layout::bundle`
- `crates/cli/src/bundle/mach_o.rs`: `Universal::au_version`, `Universal::lay_out`, `Universal::entry`, `Universal::write_info_and_sign`, `Universal::plist`
- `crates/cli/src/tool.rs`: `joined`
- `crates/cli/src/validate.rs`: `run`, `AUVAL_ARGS`, `AUVAL_NOT_FOUND`, `Load`, `Validator::hint`, `Validator::reads_output`, `run_auval`, `auval_command`, `run_keeping_output`, `Tee`
- `examples/gain/Cargo.toml`: `au`
- `crates/cli/template/Cargo.toml.tmpl`: `au`
- test `crates/host/src/au/tests/record.rs`: `the_record_names_the_component_s_type_and_codes_and_the_plugin`, `each_feature_with_a_standard_tag_adds_it_after_the_category_s`, `a_record_matches_the_golden_record_that_cargo_hapto_reads`
- test `crates/cli/src/bundle/component/tests.rs`: `the_golden_record_reads_as_the_component_that_it_describes`, `the_section_and_the_factory_are_the_ones_that_export_au_names`, `a_record_of_another_format_or_cut_short_is_refused`, `a_module_s_record_is_read_from_its_section_and_one_without_has_none`, `the_entry_holds_apple_s_keys_in_order_with_the_codes_hosts_look_up`, `a_version_packs_into_the_number_that_audio_units_take`
- test `crates/cli/src/bundle/format/section/tests.rs`: module, `module`, `a_section_is_found_by_its_segment_and_its_name`, `a_section_is_found_past_a_command_of_another_kind_and_another_segment`, `a_section_past_the_file_s_end_or_a_file_of_another_kind_is_refused`, `a_module_built_here_has_code_in_its_text_section`
- test `crates/cli/src/bundle/layout/tests.rs`: `the_bundle_holds_the_module_under_its_architecture`, `each_install_folder_is_under_its_variable_or_at_its_path`
- test `crates/cli/src/bundle/mach_o/tests.rs`: `a_component_s_plist_ends_with_its_audio_components_entry`, `a_version_that_can_t_number_the_component_fails_before_either_bundle_is_laid_out`, `plutil_accepts_the_plists`, `both_bundles_hold_the_module_and_are_signed`
- test `crates/cli/src/bundle/tests.rs`: `refused_copies_give_one_set_of_commands_that_rescans_after_a_component`, `every_failed_install_is_reported_with_the_commands_last`, `a_bundle_moves_into_place_only_once_it_is_whole`, `a_bundle_that_a_build_no_longer_makes_is_removed`
- test `crates/cli/src/validate/tests.rs`: `auval_runs_strictly_on_the_component_s_codes_in_process_and_out_of_process`, `the_ssh_hint_is_added_only_when_auval_did_not_find_the_component`, `the_output_of_a_validator_whose_hint_reads_it_is_kept`, `every_validator_that_failed_is_reported`

### D124. The computer's MIDI devices through Windows MIDI Services

[Record section](decisions.md#d124-the-computers-midi-devices-through-windows-midi-services)

- `crates/midi-devices/src/lib.rs`: module
- `crates/midi-devices/src/api.rs`: module, `MidiApi`, `ApiError`
- `crates/midi-devices/src/devices.rs`: `Devices::new`, `Devices::with_api`, `Devices::api`, `Devices::reading`
- `crates/midi-devices/src/windows_backend.rs`: module, `Reader`, `Reader::new`, `Reader::with_api`, `Input`, `Input::open`, `Input::has_left`, `Input::close`, `Output`, `Output::open`, `Output::has_left`, `Output::begin_close`, `Output::close`
- `crates/midi-devices/src/windows_backend/signal.rs`: `in_its_priority_class`
- test `crates/midi-devices/src/windows_backend/signal/tests.rs`: `an_open_that_raises_the_apps_priority_class_leaves_it_as_it_was`
- `crates/midi-devices/src/winmm/mod.rs`: `Reader`
- `crates/midi-devices/src/alsa/mod.rs`: `Reader`
- `crates/midi-devices/src/coremidi/mod.rs`: `Reader`
- `crates/midi-devices/src/none.rs`: `Reader`
- `crates/midi-devices/src/midi_services/mod.rs`: module, `gave`, `guarded`, `Reader`, `Reader::new`, `Reader::for_any_api`, `Reader::list`, `Reader::is_watched`, `LISTING`
- `crates/midi-devices/src/midi_services/endpoints.rs`: module, `KEY_PREFIX`, `is_key_of`, `Found`, `Found::devices`, `Found::place`, `Found::holds`, `Found::listed`, `Found::entries`, `Found::cable_entry`, `Place`, `Route`, `Route::pass`, `Route::onto`, `Table`, `Table::add`, `Table::update`, `Table::remove`, `Endpoint`, `Endpoint::takes`, `Endpoint::place`, `Kind`, `Cable`, `Cable::only`, `Port`, `Flow`, `Flow::of`
- `crates/midi-devices/src/midi_services/watch.rs`: module, `FOUND`, `LISTS`, `ENUMERATED`, `CHANGES`, `devices`, `place`, `holds`, `takes`, `changes`, `is_multi_client`, `enumerated`, `takes_of`, `declared`, `mark`, `Watchers`, `start`, `change`, `update`, `stopped`, `format`, `read`, `cables`, `flow`, `port`, `function_flow`
- `crates/midi-devices/src/midi_services/connections.rs`: module, `CONNECTIONS`, `Connections`, `Connections::take_unused`, `Connection`, `Reading`, `attach`, `detach`, `Share`, `Share::new`, `Share::outlet`, `Outlet`, `Outlet::send`, `Line`, `connect`, `open`, `refusal`, `deliver`
- test `crates/midi-devices/src/midi_services/connections.rs`: `sends_on_one_connection_go_one_at_a_time_in_the_order_that_they_came`
- `crates/midi-devices/src/midi_services/output.rs`: module, `Output`, `Output::open`, `Output::has_left`, `Output::close`, `Output::shut`, `Shared`, `send`, `Sender`, `Sender::is_stopped`, `Sender::takes`, `Sender::send`, `per_send`, `SEND_WORDS`, `SYSEX_WORDS`, `CLOSE_WAIT`
- test `crates/midi-devices/src/midi_services/output.rs`: `a_send_of_a_sysex_holds_whole_packets_and_at_least_one`
- `crates/midi-devices/src/midi_services/input.rs`: module, `Input`, `Input::open`, `Input::has_left`, `Input::close`
- `crates/midi-devices/src/midi_services/time.rs`: module, `instant`, `frequency`, `nanos`
- `crates/midi-devices/src/group.rs`: module, `group_of`, `on_group`, `on_group_1`
- `crates/midi-devices/src/clock.rs`: `Instant::nanos_ago`
- `crates/midi-devices/src/marks.rs`: module, `Marks`, `Mark`
- `crates/midi-devices/src/app_name.rs`: module, `set_app_name`, `SetAppNameError`, `app_name`
- `crates/midi-devices/src/error.rs`: `OpenError::Refused`
- `crates/midi-devices/src/midi_services/detect.rs`: module, `Detected`, `Detected::ensure_service_available`, `Detected::session`, `Detected::clock_now`, `Detected::clock_frequency`, `Detected::send_now`, `Detected::is_hybrid`, `Detected::endpoint_watcher`, `Detected::port_watcher`, `Detected::create_loopback`, `Detected::remove_loopback`, `Detected::create_virtual_device`, `detect`, `check`, `FIRST_BUILD`, `supported`, `usable`, `build`, `service_enabled`, `start_type`, `Handle`
- `crates/midi-devices/src/midi_services/worker.rs`: module, `SERVICE`, `Service`, `ServiceState`, `ServiceState::is_final`, `start`, `listed`, `run`, `looks`, `report`, `OnPanic`
- `crates/midi-devices/src/midi_services/bindings.rs`: `MidiApi`, `MidiApiMode`, `MidiEndpointDeviceWatcher`, `MidiEndpointDeviceInformation`, `MidiLegacyPortDeviceWatcher`, `MidiLegacyPortDeviceInformation`, `MidiSession`, `MidiEndpointConnection`, `MidiClock`, `MidiDeclaredStreamConfiguration`, `MidiProtocol`
- `crates/midi-devices/build.rs`: module
- `crates/midi-devices/Cargo.toml`: `windows-core`, `windows-collections`, `windows-time`, `Wdk_System_SystemServices`, `Win32_System_Services`, `Win32_System_SystemInformation`
- `Cargo.toml`: `windows-core`, `windows-collections`, `windows-time`, `windows-bindgen`
- `xtask/Cargo.toml`: `windows-bindgen`
- `xtask/src/generate.rs`: `midi_services_bindings`, `MIDI_SERVICES_METADATA`, `MIDI_SERVICES_TYPES`, `MIDI_SERVICES_TEST_TYPES`, `MIDI_SERVICES_HEADER`
- `.gitattributes`: `winmd`
- `crates/standalone/src/lib.rs`: `App::with_midi_api`, `App::with_midi_name`
- `crates/standalone/src/app.rs`: `run`
- `crates/standalone/src/midi.rs`: `Midi::new`
- `scripts/run-midi-services-tests.sh`: `version`, `sha256`, `run`
- test `crates/midi-devices/src/midi_services/tests.rs`: module, `with_the_api_a_list_reads_through_windows_midi_services`, `without_the_api_a_list_reads_through_winmm`, `a_device_that_goes_and_comes_back_keeps_its_id`, `Loopback`, `a_midi_2_loopback_pair_is_listed_whole_once_in_each_direction`, `Virtual`, `a_virtual_midi_2_device_is_listed_by_its_active_blocks_and_follows_its_changes`, `Sender`, `Pair`, `a_note_sent_into_a_loopback_reaches_an_input_on_the_other_side_on_its_group`, `a_long_sysex_sent_into_a_loopback_reaches_an_input_whole`, `a_message_lands_at_the_frame_of_its_stamp`, `an_input_closes_and_opens_again_while_messages_flow_into_it`, `inputs_of_one_device_share_its_connection_until_the_last_closes`, `an_input_whose_device_leaves_is_closed_at_the_tick`, `an_input_opens_and_reads_again_after_the_service_restarts`, `write_now`, `what_an_output_sends_into_a_loopback_reaches_the_other_side_as_midi_2_on_its_group`, `a_sysex_longer_than_one_send_holds_reaches_the_other_side_whole`, `closing_an_output_ends_its_notes_and_pedals_on_their_group`, `an_input_and_an_output_of_one_endpoint_share_its_connection_until_both_close`, `an_endpoint_that_comes_back_opens_on_a_new_connection_while_an_old_one_is_held`, `an_open_device_leaves_the_app_in_its_priority_class_through_either_api`
- test `crates/midi-devices/src/backend_tests.rs`: module, `frame`
- test `crates/midi-devices/src/midi_services/endpoints/tests.rs`: module, `a_midi_1_endpoint_is_a_device_for_each_cable_named_after_its_port`, `a_midi_1_endpoint_that_describes_no_cable_is_one_device_each_way`, `a_midi_2_endpoint_is_one_device_in_each_direction_that_it_carries`, `blocks_that_flow_both_ways_together_carry_both_and_no_blocks_carry_both`, `a_table_keeps_each_place_and_says_whether_it_changed`, `a_cable_takes_its_groups_messages_on_group_1_and_a_midi_2_device_takes_every_message`, `a_packet_goes_out_to_a_cable_on_its_group_and_to_a_midi_2_device_as_it_is`, `a_midi_1_endpoint_takes_bytes_and_a_ump_endpoint_takes_its_protocol`, `a_device_is_found_at_its_endpoint_on_its_route`, `only_this_backends_keys_are_its_own`, `ump`
- test `crates/midi-devices/src/midi_services/time.rs`: `ticks_in`, `ticks_become_nanoseconds_at_the_clocks_frequency`
- test `crates/midi-devices/src/group.rs`: `only_utility_and_stream_messages_have_no_group`, `a_message_of_a_type_with_a_group_moves_to_group_1`, `a_message_moves_to_any_group`
- test `crates/midi-devices/src/outputs/feed/tests.rs`: `Packets`, `a_byte_device_counts_every_groups_notes_on_one_set_of_channels`, `a_midi_2_device_gets_each_packet_as_it_came_and_its_notes_end_on_their_group`, `a_midi_1_packet_device_gets_the_downgrade_on_each_messages_group`, `a_packet_device_gets_a_sysex_whole_with_its_group`, `a_feed_set_to_other_midi_sends_the_next_event_and_its_endings_in_it`
- test `crates/midi-devices/src/inputs/tests.rs`: `a_midi_2_devices_note_on_a_later_group_ends_on_its_group`
- `examples/midi-probe/src/bin/standalone.rs`: `main`
- test `crates/midi-devices/src/marks.rs`: `a_list_is_marked_until_its_mark_drops`
- test `crates/midi-devices/src/midi_services/detect.rs`: `the_api_is_supported_from_build_26200`, `legacy_mode_and_a_disabled_service_rule_it_out_and_hybrid_mode_does_not`, `detection_returns_on_any_pc_without_a_panic`

### D125. Typed parameters and the control hook

[Record section](decisions.md#d125-typed-parameters-and-the-control-hook)

- `crates/params/src/decl.rs`: `Kind::step_by`, `Range::step_by`, `CONTINUOUS_STEP`
- test `crates/params/tests/snap.rs`: `a_step_moves_by_the_kinds_own_step_and_stops_at_the_ends`, `a_step_too_small_for_an_f32_still_moves`, `a_step_lands_on_a_legal_value_and_moves_its_way_until_an_end`, `a_step_of_one_goes_to_the_next_legal_value`
- `crates/params/src/meta.rs`: `ParamDecl::parse_real`
- test `crates/params/tests/meta.rs`: `a_bool_shows_on_or_off_and_reads_only_the_words_for_on_and_off`
- `crates/bridge/src/protocol.rs`: `PROTOCOL_VERSION`, `PageMessage::Step`, `PageMessage::Reset`, `PageMessage::Enter`
- `crates/bridge/src/dispatcher.rs`: `Dispatcher`, `Dispatcher::receive`, `Dispatcher::write`
- `crates/bridge/src/param_map.rs`: `param_map`
- test `crates/bridge/tests/dispatcher.rs`: `a_step_moves_by_the_parameters_own_step_and_is_answered`, `a_step_outside_a_drag_is_one_host_gesture_and_one_undo_step`, `a_step_a_reset_and_an_entry_inside_a_drag_join_it`, `a_step_or_an_entry_inside_a_drag_starts_from_the_value_the_drag_shows`, `a_reset_returns_to_the_default`, `an_entry_is_read_in_the_parameters_units_and_unreadable_text_changes_nothing`, `a_write_naming_a_key_the_plugin_does_not_list_is_dropped_and_counted`
- `crates/bridge/tests/fixtures/messages.json`: `step up`, `reset`, `enter`, `fractional steps`
- `page/src/client.ts`: `BoundParam`, `stepCount`
- `page/src/held.ts`: `ComputedWrite`, `isBarrier`, `HELD_BARRIERS`, `barrier`
- `page/src/hooks.ts`: `ParamInfo`, `ParamMap`, `Empty`, `UseParamBase`, `ContinuousParam`, `BoolParam`, `ChoiceParam`, `AnyParam`, `UseParamResult`, `roundHalfEven`, `withKind`, `createHooks`, `useParam`
- `page/src/control.ts`: module, `useControl`, `ControlOptions`, `ControlProps`, `switchProps`, `sliderProps`, `attach`, `KEY_STEPS`, `WHEEL_QUIET`, `openSteps`, `settleSteps`, `endSteps`, `heldKey`, `claimKeys`, `releaseKeys`
- test `page/test/useControl.test.tsx`: module
- test `page/test/useParam.test.ts`: `sends a step, a reset and an entry, and shows the native side's answer`, `a step, a reset or an entry inside a drag shows the native side's answer, and the next onDrag holds again`, `a step that is not a whole number inside a drag leaves the dragged value shown`, `a bool is on from one half, and turns on and off as a set does`, `a choice shows the label it snaps to and is chosen by label`, `an id the map lacks reads as a continuous parameter named by its id`
- test `page/test/client.test.ts`: `a step, a reset and an entry become protocol messages`, `a held step, reset or entry goes out in order, between the sets on either side of it`
- test `page/test/held.test.ts`: `a held step, reset or enter is a barrier: the sets on either side of it both go out`, `past the barriers' cap a call is refused and a step is dropped`
- test `page/test/types.ts`: `typeChecks`, `noEventsCommandsOrValues`
- `crates/cli/template/page/src/main.tsx.tmpl`: `Knob`, `BypassSwitch`
- `crates/cli/src/init.rs`: `KindTemplate`
- test `crates/cli/src/init/tests.rs`: `each_kind_s_page_controls_parameters_that_it_declares`
- `examples/gain/page/src/Gain.tsx`: `GainSlider`

### D126. Commands are the plugin's methods

[Record section](decisions.md#d126-commands-are-the-plugins-methods)

- `crates/macros/src/commands.rs`: module, `expand`, `Param`, `Param::read`, `is_option`, `Command`, `Command::read`, `Command::write`, `Command::call`, `Command::signature`, `adds_cfg`, `refuse_shape`, `output`
- `crates/macros/src/docs.rs`: `first_paragraph`, `doc_lines`
- `crates/macros/src/lib.rs`: `commands`, `combine`
- test `crates/macros/src/commands/tests.rs`: `each_signature_that_no_command_can_have_is_refused_with_its_reason`, `each_parameter_result_or_item_that_no_command_can_have_is_refused_with_its_reason`, `an_attribute_that_a_condition_adds_to_a_command_is_no_refusal`, `the_attribute_takes_no_arguments_and_goes_on_the_plugins_own_block`, `a_refused_block_is_kept_as_written_with_no_commands_and_no_check`, `a_block_that_compiles_is_checked_unless_it_is_generic`
- test `crates/macros/src/docs.rs`: `a_doc_line_loses_its_one_space_and_a_block_comment_its_stars`
- `crates/host/src/lib.rs`: `commands`
- `crates/host/src/commands.rs`: module, `Commands`, `Commands::NONE`, `Commands::methods`, `Commands::names`, `named`, `CommandMethods`, `Command`, `Command::new`
- `crates/host/src/typescript.rs`: `jsdoc`, `TypeScript`, `TypeScript::of`, `escape_docs`
- `crates/host/doc/commands.rs`: module
- `crates/host/src/commands/private.rs`: module, `Args`, `Args::new`, `Args::take`, `Args::finish`, `ResultKind`, `ValueKind`, `AsResult::encode`, `AsResult::returns`, `AsValue::encode`, `AsValue::returns`
- `crates/host/src/commands/calls.rs`: module, `CallQueue`, `CallQueue::push`, `CallQueue::running`, `run_calls`
- `crates/host/src/plugin.rs`: `Plugin::COMMANDS`
- `crates/host/src/editor.rs`: `EditorParts::call`, `EditorParts::in_command`
- `crates/host/src/engine/mod.rs`: `Engine::tick`, `OnThread`, `Clear`
- `crates/host/src/faults.rs`: `Fault::CommandPanic`
- `crates/bridge/src/dispatcher.rs`: `Call`, `Answer`, `Dispatcher::with_calls`, `Dispatcher::invoke`, `Dispatcher::tick`
- `crates/webview/src/native.rs`: `Native::new`
- test `crates/webview/src/native.rs`: `a_page_call_runs_at_the_plugins_tick_and_the_next_native_tick_replies`
- `crates/webview/src/fixtures.rs`: `engine_panel`, `during_dialog`
- `page/src/client.ts`: `createClient`
- test `page/test/client.test.ts`: `a reply before the snapshot, to an earlier page's call of the same id, settles no call`
- `crates/standalone/src/page_bindings.rs`: `write`
- `crates/cli/src/page_bindings.rs`: `FILE`
- `examples/gain/src/lib.rs`: `Gain::version`
- `examples/gain/page/src/generated/hapto.ts`: `Commands`
- test `crates/host/tests/commands.rs`: `a_call_waits_for_the_tick_and_runs_before_idle`, `an_error_reaches_the_page_as_its_text_and_an_ok_as_its_value`, `arguments_that_do_not_fit_fail_the_call_and_run_nothing`, `a_panic_in_a_command_fails_its_call_and_is_a_fault`, `a_test_calls_a_command_as_the_page_does`, `a_call_made_while_calls_run_waits_for_the_next_tick`, `an_option_may_be_left_out_and_a_raw_or_clashing_name_is_a_plain_key`, `only_a_doc_comments_first_paragraph_reaches_the_typescript_and_its_star_slash_is_escaped`, `two_types_with_one_typescript_name_are_refused`, `a_type_that_names_itself_is_declared_once`, `a_generic_block_lists_its_commands_for_each_type`, `a_call_that_never_runs_drops_its_answer`, `the_typescript_types_each_command_with_its_docs_and_declares_the_plugins_own_types`
- test `crates/host/src/commands/refusals.rs`: module
- test `crates/bridge/tests/dispatcher.rs`: `a_call_goes_to_the_plugins_side_and_its_answer_is_posted_at_the_next_tick`, `an_answer_comes_after_the_changes_that_its_tick_posts`, `with_no_calls_each_call_is_answered_with_an_error`
- test `crates/webview/tests/hidden_window/page.rs`: `Probe::seen`

### D127. Long work as async commands

[Record section](decisions.md#d127-long-work-as-async-commands)

- `crates/host/src/async_runtime.rs`: module, `spawn`, `spawn_blocking`, `JoinHandle`, `JoinHandle::abort`, `JoinError`, `Why`, `enter`, `MAX_BLOCKING_THREADS`, `runtime`, `builder`
- test `crates/host/src/async_runtime.rs`: `blocking_work_runs_on_at_most_eight_threads_at_once`
- `crates/host/src/engine/module.rs`: module, `keep_loaded`
- `crates/host/src/mailbox.rs`: module, `Returned`, `Mailbox`, `Mailbox::check`, `Mailbox::post`, `Mailbox::send_back`, `Mailbox::take_steps`, `Mailbox::take_returned`, `Mailbox::number`, `Mailbox::track`, `Mailbox::untrack`, `Mailbox::is_closed`, `Mailbox::wake_on_arrival`, `Mailbox::close`, `WakeOnArrival`, `Closable`, `lock`
- `crates/host/src/handle.rs`: module, `run_posted`, `Steps`, `drop_caught`, `PluginHandle`, `PluginHandle::of`, `PluginHandle::with`, `PluginHandle::post`, `downcast`, `Ended`
- test `crates/host/src/handle.rs`: `closures_run_in_the_order_sent_and_one_sent_while_they_run_waits`, `a_closure_still_waiting_when_the_instance_ends_never_runs`, `a_panic_with_nothing_waiting_for_it_is_the_ticks`, `panics_as_closures_drop_after_the_end_in_the_middle_are_each_handed_over`, `a_panic_that_a_tests_driver_raises_drops_the_rest_one_at_a_time`, `a_panic_as_a_result_that_nothing_awaits_drops_is_the_ticks`, `a_handle_of_another_plugin_is_refused_where_it_is_made`, `a_handle_or_a_channel_is_refused_on_the_audio_thread`
- `crates/host/src/ipc.rs`: module
- `crates/host/src/commands/channel.rs`: module, `Channel`, `Channel::send`, `Channel::is_closed`, `Channel::open`, `Opened`, `Opened::close`, `SendError`, `ChannelArg`, `ChannelText`
- test `crates/host/src/commands/channel.rs`: `a_message_that_does_not_encode_fails_and_the_end_of_the_instance_fails_the_rest`
- `crates/host/src/commands/calls.rs`: `Reply`, `Reply::message`, `CallQueue::start`, `CallQueue::spawn`, `CallQueue::deliver`, `CallQueue::route`, `panicked`, `run_calls`, `Caught`
- `crates/host/src/commands/private.rs`: `Task`, `Begun`, `Context`, `Opening`, `signature`, `HandleKind`, `OwnHandle`, `ChannelKind`, `JsonKind`, `AsHandle::take`, `AsChannel::take`, `AsJson::take`
- `crates/host/src/commands/refusals.rs`: `HandleOfAnother`
- `crates/host/src/commands.rs`: `Run`, `Commands::begin`
- `crates/host/src/parts.rs`: `Parts::mailbox`, `Driver::call`, `Driver::messages`, `Driver::run_posted`, `Driver::listen`, `Driver::hear`, `Driver::drive`, `Heard`, `raise`, `Unpark`, `PATIENCE`
- test `crates/host/src/parts.rs`: `a_command_that_never_ends_fails_its_call_once_the_wait_is_over`
- `crates/host/src/editor.rs`: `EditorParts::call`, `EditorParts::in_command`
- `crates/host/src/engine/mod.rs`: `Engine::tick`, `Engine::run_posted`, `Engine::release`
- `crates/host/src/faults.rs`: `Fault::PostedPanic`
- test `crates/host/src/cabi/tests.rs`: `an_instance_bound_to_no_thread_runs_what_its_handle_sends_at_its_tick`, `an_instance_bound_to_its_thread_runs_what_its_handle_sends_at_its_tick`
- test `crates/host/src/vst3/tests.rs`: `a_release_inside_a_tick_leaks_what_the_tick_still_uses`, `a_release_on_another_thread_leaks_the_plugin_drops_the_processor_and_counts`
- test `crates/host/src/vst3/tests/run_loop.rs`: `PanicsOnDrop`, `a_panic_as_a_waiting_closure_drops_leaves_the_rest_of_the_release_to_run`, `panics_as_two_waiting_closures_drop_each_count_and_the_release_still_runs`, `a_release_inside_a_closure_catches_each_panic_as_those_behind_it_drop`, `a_release_under_the_audio_thread_s_mark_closes_the_mailbox_and_runs_on`
- `crates/macros/src/commands.rs`: `expand`, `Shape`, `Shape::read`, `Command::now`, `Command::later`, `Command::decode`, `Command::signature`
- `crates/macros/src/lib.rs`: `own`
- test `crates/macros/src/commands/tests.rs`: `an_async_command_runs_later_and_a_plain_one_now`
- `crates/bridge/src/protocol.rs`: `PROTOCOL_VERSION`, `NativeMessage::Channel`, `NativeMessage::ChannelEnd`
- `crates/bridge/src/dispatcher.rs`: `Call`, `Outgoing`, `Channels`, `Channels::message`, `Channels::end`, `Dispatcher::live`, `Dispatcher::set_live`
- test `crates/bridge/tests/dispatcher.rs`: `a_calls_channel_messages_go_in_order_with_its_reply_and_after_it`, `a_channel_message_for_a_page_session_that_ended_is_dropped_and_says_so`, `a_channel_of_a_page_session_that_was_ended_takes_nothing`, `a_channel_of_a_dispatcher_that_was_dropped_takes_nothing`
- `crates/webview/src/native.rs`: `PageReply`
- test `crates/webview/src/native.rs`: `a_channels_messages_reach_the_page_and_close_once_its_dispatcher_is_gone`
- `page/src/channel.ts`: module, `Channel`, `deliverToChannel`, `endChannel`
- `page/src/ids.ts`: module, `nextFreeId`
- `page/src/client.ts`: `createClient`
- test `page/test/channel.test.ts`: `takes the command's messages in order, before the call resolves`, `stays open after the call until the native side ends it`, `a message before the snapshot is an earlier page's, and reaches no channel`
- `.github/workflows/ci.yml`: `The engine with the C interface alone`
- test `crates/host/tests/async_commands.rs`: `a_load_streams_its_progress_decodes_away_and_keeps_at_a_tick`, `a_plain_commands_messages_reach_the_page_before_its_result`, `a_channel_kept_past_the_result_still_reaches_the_page`, `a_channel_whose_page_is_gone_closes_and_its_sends_fail`, `a_closure_at_the_tick_runs_as_a_command_does`, `a_reply_that_is_a_closure_closes_the_channels_it_cannot_take`, `a_panic_before_a_wait_in_a_closure_or_in_a_posted_closure_counts_a_fault`, `a_closure_sent_after_the_instance_ended_returns_ended`, `the_end_of_the_instance_aborts_its_async_commands`, `a_thread_of_the_plugins_own_sends_its_tick_a_closure`, `a_test_drives_an_async_command_through_the_instances_own_mailbox`, `a_closures_panic_reaches_the_test_that_runs_it`, `a_handle_is_no_argument_and_a_channel_is_typed_by_its_messages`, `a_channel_argument_that_is_no_channel_fails_the_call_and_says_so`, `a_handle_made_for_another_plugin_is_refused_with_both_names`

### D130. The per-note controllers a plugin reads

[Record section](decisions.md#d130-the-per-note-controllers-a-plugin-reads)

- `crates/host/src/info.rs`: `PluginInfo::note_controllers`, `NoteController`, `NoteController::registered`, `NoteController::assignable`, `NoteController::with_default`, `NoteAddress`, `NoteAddress::is`, `check_info`, `check`
- `crates/host/src/vst3/mod.rs`: `export_vst3`
- `crates/host/src/cabi/mod.rs`: `export_cabi`
- `crates/host/src/au_export.rs`: `export_au`
- `crates/macros/src/manifest.rs`: `defaults`, `left_out`
- `crates/midi/src/controller.rs`: `per_note_name`, `per_note_default`, `registered_per_note`
- `crates/midi/src/message.rs`: `Message::NoteControl`, `Named::per_note`
- `crates/midi/src/voices/state.rs`: `NOTE_CONTROLS`
- `crates/host/src/vst3/component/expression.rs`: module, `Expression::by_type`, `Expression::by_address`, `Expression::by_midi2_type`, `Expression::message`, `Expression::controller_message`, `listed`
- `crates/host/src/vst3/component/midi.rs`: `read_events`, `expression`, `int_expression`
- `crates/host/src/vst3/component.rs`: `Component::process_block`
- `crates/host/src/vst3/component/midi_out.rs`: module, `write_events`, `native`, `expression`, `expressed`
- `examples/midi-probe/src/lib.rs`: `MidiProbe`, `Tone::render`
- test `crates/host/src/info.rs`: `a_registered_note_controller_takes_its_name_and_rest_from_its_number`, `a_registered_note_controller_that_midi_2_0_reserves_is_refused`, `an_assignable_note_controller_without_a_title_is_refused`, `a_note_controller_that_rests_at_no_value_is_refused`, `note_controllers_without_midi_input_are_refused`, `a_note_controller_declared_twice_is_refused`, `a_registered_and_an_assignable_controller_of_one_number_are_two`, `a_plugin_that_takes_no_midi_may_declare_no_note_controller`
- test `crates/host/src/info/note_refusals.rs`: module, `Twice`, `WithoutMidi`, `Reserved`
- test `crates/host/src/info/manifest_refusals.rs`: `FieldInNeither`
- test `crates/host/src/vst3/tests/note_controllers.rs`: module, `a_plugin_s_note_controllers_are_listed_after_the_six_under_vst3_s_types_for_them`, `a_declared_controller_rests_where_it_says_and_is_bipolar_at_the_centre`, `a_host_asking_past_the_list_or_off_the_event_bus_is_refused`, `an_expression_of_a_declared_controller_reaches_the_plugin_as_that_per_note_controller`, `an_expression_of_a_type_that_the_plugin_doesn_t_list_is_dropped`, `an_integer_expression_of_a_declared_controller_brings_its_32_bits_to_the_plugin`, `an_integer_expression_of_one_of_the_six_holds_the_controller_s_own_bits`, `an_integer_expression_that_names_no_listed_controller_is_dropped`, `a_declared_controller_that_the_plugin_sends_on_goes_back_out_as_its_note_expression`, `only_a_listed_controller_for_a_note_that_its_host_named_goes_out`, `a_declared_controller_reads_as_text_in_percent_and_back`
- test `crates/host/src/vst3/tests/groups.rs`: `an_integer_expression_reaches_the_note_on_its_own_bus_and_channel`
- test `crates/macros/src/manifest.rs`: `fields_left_out_take_their_defaults`
- test `crates/midi/tests/controller.rs`: `every_registered_per_note_controller_midi_2_0_defines_has_a_name_and_no_other_does`, `a_registered_per_note_controller_rests_at_the_centre_full_or_0`
- test `crates/midi/tests/decode.rs`: `each_message_is_one_line_in_musicians_numbers`
- test `crates/midi/src/voices/tests.rs`: `a_note_keeps_every_named_per_note_controller_but_the_pitch_and_the_positions`
- test `examples/midi-probe/tests/probe.rs`: `a_note_s_modulation_swings_its_pitch_by_half_a_semitone_at_most`

### D131. A note's attribute through VST3

[Record section](decisions.md#d131-a-notes-attribute-through-vst3)

- `crates/host/src/vst3/component/attribute.rs`: module, `ROOM`, `Edge`, `Edge::start`, `decode`, `encode`, `Attributes`, `Attributes::read`, `Attributes::keep`, `Attributes::get`, `decode_value`
- `crates/host/src/vst3/component/midi.rs`: module, `read_events`, `event_at`, `read_event`, `note_on`, `note_off`
- `crates/host/src/vst3/component/midi_out.rs`: module, `write_events`, `Native`, `native`, `attributed`, `int_expression`
- `crates/host/src/vst3/events.rs`: `INT_EXPRESSION`
- `crates/host/src/vst3/test_host.rs`: `BusEvent::IntExpression`
- test `crates/host/src/vst3/tests/attributes.rs`: module, `a_host_s_attribute_reaches_its_note_on_before_or_after_it_from_the_value_s_low_bits`, `a_note_on_s_attribute_as_a_value_from_0_to_1_reaches_it_as_the_data_of_its_nearest_step`, `a_note_off_s_attribute_or_type_0_as_a_value_is_skipped`, `the_last_attribute_for_a_note_wins_and_type_0_another_type_or_no_id_is_skipped`, `a_tuned_note_on_with_an_attribute_reaches_the_plugin_with_its_tuning_as_its_own_pitch`, `a_note_s_expressions_move_it_from_the_pitch_that_the_host_s_attribute_gives_it`, `a_note_on_and_its_note_off_each_take_their_own_attribute`, `a_note_on_at_velocity_0_ends_its_note_with_the_host_s_note_off_attribute`, `attributes_past_the_256_that_a_block_keeps_are_dropped_and_counted`, `a_note_s_attributes_go_back_out_with_it_and_a_note_on_s_pitch_as_its_tuning`, `a_tuned_note_with_an_attribute_goes_back_out_with_its_tuning_as_an_expression`, `an_attribute_for_a_note_that_the_plugin_made_up_is_lost_and_counted`

### D132. The articulations a plugin plays

[Record section](decisions.md#d132-the-articulations-a-plugin-plays)

- `crates/midi/src/articulation.rs`: module, `Classification`, `Classification::custom`, `Classification::from_attribute_type`, `Classification::attribute_type`, `Articulations`, `Articulations::NONE`, `Articulations::with`, `Articulations::checked_with`, `Articulations::set`, `Articulations::variations`, `Articulations::subclasses`
- `crates/host/src/plugin.rs`: `Plugin::articulations`
- `crates/host/src/engine/mod.rs`: `HostLink::READS_ARTICULATIONS`, `Restart`, `Main`, `Engine`, `read_articulations`, `Engine::with_told`, `Engine::tell_host`, `Engine::tell_lists`
- `crates/host/src/vst3/component.rs`: `Handler`, `Handler::restart`
- `crates/host/src/cabi/instance.rs`: `Callbacks`
- `crates/host/src/au/host.rs`: `Host`
- `crates/host/src/standalone.rs`: `Link`
- `crates/host/src/vst3/component/articulations.rs`: module, `shown`, `table`, `variations`
- `crates/host/src/vst3/component/expression.rs`: `event_channel`, `Component::on_channel`
- `crates/host/src/vst3/test_host.rs`: `RESTART_ARTICULATIONS`, `TestHost::articulation_info`, `TestHost::articulation_table`
- `examples/midi-probe/src/lib.rs`: `STRINGS`, `BRASS`, `Set`, `ProbeParams`, `MidiProbe`
- test `crates/midi/tests/articulation.rs`: module, `a_classification_is_the_attribute_type_that_carries_it`, `articulations_keep_each_subclass_s_variations_in_place_of_the_number_before`, `each_classification_keeps_its_own_subclasses`, `checked_with_returns_none_where_with_panics`, `a_custom_classification_past_6_is_refused`, `a_custom_classification_0_is_refused`, `a_subclass_past_0xf_is_refused`, `more_than_16_variations_are_refused`
- test `crates/host/src/vst3/tests/articulations.rs`: module, `a_plugin_s_articulations_reach_the_host_on_each_channel_of_the_event_bus`, `a_plugin_with_no_articulations_returns_false_on_every_channel`, `a_channel_with_one_articulation_in_one_variation_returns_false`, `a_change_between_no_articulation_and_a_single_one_is_not_told`, `a_call_off_the_event_bus_or_without_room_is_refused`, `a_change_of_articulations_on_any_channel_is_told_once_at_the_next_tick`, `a_latency_and_articulations_that_change_together_are_told_in_one_restart`, `a_plugin_that_takes_no_midi_has_no_articulations_read_or_told`, `a_host_that_reads_inside_the_restart_reads_the_new_articulations`, `a_change_made_with_no_host_linked_is_told_once_one_is`
- test `examples/midi-probe/tests/articulations.rs`: module, `each_switch_of_the_probe_s_set_is_told_to_a_vst3_host`, `a_switch_of_the_probe_s_set_tells_a_c_interface_host_nothing`, `a_vst3_host_reads_the_probe_s_articulations_on_channel_1_alone`

### D133. A plugin's groups as VST3 event buses

[Record section](decisions.md#d133-a-plugins-groups-as-vst3-event-buses)

- `crates/host/src/info.rs`: `PluginInfo::midi_groups`, `check_info`, `check_groups`
- `crates/host/src/info/group_refusals.rs`: module
- `crates/host/src/info/manifest_refusals.rs`: `FieldInNeither`
- `crates/host/src/vst3/mod.rs`: `export_vst3`
- `crates/host/src/cabi/mod.rs`: `export_cabi`
- `crates/host/src/au_export.rs`: `export_au`
- `crates/macros/src/manifest.rs`: `defaults`, `left_out`
- `crates/params/src/host_id.rs`: `RESERVED_HOST_IDS`
- `crates/ump/src/lib.rs`: `EventList::retain`
- `crates/host/src/engine/process.rs`: `Active`, `Active::around`, `Arrivals`, `Arrivals::push`, `on_a_group`, `pieces`, `MidiIn::push_sysex`
- `crates/host/src/engine/automation.rs`: `MAX_SKIPPED_QUEUES`, `Points::walking`, `Points::pass_over_hidden`
- `crates/host/src/engine/mod.rs`: `Played`, `played_room`, `read_articulations`, `Main`, `Engine::articulations`, `Engine::tell_host`
- `crates/host/src/vst3/component.rs`: `Component`, `Buses`, `Buses::carry`, `Component::active`, `Component::event_buses`, `Component::process_block`, `Component::getBusCount`, `Component::getBusInfo`, `Component::activateBus`
- `crates/host/src/vst3/component/controller.rs`: `Component::getParameterCount`, `Component::getParameterInfo`
- `crates/host/src/vst3/component/midi.rs`: module, `CHANNELS`, `LATER_GRIDS`, `proxies`, `Proxy::of`, `Proxy::within`, `Proxy::at`, `GridProxy`, `GridProxy::named`, `GridProxy::at`, `GridProxy::mapped`, `GridProxy::id`, `GridProxy::title`, `Notes`, `Named`, `Place`, `Place::of`, `Notes::start`, `Notes::end`, `Notes::find`, `read_controllers`, `queue_at`, `read_events`, `event_at`, `read_event`, `push_legacy`, `send`, `note_on`, `note_off`, `expression`, `sysex`
- `crates/host/src/vst3/component/midi_out.rs`: module, `Out`, `Out::new`, `Out::clear`, `write_events`, `native`, `expression`
- `crates/host/src/vst3/component/attribute.rs`: `Attributes`, `Attributes::read`, `Attributes::keep`, `Attributes::get`
- `crates/host/src/vst3/component/expression.rs`: `event_channel`, `Component::on_channel`
- `crates/host/src/vst3/component/mapping.rs`: `Component::getMidiControllerAssignment`, `Component::onLiveMidi2ControllerInput`, `Component::midi2_list`, `midi1_list`
- `crates/host/src/vst3/component/pool.rs`: module, `Assignable`, `Assignable::of`, `Slot::word`, `Slot::from_word`, `Sources`, `Sources::of`, `Sources::maps`, `Pool`, `Pool::new`, `Pool::sync`, `Pool::report`, `Pool::bind_reported`
- `crates/host/src/vst3/component/articulations.rs`: module
- `crates/host/src/vst3/test_host.rs`: `TestHost::process_bus_events`, `TestHost::sent_on_buses`, `TestHost::midi_mapping_on`, `TestHost::midi1_buses`, `TestHost::event_buses`, `TestHost::event_bus`, `TestHost::activate_event_bus`, `TestHost::midi2_buses`
- test `crates/host/src/vst3/component/pool/tests.rs`: `a_mapping_on_any_channel_of_a_later_group_binds_only_that_group_s`, `each_mapping_takes_the_groups_that_it_names_among_the_plugin_s`, `a_mapping_on_one_group_ignores_its_controller_on_another_and_lets_that_slot_go`
- test `crates/host/src/vst3/tests/learn.rs`: `a_controller_reported_on_a_later_bus_gets_a_proxy_on_its_group_and_is_learned_there`, `a_mapping_on_any_group_gets_a_proxy_on_each_of_the_plugin_s_groups`, `a_mapping_on_a_group_past_the_plugin_s_gets_no_proxy_and_tells_the_host_nothing`, `the_output_lists_no_controller_and_its_read_frees_no_slot`
- test `crates/host/src/info.rs`: `a_plugin_takes_1_to_16_groups_of_midi`, `no_group_of_midi_is_refused`, `more_than_16_groups_of_midi_are_refused`, `more_than_one_group_without_midi_is_refused`
- test `crates/macros/src/manifest.rs`: `fields_left_out_take_their_defaults`
- test `crates/host/src/engine/process/tests.rs`: `a_packet_on_a_group_past_the_plugin_s_is_dropped_and_a_sysex_counted_once`, `what_a_processor_sends_on_a_group_past_the_plugin_s_is_dropped_and_a_debug_build_says_so`
- test `crates/host/tests/cabi_midi.rs`: `what_arrives_on_a_group_past_the_plugin_s_is_dropped_and_counted`
- test `crates/host/src/vst3/tests/groups.rs`: module, `a_plugin_offers_an_event_bus_for_each_of_its_groups`, `each_bus_s_notes_reach_the_plugin_on_its_own_group`, `an_input_bus_that_the_host_deactivated_is_not_read`, `a_note_s_expression_and_attribute_name_it_on_its_own_bus`, `a_controller_on_a_later_bus_comes_through_its_group_s_own_proxy`, `a_later_group_s_proxy_is_read_and_written_as_the_first_group_s_is`, `each_kind_of_message_on_a_later_bus_reaches_the_plugin_on_its_group`, `each_group_s_proxies_are_listed_after_the_pool`, `the_plugin_s_own_automation_lands_after_every_group_s_proxies`, `each_group_s_messages_go_out_on_its_own_bus_unless_the_host_deactivated_it`, `what_a_later_group_sends_goes_out_with_its_own_notes`, `two_groups_sysex_messages_may_interleave`, `each_group_s_articulations_reach_its_own_bus_and_a_change_is_told`

### D135. MIDI in the dev host

[Record section](decisions.md#d135-midi-in-the-dev-host)

- `crates/standalone/src/dev_host/midi/logged.rs`: module, `Logged`
- `crates/standalone/src/dev_host/midi.rs`: module, `Seen`, `MidiLog`, `MidiLog::count_dropped`, `MidiLog::see`, `Picks`, `Picks::over`, `MidiSettings`, `MidiSettings::read`, `MidiSettings::write`, `DeviceShown`, `DeviceShown::picked`, `DevMidi`, `DevMidi::new`, `DevMidi::none`, `DevMidi::render`, `DevMidi::wire`, `DevMidi::stop`, `DevMidi::tick`, `DevMidi::shown`, `DevMidi::pick`, `DevMidi::rescan`, `DevMidi::settings`, `LOG_ROOM`
- test `crates/standalone/src/dev_host/midi/tests.rs`: `the_settings_read_back_as_they_were_written_and_a_line_they_cant_read_is_skipped`, `the_author_s_choice_of_a_device_wins_over_the_plugin_s_filter`, `a_switch_that_agrees_with_the_plugin_s_filter_is_not_kept_as_a_choice`, `a_device_s_switch_is_picked_when_it_differs_from_the_filter`, `the_kept_switches_come_back_and_a_new_one_is_kept`, `each_message_in_and_out_reaches_the_log_in_frame_order_at_its_frame_s_time`, `a_log_with_no_room_counts_what_it_missed_and_says_so_once`, `a_tick_takes_at_most_the_messages_it_asks_for_and_leaves_the_rest`
- `crates/standalone/src/ring.rs`: module, `Ring`, `Ring::push`, `Ring::pop`
- test `crates/standalone/src/ring/tests.rs`: `entries_come_out_in_the_order_they_went_in`, `a_full_ring_refuses_an_entry_until_one_is_taken`, `entries_pushed_on_one_thread_arrive_whole_and_in_order_on_another`
- `crates/standalone/src/dev_host/describe.rs`: module, `Described`, `describe`
- test `crates/standalone/src/dev_host/describe/tests.rs`: `a_message_is_described_as_the_monitor_shows_it`, `a_key_is_named_with_middle_c_in_octave_4`, `a_program_is_shown_from_1_in_either_protocol`
- `crates/standalone/src/dev_host/hosted.rs`: `Hosted::start`, `Vst3Audio`, `CabiAudio`
- test `crates/standalone/src/dev_host/hosted/tests.rs`: `a_note_goes_through_the_plugin_and_back_out_on_its_channel_at_its_frame_in_each_format`, `a_controller_goes_through_the_plugin_and_back_out_on_its_channel_in_each_format`, `an_rpn_that_a_device_sent_reaches_the_plugin_in_each_format`, `a_sysex_message_goes_through_the_plugin_and_back_out_in_each_format`, `a_message_that_vst3_has_no_event_for_reaches_the_log_s_count`
- `crates/standalone/src/dev_host/audio.rs`: `Audio::midi`, `Audio::tick_midi`, `Audio::pick_midi`, `Audio::rescan_midi`
- `crates/standalone/src/dev_host/mod.rs`: `DevHost::keep_midi`
- `crates/standalone/src/dev_host/message.rs`: `Message::MidiDevice`, `Message::Rescan`, `device`
- test `crates/standalone/src/dev_host/message/tests.rs`: `the_midi_tab_s_switches_and_rescan_are_read`, `the_midi_tab_and_each_midi_message_reach_the_page`
- `crates/standalone/src/dev_host/activity.rs`: `Activity::midi`, `What::Midi`
- test `crates/standalone/src/dev_host/activity/tests.rs`: `a_midi_message_is_stamped_when_it_played_but_never_before_the_entry_before_it`
- `crates/standalone/src/dev_host/settings.html`: `buildMidi`, `showMidi`, `showDevices`, `deviceStatus`
- `crates/standalone/src/block.rs`: `Render::starts_at`
- `crates/standalone/src/midi.rs`: `Listed`, `Midi::listed`, `Midi::rescan`, `Midi::refilter`, `Midi::take_lines`, `Said::failure`
- `crates/standalone/src/session.rs`: `Session::midi`, `Session::set_midi`
- test `crates/standalone/src/session/tests.rs`: `the_dev_hosts_midi_settings_are_kept`
- `crates/midi-devices/src/devices.rs`: `Devices::rescan`
- `crates/host/src/vst3/test_host.rs`: `AudioSide::process_midi`, `Blocks::process_midi`, `Events::lend_copies`, `Changes::new`, `Pool`, `QUEUES`, `POINTS`, `EVENTS`
- `crates/host/src/vst3/component.rs`: `Buses::of`
- `crates/host/src/vst3/test_host/midi.rs`: module, `HostMidi`, `HostMidi::new`, `HostMidi::read`, `HostMidi::events`, `HostMidi::queues`, `HostMidi::read_sent`, `HostMidi::registered_controller`
- test `crates/host/src/vst3/test_host/midi/tests.rs`: `midi_1_notes_reach_the_plugin_divided_by_127_and_a_note_on_at_velocity_0_ends_the_note`, `a_midi_2_note_keeps_its_velocity_and_tuning_and_velocity_0_sounds_at_the_lowest_step`, `a_note_that_a_device_sent_as_midi_1_reaches_the_plugin_as_a_midi_1_host_sends_it`, `controllers_pressure_and_the_bend_move_their_proxies_at_their_frames`, `an_rpn_and_an_nrpn_reach_the_proxies_of_the_four_controllers_that_carry_them`, `a_program_change_is_a_legacy_controller_event_and_its_bank_moves_the_bank_proxies`, `what_vst3_has_no_event_for_is_counted_and_a_clock_or_a_utility_message_is_not`, `a_sysex_message_joined_from_its_packets_is_one_data_event_with_its_bytes`, `a_sysex_message_as_long_as_the_engine_takes_reaches_the_plugin_and_a_longer_one_is_counted`, `events_and_points_go_in_frame_order_and_those_at_one_frame_keep_their_order`, `the_settings_changes_go_first_at_the_block_s_start`, `points_and_queues_past_the_room_are_dropped_and_counted`, `a_block_has_room_for_as_many_events_as_the_engine_takes`, `an_attribute_of_a_note_with_no_host_id_is_counted_and_its_note_still_plays`, `an_attribute_of_a_note_with_a_host_id_follows_its_note_on_and_leads_its_note_off`, `a_registered_controller_that_the_plugin_ties_moves_its_parameter_with_all_32_bits`, `a_registered_controller_sent_as_midi_1_or_not_tied_goes_through_the_proxies`
- test `crates/host/src/vst3/tests/groups.rs`: `an_audio_side_reads_what_a_later_group_sends_back_on_its_group`
- test `crates/host/src/vst3/tests/midi_out.rs`: `a_note_s_tuning_goes_through_the_plugin_and_back_through_an_audio_side`, `the_system_messages_that_a_plugin_sends_come_back_through_an_audio_side`, `a_sysex_goes_through_the_plugin_and_back_whole_through_an_audio_side`
- `crates/host/src/engine/process.rs`: `Arrivals`, `Arrivals::packets`, `Arrivals::dropped`
- `crates/host/src/cabi/test_host.rs`: `AudioSide::process_midi`
- `crates/standalone/src/gate.rs`: `DevHost::start_with_midi`
- test `crates/standalone/tests/alloc_gate.rs`: `the_dev_hosts_callback_with_midi_in_and_out_does_not_allocate`

### D137. Notes tracked apart from voices

[Record section](decisions.md#d137-notes-tracked-apart-from-voices)

- `crates/midi/src/voices/tracker.rs`: module, `NoteTracker`, `NoteTracker::handle`, `NoteTracker::start`, `NoteTracker::end`, `NoteTracker::held`, `Held`, `NoteTracker::notes`, `NoteTracker::get`, `NoteTracker::retain`, `NoteTracker::dampers`, `NoteTracker::reset`
- `crates/midi/src/voices/tracker/event.rs`: module, `NoteEvent`, `TrackedNote`, `TrackedNote::expression`, `TrackedId`, `TrackedId::index`
- `crates/midi/src/voices/tracker/note.rs`: module, `Sounding::key_up`, `Sounding::release`, `Shared`
- `crates/midi/src/voices/tracker/channel.rs`: `NoteTracker::all_sound_off`, `NoteTracker::all_notes_off`
- `crates/midi/src/voices/poly.rs`: `Poly`, `Poly::handle`, `Poly::render`, `Poly::tracker`
- test `crates/midi/src/voices/poly.rs`: `a_voice_that_rings_on_after_its_release_keeps_the_plugin_awake`
- test `crates/midi/tests/tracker.rs`: module, `the_events_alone_tell_which_notes_are_held`, `a_key_comes_up_under_a_pedal_and_its_note_is_released_when_the_pedal_does`, `all_notes_off_brings_each_key_up_and_releases_the_notes_that_no_pedal_holds`, `a_full_tracker_cuts_a_released_note_then_a_pedal_held_one_then_the_oldest`, `a_key_struck_again_in_a_full_tracker_cuts_the_note_that_it_releases`, `a_mono_synth_goes_back_to_the_newest_note_held_or_to_the_lowest`, `the_notes_held_come_oldest_first_and_newest_first_from_the_back`, `notes_that_a_host_names_the_same_have_ids_of_their_own`, `an_id_never_finds_the_note_that_took_its_place`, `a_released_note_follows_its_controllers_until_the_plugin_drops_it`, `all_sound_off_cuts_the_channel_s_notes_held_and_released`, `a_reset_drops_every_note_and_keeps_what_a_sender_sets_once`, `the_sustain_pedal_furthest_down_on_any_channel_lifts_every_key_s_damper`, `a_key_s_damper_is_off_its_string_while_the_key_is_down`, `a_key_with_two_notes_keeps_its_damper_off_until_both_keys_come_up`, `the_sostenuto_pedal_keeps_off_the_dampers_of_the_keys_that_it_holds`, `a_zone_change_drops_the_dampers_that_a_master_s_sostenuto_pedal_held`
- test `crates/midi/tests/alloc_gate.rs`: `tracking_notes_does_not_allocate`

### D146. The MIDI-CI crate

[Record section](decisions.md#d146-the-midi-ci-crate)

- `crates/ci/src/lib.rs`: module
- `crates/ci/Cargo.toml`: `[features]`, `[dependencies]`
- `.github/workflows/ci.yml`: `core-alone:`
- `crates/ci/src/conformance.rs`: module, `run`, `Port`, `Loopback`, `Framing`, `Results`, `Check`, `Outcome`
- `crates/ci/src/conformance/management.rs`: module, `Suite::invalidate`, `Suite::announced`
- `crates/ci/src/conformance/profiles.rs`: module
- `crates/ci/src/initiator.rs`: module, `Initiator`, `Discovered`, `Initiator::receive`
- `crates/ci/src/message.rs`: `Message`, `Body`, `Header`, `Discovery`, `ReadError`, `WriteError`, `VERSION`
- `crates/ci/src/profile.rs`: `ProfileId`, `ProfileIds`, `ProfileId::same_profile`, `level`
- `crates/ci/src/profiles.rs`: module, `CHANNELS`, `Channels`, `DataError`, `Fields`, `to_array`, `fill`
- `crates/ci/src/profiles/piano.rs`: module, `ID`, `DETAILS`, `Parts`, `Features`, `Sender`, `Receiver`, `Details`, `Count`, `Count::received`, `Points`, `Points::iter`, `Prefer`, `Command`, `Curve`
- `crates/ci/src/profiles/orchestral.rs`: module, `ID`, `DETAILS`, `CUSTOM`, `Features`, `Details`, `Custom`
- `crates/ci/src/profiles/drum_map.rs`: module, `ID`, `DETAILS`, `EXCLUSIVE`, `NAMES`, `PANS`, `Features`, `Sounds`, `Details`
- `crates/ci/src/profiles/mpe.rs`: module, `ID`, `DETAILS`, `Features`, `Support`, `Details`, `Response`
- `crates/ci/src/profiles/drawbar_organ.rs`: module, `ID`, `LEVEL_EXTENDED`, `DETAILS`, `Features`, `Details`
- `crates/ci/src/profiles/cc_map.rs`: module, `ID`, `Reset`, `RESET`
- `crates/ci/src/profiles/rotary_speaker.rs`: module, `ID`
- `crates/ci/src/profiles/gm2.rs`: module, `ID`
- `crates/ci/src/profiles/gm2_channel.rs`: module, `ID`
- `crates/ci/src/read.rs`: module, `Message::read`
- `crates/ci/src/responder.rs`: module, `Responder`, `Responder::receive`, `Responder::tick`, `Responder::announce`
- `crates/ci/src/responder/device.rs`: module, `Device`, `Offer`, `ProfileChange`, `Config`, `ConfigError`
- `crates/ci/src/responder/profiles.rs`: module, `Responder::set_profile`, `Responder::report_changes`
- `crates/ci/src/rules.rs`: module, `Message::check_rules`, `RuleError`
- `crates/ci/src/write.rs`: module, `Message::write`, `Message::write_to`, `Message::wire_len`
- `crates/ci/src/process.rs`: module, `ReportKinds`, `ReportKinds::union`, `ReportKinds::intersection`, `ReportRequest`, `ReportRequest::new`, `ReportRequest::is_full`, `ReportRequest::is_empty`, `ReportRequest::begin`, `ReportRequest::end`, `ReportRequest::nak`, `ReportRequest::covers`, `ReportRequest::covers_group`, `report`
- `crates/ci/src/responder/process.rs`: module, `Responder::process_capabilities`, `Responder::report_inquiry`
- `crates/ci/src/responder/device.rs`: `Config::report`, `Config::channels`, `Device::report`
- `crates/ci/src/conformance/process.rs`: module, `Suite::process_inquiry`
- test `crates/ci/tests/alloc_gate.rs`: `reading_and_writing_every_message_does_not_allocate`, `reading_and_writing_each_profile_s_data_does_not_allocate`
- test `crates/ci/tests/conformance.rs`: module, `the_responder_passes_every_check_and_its_profiles_end_as_they_were`, `the_responder_passes_on_a_port_that_echoes`, `the_responder_passes_on_a_port_shared_with_another_device`, `a_device_that_breaks_one_rule_fails_or_warns_on_that_rule_alone`, `a_device_without_profile_configuration_or_process_inquiry_skips_their_checks`, `the_suite_s_own_discovery_never_counts_as_the_device_s`
- test `crates/ci/tests/process.rs`: module, `a_device_that_reports_announces_process_inquiry_and_its_capabilities`, `a_device_that_reports_nothing_announces_no_process_inquiry_and_refuses_it`, `a_report_at_a_channel_that_the_device_does_not_use_gets_nak_0x03`, `a_reserved_message_data_control_gets_nak_0x00`, `the_reply_announces_what_was_asked_for_and_is_reported_and_system_messages_only_at_the_block`, `a_report_of_no_data_or_no_kind_is_empty_and_gets_one_reply_and_one_end_from_its_address`, `every_report_goes_to_the_device_in_the_order_asked`, `a_discovery_from_the_responder_s_own_muid_after_a_report_invalidates_the_muid`, `process_inquiry_s_messages_and_a_report_s_nak_are_laid_out_as_midi_ci_s_tables`, `a_report_of_data_goes_to_the_device_with_what_it_covers`, `a_device_that_cannot_send_a_report_makes_the_responder_send_nak_0x40`
- test `crates/ci/tests/initiator.rs`: module, `the_initiator_finds_a_responder_and_asks_it_about_profiles`, `two_devices_that_reply_with_one_muid_get_an_invalidate_muid`, `a_device_s_discovery_after_an_invalidate_muid_lists_nothing_and_gets_no_reply`
- test `crates/ci/tests/messages.rs`: module, `every_message_round_trips_at_version_2`, `every_message_round_trips_at_version_1_without_version_2_s_fields`, `a_later_minor_version_is_read_and_its_extra_bytes_are_ignored`, `a_sub_id_that_midi_ci_does_not_define_reads_as_unknown`, `a_reserved_version_bit_is_refused_with_the_header`, `every_message_cut_short_anywhere_is_malformed`, `a_message_that_cannot_be_written_is_refused_and_writes_nothing`
- test `crates/ci/tests/properties.rs`: module, `a_message_read_from_any_bytes_writes_back_and_reads_the_same`, `a_message_of_any_fields_reads_back_as_its_version_carries_it`
- test `crates/ci/tests/responder.rs`: module, `a_profile_inquiry_at_the_function_block_gets_channels_then_groups_then_the_block`, `set_profile_on_and_off_change_the_device_and_report_it_to_every_device`, `a_disabled_report_counts_the_channels_that_were_turned_off`, `a_profile_that_replaces_another_is_reported_after_the_other_is_reported_off`, `a_profile_that_stays_on_with_another_channel_count_is_reported_with_the_new_count`, `a_change_that_the_device_makes_is_reported_at_the_next_tick`, `an_added_or_removed_profile_is_reported_as_such_only_after_a_profile_inquiry`, `a_reply_larger_than_the_initiator_takes_becomes_a_nak_at_the_exact_size`, `a_configuration_that_midi_ci_does_not_allow_is_refused`, `details_target_0_with_a_count_past_14_bits_becomes_a_nak`
- test `crates/ci/tests/rules.rs`: module, `every_shared_message_follows_the_rules`
- test `crates/ci/tests/profiles/main.rs`: module
- test `crates/ci/tests/profiles/channels.rs`: `the_reply_to_target_0x00_reads_as_the_common_rules_lay_it_out`, `a_count_past_14_bits_is_refused_and_a_short_reply_does_not_read`
- test `crates/ci/tests/profiles/piano.rs`: `a_tone_generator_s_reply_reads_as_table_23_and_writes_back`, `each_feature_is_the_bit_of_table_23_for_a_sender_and_a_receiver`, `the_sizes_of_table_8_write_as_its_14_bit_values`, `reserved_bits_are_kept_and_bytes_after_the_reply_are_ignored`, `each_field_past_its_width_is_refused_and_each_full_width_is_kept`, `a_set_of_9_points_reads_as_table_19_from_a_message_of_table_18`, `three_curves_shape_the_keyboard_as_the_example_on_page_44_does`, `a_get_with_a_reserved_count_reads_and_writes_back`, `a_point_s_velocity_is_seven_bits_seven_bits_and_two_as_figure_12_shows`, `every_16th_of_129_points_is_one_of_9_as_the_example_on_page_43_reads_them`, `a_reserved_bit_of_a_point_is_kept_and_its_velocity_ignores_it`, `points_iterate_on_the_data_alone`, `a_reserved_command_or_count_and_a_short_curve_do_not_read`, `a_curve_that_cannot_be_written_writes_nothing`
- test `crates/ci/tests/profiles/orchestral.rs`: `the_id_and_targets_are_the_profile_s_table_4_and_section_10`, `a_reply_to_target_0x01_reads_as_tables_21_to_23_and_writes_back`, `each_feature_is_its_bit_of_table_21_and_the_second_byte_holds_bits_7_to_13`, `a_reply_to_target_0x40_reads_as_tables_24_and_25_and_writes_back`, `a_count_past_16_is_kept_and_one_past_127_is_refused`, `a_longer_reply_of_a_later_revision_reads_its_first_130_bytes`
- test `crates/ci/tests/profiles/drum_map.rs`: `the_id_and_target_are_the_profile_s_table_4_and_table_9`, `the_ten_bytes_of_table_11_read_and_write_back`, `the_reserved_bits_are_kept_and_notes_outside_the_map_have_no_sound`, `a_reply_of_11_or_20_bytes_as_table_10_gives_them_reads_the_same`, `each_note_is_the_bit_that_table_5_gives_it`, `the_tables_name_each_note_and_its_set`
- test `crates/ci/tests/profiles/mpe.rs`: `the_id_and_target_are_the_profile_s_table_4_and_table_6`, `the_features_reply_reads_as_tables_7_and_8_and_writes_back`, `the_channel_response_reads_as_table_5_and_writes_back`, `appendix_a_negotiates_the_channels_with_target_0x00`, `reserved_values_are_kept_and_a_short_reply_does_not_read`
- test `crates/ci/tests/profiles/drawbar_organ.rs`: `the_id_levels_and_target_are_the_profile_s_table_4_and_section_4_2`, `the_features_reply_reads_as_table_5_and_writes_back`, `reserved_bits_and_a_later_revision_s_bytes_are_kept_or_ignored`
- test `crates/ci/tests/profiles/ids.rs`: `each_id_is_its_profile_s_table_of_five_bytes`, `the_nine_ids_name_nine_profiles_each_at_level_1`, `general_midi_2_is_listed_at_the_function_block_with_device_id_0x7f`
- test `crates/ci/tests/profiles/cc_map.rs`: `the_reset_values_are_appendix_a_s_last_column`, `the_appendix_sets_26_values_keeps_35_and_leaves_67_to_the_device`
- `fuzz/fuzz_targets/ci_messages.rs`: `profiles`

### D147. The profiles a plugin offers

[Record section](decisions.md#d147-the-profiles-a-plugin-offers)

- `crates/host/src/plugin.rs`: `Plugin::profiles`, `Plugin::set_profile`, `Plugin::profile_details`, `Plugin::profile_data`, `Processor::profile`
- `crates/host/src/engine/midi_ci.rs`: `CiMain`, `CiMain::new`, `CiMain::tick`, `CiMain::built`, `CiQueues::start`, `property_exchange`
- `crates/host/src/engine/midi_ci/changes.rs`: module, `Kind`, `keep_first`, `settle`, `pass_changes`, `encode`, `is_after`
- `crates/host/src/engine/midi_ci/told.rs`: module, `Told`, `Told::pass`, `Told::read`, `Told::pass_until`, `Passed`, `Passed::drain`, `Request::channels`, `names`
- `crates/host/src/engine/midi_ci/take.rs`: `Found`, `SHORT`, `keep`
- `crates/host/src/engine/process.rs`: `pieces`, `Active::new`
- `crates/host/src/engine/mod.rs`: `Engine::tick_ci`, `Engine::activate`
- `examples/midi-probe/src/lib.rs`: `MidiProbe`
- test `crates/host/src/engine/midi_ci/tests.rs`: `the_first_offer_at_each_place_is_kept_and_one_off_the_wire_is_removed`, `a_profile_turned_on_or_off_recounted_while_on_or_removed_while_on_is_passed`, `a_profile_that_stays_off_is_listed_or_gone_and_reaches_no_processor`, `the_take_keeps_a_short_message_whole_at_its_last_packet_s_frame`, `the_take_keeps_no_message_that_is_longer_lost_a_packet_or_finds_no_room`, `the_take_keeps_no_other_short_message_nor_packets_that_no_start_began`, `the_tick_sends_the_offer_at_each_passed_place_as_it_stands_and_keeps_one_that_doesn_t_fit`, `a_change_that_doesn_t_fit_the_queue_is_passed_at_the_next_tick`, `a_tick_inside_a_block_passes_a_granted_request_once_and_undoes_a_refused_one`, `the_take_keeps_no_message_shorter_than_four_bytes_after_a_set_profile`, `a_place_that_settle_sent_isn_t_undone_when_the_tick_s_own_copy_doesn_t_fit`
- test `crates/host/src/engine/midi_ci/told/tests.rs`: module
- test `crates/host/src/engine/midi_ci/tests/protocol.rs`: module
- test `crates/host/src/engine/midi_ci/loom_models.rs`: module
- test `crates/host/tests/midi_ci.rs`: module, `the_processor_receives_each_change_before_process_and_the_replies_leave_a_plugin_that_sends_no_midi`, `a_change_of_channels_and_a_removed_profile_reach_the_processor`, `details_and_profile_specific_data_reach_the_plugin`, `a_panic_in_a_profile_method_is_a_fault_and_the_host_is_still_told_what_the_tick_did`, `two_offers_at_one_place_reach_the_processor_as_the_first`
- test `crates/host/tests/alloc_gate.rs`: `midi_ci_through_the_c_interface_and_the_tick_that_replies_do_not_allocate`
- test `crates/host/tests/profile_at_frame.rs`: module
- test `crates/host/tests/profile_at_frame_settles.rs`: module
- test `crates/host/tests/profile_at_frame_activation.rs`: module
- test `crates/host/tests/standalone_midi_ci.rs`: `a_set_profile_on_from_one_port_reaches_the_processor_at_its_frame`, `a_drum_map_s_changed_details_go_to_each_initiator_s_own_port`
- `crates/ci/src/responder.rs`: `Responder::tick`, `Responder::emit_if_it_fits`
- `crates/ci/src/responder/peers.rs`: `DETAILS_VERSION`, `Peers::with_details`
- `crates/ci/src/responder/profiles.rs`: module, `ReadDetails`, `notification_target`, `Responder::report_details`, `Responder::details_changed`, `Responder::notify_details`
- `crates/ci/src/responder/device.rs`: `Device::details`, `Offer::same_place_at_any_level`
- test `crates/ci/tests/responder_details.rs`: module
- test `crates/ci/tests/alloc_gate.rs`: `ticks_that_read_a_drum_map_s_details_do_not_allocate_while_nothing_changes`
- test `crates/host/tests/midi_ci_details.rs`: module
- test `examples/midi-probe/tests/midi_ci.rs`: `an_initiator_finds_the_probe_and_turns_its_profile_off_and_on`

### D148. The dev host as a MIDI-CI initiator

[Record section](decisions.md#d148-the-dev-host-as-a-midi-ci-initiator)

- `crates/standalone/src/dev_host/ci.rs`: module, `MidiCi`, `MidiCi::request`, `MidiCi::tick`, `MidiCi::before_tick`, `MidiCi::after_tick`, `MidiCi::read`, `MidiCi::json`, `MidiCi::end_suite`, `CiRequest`, `SuitePort`, `FromSuite`
- `crates/standalone/src/dev_host/midi.rs`: `Injection`, `DevMidi::injection`
- `crates/standalone/src/dev_host/midi/logged.rs`: `Logged`
- `crates/standalone/src/keyboard.rs`: `first_group_sysex`
- `crates/standalone/src/dev_host/hosted.rs`: `Hosted::replies_in_band`, `Hosted::start`
- `crates/standalone/src/ring.rs`: `Ring::push_whole`, `Ring::waiting`
- `crates/standalone/src/dev_host/mod.rs`: `DevHost::tick`
- `crates/standalone/src/dev_host/message.rs`: `Message::Ci`, `ci_request`
- `crates/standalone/src/dev_host/settings.html`: `showCi`, `ciButtons`, `ci-report`
- `crates/standalone/tests/fixtures/midi_ci_tab.json`: module
- test `crates/standalone/src/dev_host/ci/tests.rs`: module, `discover_finds_the_plugin_lists_its_profiles_and_reads_their_channels`, `a_second_request_while_one_is_under_way_is_ignored`, `the_tab_logs_the_discovery_that_the_plugin_sends_when_it_starts`, `a_request_before_discover_gets_a_note_to_discover_first`, `a_profile_turned_on_and_off_shows_as_the_plugin_reports_it`, `a_profile_that_the_plugin_turns_on_itself_shows_from_its_report`, `a_full_inquiry_drops_a_profile_at_a_place_that_no_longer_replies`, `details_at_target_0_show_the_channels_in_use_and_the_most`, `details_at_target_0_that_are_not_four_bytes_long_leave_the_counts_as_they_were`, `the_suite_passes_the_plugin_and_the_tab_finds_it_again_afterwards`, `the_tab_reaches_the_plugin_under_the_muid_that_it_found_last`, `the_tab_takes_no_request_while_the_suite_runs`, `an_exchange_with_no_block_waits_for_one_and_notes_it`, `the_suite_stops_when_no_block_plays_and_a_new_run_reads_only_its_own_replies`, `a_reply_to_an_exchange_that_ran_out_of_time_reaches_no_later_one`, `an_exchange_counts_only_the_replies_to_the_muid_that_sent_it`, `an_exchange_waits_for_the_block_that_took_its_message_and_two_after_its_tick`, `an_idle_tab_shows_why_and_sends_nothing`, `the_page_s_fixture_has_the_tab_s_shape_and_posts_what_the_tab_reads`, `an_exchange_with_no_reply_says_so`, `a_suite_whose_thread_ends_without_results_says_so`, `a_suite_s_message_that_waits_when_the_suite_ends_is_not_sent`, `a_suite_s_message_too_long_for_the_queue_is_dropped_and_gets_no_reply`, `a_message_waits_while_the_queue_has_no_room_and_one_exchange_runs_at_a_time`, `quiet_ticks_leave_the_page_s_version_as_it_was`, `a_plugin_that_fills_its_midi_out_still_gets_its_replies_to_the_tab`, `a_request_made_long_after_the_blocks_stopped_is_still_noted_as_waiting`, `a_suite_started_long_after_the_blocks_stopped_still_stops`
- test `crates/standalone/src/dev_host/midi/tests.rs`: `the_midi_ci_tab_s_packets_go_in_first_at_frame_0_and_each_block_counts`, `a_message_too_long_for_the_tab_s_queue_does_not_go_in`, `the_plugin_s_midi_ci_goes_to_the_tab_and_its_other_midi_to_the_devices`, `the_tab_s_packets_wait_while_a_device_s_sysex_is_under_way_or_the_block_is_full`
- test `crates/standalone/src/ring/tests.rs`: `a_whole_push_adds_every_entry_or_none`
- test `crates/standalone/src/dev_host/message/tests.rs`: `the_midi_ci_tab_s_requests_are_read`, `the_page_s_fixture_holds_every_field_of_an_update`
- test `page/test/devHostMidiCi.test.ts`: module
- test `crates/host/tests/midi_ci.rs`: `a_processor_sends_no_more_than_its_own_room_beside_the_replies`, `a_sysex_that_passes_the_processor_s_own_room_goes_out_whole_or_not_at_all`
- test `crates/host/src/engine/process/tests.rs`: `the_room_s_cut_leaves_out_a_sysex_that_it_would_open_and_never_a_reply`
- `crates/standalone/src/dev_host/ci/property.rs`: module, `Properties`, `Properties::found`, `Properties::get`, `Properties::subscribe`, `Properties::follow`, `Properties::header`, `Properties::keep_links`, `describe_message`, `more_follow`
- `crates/standalone/src/dev_host/settings.html`: `showCiResources`
- test `crates/standalone/src/dev_host/ci/tests/property.rs`: module, `discover_lists_the_plugin_s_resources`, `a_get_shows_the_resource_s_data_or_why_it_has_none`, `a_subscription_follows_the_plugin_s_change_until_a_second_press_ends_it`, `an_exchange_lasts_until_the_last_chunk_of_its_reply`, `the_suite_s_checks_of_property_exchange_pass_the_plugin`, `program_list_takes_the_res_id_that_channel_list_s_link_names`

### D157. Property Exchange

[Record section](decisions.md#d157-property-exchange)

- `crates/ci/src/property.rs`: module, `Chunks`, `ChunkError`, `CHUNK_OVERHEAD`, `details`
- `crates/ci/src/property/mcoded7.rs`: module, `encode`, `decode`, `encoded_len`, `DecodeError`
- `crates/ci/src/property/status.rs`: module, `is_defined`, `is_success`
- `crates/ci/src/property/header.rs`: module, `Header`, `Header::read`, `Header::write`, `Command`, `HeaderError`, `write_string`, `write_json`
- `crates/ci/src/property/data.rs`: module, `Encoding`, `Encoding::encode`, `Encoding::decode`, `DataError`
- `crates/ci/src/property/assembly.rs`: module, `Assembly`, `Step`, `step`
- `crates/ci/src/responder/property.rs`: module, `PropertyExchange`, `PropertyExchange::max_data`, `Responder::set_time`, `Responder::property`, `Responder::property_tick`, `Responder::get_data`, `Responder::answered`, `Responder::refused`, `Responder::wait_longer`, `Responder::send_property`, `State::forget`, `State::forget_all`, `State::mark`, `Resource`, `program_collection`
- `crates/ci/src/responder/property/resources.rs`: module, `resource_list`, `device_info`, `channel_list`, `profile_entry`, `mode_one`, `add_links`, `program_list`, `page`, `PROGRAMS`
- `crates/ci/src/responder/property/programs.rs`: module, `UNNAMED`, `BankPc`, `BankPc::new`, `BankPc::from_place`, `BankPc::to_array`, `Strings`, `ProgramEntry`, `ProgramEntry::categories`, `ProgramEntry::tags`, `ProgramEntry::write`, `ProgramBuilder`, `ProgramBuilder::category`, `ProgramBuilder::tag`, `Programs`, `Programs::push`, `Programs::set_current`, `Programs::current`, `Programs::place_of`, `Programs::clear`, `Programs::copy_from`
- `crates/ci/src/responder/device.rs`: `Device::programs`, `Device::controllers`
- `crates/ci/src/responder/property/controllers.rs`: module, `UNNAMED`, `MAX_PATH`, `ControllerMessage`, `ControllerMessage::ctrl_type`, `ControllerMessage::ctrl_index`, `ControllerMessage::map_id`, `TypeHint`, `Usage`, `ControllerEntry`, `ControllerEntry::labels`, `ControllerEntry::applies_on`, `ControllerEntry::write`, `ControllerEntry::copy_from`, `ControllerEntry::push_label`, `ControllerBuilder`, `ControllerBuilder::steps`, `ControllerBuilder::min_max`, `ControllerBuilder::param_path`, `ControllerBuilder::only_on`, `ControllerBuilder::label`, `Controllers`, `Controllers::push`, `Controllers::edit`, `Controllers::retain`, `Controllers::place_of`, `Controllers::copy_from`, `step_value`
- `crates/ci/src/responder/property/controller_lists.rs`: module, `CONTROLLERS`, `resource_entries`, `link`, `listed`, `collection`, `channel_controllers`, `all_controllers`, `ctrl_map`, `served`, `same_use`, `entry`
- `crates/ci/src/conformance.rs`: `Framing`
- `crates/ci/src/responder/property/set.rs`: module, `Responder::set`, `Responder::take_inbound`, `Responder::expire_sets`, `set_refusal`
- `crates/ci/src/responder/property/subscriptions.rs`: module, `Subscription::resource`, `Responder::start_subscription`, `Responder::end_subscription`, `Responder::keep_lists`, `Responder::follow_lists`, `Responder::end_or_mark`, `Responder::notify_subscribers`, `Responder::end_sent`, `Responder::expire_sent`, `Responder::drop_subscription`
- `crates/ci/src/initiator/property.rs`: module, `Initiator::get`, `Initiator::set`, `Initiator::subscribe`, `Initiator::end_subscription`, `Initiator::set_time`, `Initiator::tick`, `Initiator::property_events`, `PropertyEvent`, `PropertyReply`, `PropertyFailure`, `PropertyError`, `PropertyRequest`
- `crates/ci/src/initiator/property/receive.rs`: module, `Initiator::replied`, `Initiator::updated`, `Initiator::answer`, `reply_event`
- `crates/ci/src/conformance/property.rs`: module, `Suite::properties`, `Suite::at_the_least`, `Suite::channel_list`, `Suite::subscription`, `requires_res_id`
- `crates/ci/src/conformance/property/ask.rs`: module, `Suite::ask_with`, `Suite::answer_subscriptions`, `header_rules`
- `crates/ci/src/conformance/property/schema.rs`: module, `resource_list`, `device_info`, `channel_list`, `program_list`, `PROGRAM_LIST`, `CONTROLLER`, `CTRL_MAP`, `controller`, `ctrl_map_list`, `require_id`, `restated`, `Stated`, `defaults`, `DEFINED`
- `crates/ci/src/conformance/property/controllers.rs`: module, `Suite::controller_lists`, `Suite::check_maps`, `entries_outcome`, `check_entries`, `index_problem`, `pointer_problem`
- `crates/ci/src/conformance/property/programs.rs`: module, `DEFAULTS`, `Suite::program_list`, `Suite::check_list`, `Suite::check_pages`, `links_to`, `reached`, `pages`
- `crates/host/src/engine/midi_ci.rs`: `property_exchange`, `MAX_DATA`, `takes_part_in_midi_ci`, `CiMain::tick`
- `crates/host/src/plugin.rs`: `Plugin::programs`, `Plugin::select_program`, `Plugin::CONTROLLERS`, `Plugin::controllers`
- `crates/host/src/controllers.rs`: module, `ListedController`, `ListedController::with_default`, `ListedController::with_steps`, `ListedController::with_labels`, `ListedController::add_to`, `check_controllers`, `overlap`, `declared`, `limit_claimed`, `claimant`, `rest`, `Pointer`, `bits`
- `crates/host/src/controllers/claims.rs`: module, `registered`, `note_controller`, `reached`
- test `crates/host/src/controllers/tests.rs`: module, `a_claimed_controller_applies_where_its_profile_is_on_and_others_everywhere`, `a_stepped_controller_rests_at_the_step_whose_share_holds_its_default`, `a_path_escapes_as_a_json_pointer_and_is_left_out_past_256_bytes`, `each_overlap_of_two_controllers_is_refused`
- `crates/host/src/engine/midi_ci/device.rs`: module, `PluginDevice`, `PluginDevice::controllers`
- `crates/host/src/presets.rs`: `MidiProgram`
- `crates/host/src/engine/presets.rs`: `Engine::request_programs`, `Engine::select_requested`
- `crates/host/src/presets/mark.rs`: `Marks::current_factory`
- `crates/host/src/engine/midi_ci/outbox.rs`: module, `Outbox`, `Outbox::send`, `Outbox::flush`, `Outbox::destination`, `Outbox::heard`, `chunked`
- test `crates/ci/tests/property_exchange.rs`: module, `each_resource_comes_whole_through_chunks_at_the_least_and_a_large_largest_sysex`, `a_reply_that_ends_early_or_out_of_order_fails`, `a_set_s_chunk_out_of_order_gets_nak_0x21_and_ends_the_set`, `the_responder_takes_its_requests_at_once_and_refuses_one_more_with_status_343`, `the_initiator_never_has_more_requests_under_way_than_the_device_takes`, `zlib_with_mcoded7_carries_a_get_and_the_initiator_caps_what_it_inflates`, `a_set_that_stops_ends_after_three_seconds_unless_the_initiator_asks_for_longer`, `a_request_without_a_reply_ends_after_three_seconds_and_the_device_hears`, `a_subscription_to_channel_list_follows_a_profile_turned_off_until_it_ends`, `an_invalidate_muid_of_either_side_ends_subscriptions_and_sets_under_way`
- test `crates/ci/tests/property_data.rs`: module, `chunks_fit_the_largest_sysex_to_the_byte`, `mcoded7_round_trips_any_bytes`, `decoding_refuses_what_isn_t_its_encoding_and_data_past_the_cap`, `a_header_escapes_what_isn_t_7_bit_ascii_and_reads_back_as_itself`
- test `crates/ci/tests/property_resources.rs`: module, `resource_list_lists_exactly_what_the_responder_serves`, `device_info_carries_the_identity_the_names_and_the_serial_number`, `channel_list_has_an_entry_for_each_profile_that_is_on_at_a_channel`, `a_set_of_a_resource_that_can_only_be_read_gets_status_405`
- test `crates/ci/tests/property_programs.rs`: module, `program_list_lists_each_program_and_resource_list_lists_it`, `a_device_without_programs_serves_no_program_list`, `program_list_pages_by_offset_and_limit_and_counts_the_whole_list`, `a_request_of_program_list_without_its_res_id_or_with_another_is_refused`, `channel_list_names_the_current_program_and_links_to_the_list_at_channel_1`, `an_empty_title_category_or_tag_is_never_served`, `programs_keep_their_strings_and_compare_by_what_they_list`, `bank_pc_numbers_places_across_banks_and_programs_find_one_by_it`
- test `crates/ci/tests/property_controllers.rs`: module, `resource_list_lists_the_controller_lists_while_the_device_has_controllers`, `ch_ctrl_list_lists_each_controller_by_priority`, `all_ctrl_list_lists_each_controller_on_every_channel`, `ctrl_map_list_lists_a_controller_s_labels_by_its_ctrl_map_id`, `all_ctrl_list_lists_16_channels_for_each_group_or_the_channels_that_the_device_uses`, `a_controller_that_applies_on_some_channels_is_listed_on_those_alone`, `the_lists_serve_a_message_once_for_each_use_and_keep_the_first_controller`, `a_value_select_hint_without_labels_is_left_out`, `a_request_of_ch_ctrl_list_that_names_no_collection_or_another_is_refused`, `channel_list_links_ch_ctrl_list_at_channel_1_and_for_its_cluster`, `the_builder_leaves_out_what_the_lists_can_t_serve`, `controllers_write_a_controller_into_the_strings_that_they_kept`, `each_message_names_its_type_its_numbers_and_its_map`
- test `crates/ci/tests/property_controllers_follow.rs`: module, `a_change_of_the_controllers_notifies_their_lists_subscribers_alone`, `a_change_of_any_one_thing_that_a_controller_says_notifies_both_lists`, `a_controller_written_into_kept_room_says_nothing_of_the_one_before`, `a_tick_reads_the_controllers_only_while_a_list_has_a_subscriber`
- test `crates/ci/tests/property_programs_follow.rs`: module, `a_change_of_the_programs_notifies_program_list_s_subscribers_alone`, `a_change_of_the_current_program_or_the_profiles_notifies_channel_list_s_subscribers_alone`, `the_responder_ends_the_subscriptions_to_program_list_when_the_programs_are_gone`, `a_tick_reads_the_programs_only_while_a_list_has_a_subscriber`, `a_subscriber_starts_from_the_lists_as_they_are_when_it_subscribes`
- test `crates/ci/tests/property_transactions.rs`: module, `a_reply_to_a_notify_leaves_a_set_with_the_same_request_id_under_way`, `a_notify_that_is_refused_or_unanswered_ends_its_subscription_with_an_end`, `subscribers_that_stopped_answering_don_t_keep_a_later_initiator_out`, `the_responder_follows_at_most_32_sets_at_once_from_every_initiator`
- test `crates/ci/tests/property_initiator.rs`: module, `a_subscription_message_gets_400_unless_only_a_device_may_send_it`, `the_initiator_follows_8_subscription_messages_from_a_device_and_32_from_all`, `a_set_of_8_bit_data_as_ascii_is_refused_and_sends_nothing`, `the_initiator_keeps_1024_events_and_the_requests_at_once_of_32_devices`
- test `crates/ci/tests/conformance_property.rs`: module, `the_responder_passes_every_check_of_property_exchange`, `a_device_that_breaks_one_rule_of_property_exchange_fails_or_warns_on_that_rule`, `the_check_at_512_bytes_asks_from_another_muid_and_invalidates_it`, `the_suite_replies_to_a_device_s_subscription_message`, `a_device_without_programs_or_whose_channel_list_doesn_t_come_skips_program_list_s_checks`, `the_suite_follows_eight_links_and_gets_a_list_that_needs_no_res_id_without_one`, `a_device_with_controllers_passes_the_checks_of_the_controller_lists`, `the_controller_checks_go_on_with_the_lists_that_come`, `the_suite_gets_eight_collections_of_ch_ctrl_list_and_eight_maps_at_most`, `a_ctrl_index_fails_when_its_count_or_a_number_doesn_t_fit_its_ctrl_type`, `param_path_is_a_json_pointer_of_256_bytes_at_most`, `Faulty::rewrite_programs`, `Faulty::rewrite_more_programs`, `Faulty::rewrite_controllers`
- test `crates/ci/tests/alloc_gate.rs`: `chunks_and_mcoded7_do_not_allocate`, `ticks_with_subscribers_of_the_lists_do_not_allocate_while_nothing_changes`
- test `crates/host/src/engine/midi_ci/tests.rs`: `a_message_goes_to_the_port_that_its_destination_last_came_in_on`, `replies_past_the_queue_s_room_wait_in_order_and_a_block_continues_until_they_go_out`, `a_reply_past_the_outbox_s_room_is_dropped_and_not_waited_for`, `a_reply_in_chunks_without_room_to_wait_whole_is_dropped_whole`
- test `crates/host/tests/midi_ci_pe.rs`: module, `the_plugin_serves_its_resources_from_what_hapto_knows`, `a_subscription_follows_the_plugin_turning_its_profile_off`, `a_reply_past_a_block_s_room_goes_out_over_blocks_that_continue_until_it_has`, `a_plugin_without_a_name_or_a_version_is_unnamed_at_0_0_0`, `a_set_that_stops_ends_three_seconds_later_on_the_engine_s_clock`, `a_plugin_whose_factory_presets_take_program_change_serves_them_as_program_list`, `a_plugin_whose_presets_don_t_take_program_change_serves_no_program_list`, `a_plugin_that_lists_its_own_programs_serves_them_and_its_subscribers_hear_of_more`, `the_current_program_follows_a_preset_that_program_change_or_the_library_loads`, `a_modified_factory_preset_stays_the_current_program_and_a_user_preset_is_none`, `a_plugin_s_declared_controllers_reach_the_controller_lists`, `a_controller_that_a_plugin_adds_at_run_time_is_served_and_its_subscriber_hears`, `a_controller_that_a_profile_claims_is_listed_only_where_the_profile_is_on`, `a_plugin_without_controllers_serves_no_controller_list`
- test `crates/host/tests/program_change.rs`: `a_program_change_selects_a_program_that_the_plugin_lists_itself`
- test `crates/host/tests/standalone_midi_ci_pe.rs`: module, `each_chunk_goes_to_the_asking_port_and_a_notify_to_its_subscriber_s`, `a_notify_sent_during_another_initiator_s_get_goes_to_the_subscriber_s_port`
- test `crates/host/tests/alloc_gate.rs`: `the_blocks_that_carry_property_exchange_and_its_chunked_replies_do_not_allocate`, `ticks_while_an_initiator_subscribes_to_the_lists_do_not_allocate`, `PeBlocks`, `packets_of`
- test `crates/standalone/src/dev_host/ci/tests/property.rs`: `the_suite_s_checks_of_program_list_pass_a_plugin_with_programs`, `a_program_list_subscription_carries_its_res_id_after_a_second_discover`, `the_controller_lists_take_the_res_ids_that_channel_list_and_a_controller_name`

### D150. The registered controllers a plugin ties to its parameters

[Record section](decisions.md#d150-the-registered-controllers-a-plugin-ties-to-its-parameters)

- `crates/host/src/info.rs`: `PluginInfo::registered_controllers`, `check_info`
- `crates/host/src/info/registered.rs`: module, `RegisteredController`, `RegisteredController::new`, `check_registered`, `same`, `check_keys`, `Untied`
- `crates/host/src/vst3/mod.rs`: `export_vst3`
- `crates/host/src/cabi/mod.rs`: `export_cabi`
- `crates/host/src/au_export.rs`: `export_au`
- `crates/host/src/standalone.rs`: `Standalone::new`
- `crates/macros/src/manifest.rs`: `defaults`, `left_out`
- `crates/host/src/engine/mod.rs`: `Engine::build`, `refuse`
- `crates/host/src/engine/tied.rs`: module, `EVERY_CHANNEL`, `Route`, `Route::new`, `Route::applies_on`, `Route::value`, `Tied`, `Tied::with`, `Tied::of`, `Tied::apply`, `Tied::after_program`, `Tied::follow`
- `crates/host/src/engine/process.rs`: `Engine::play`, `pieces`
- `crates/host/src/engine/mod.rs`: `Engine::tick`, `Engine::tell_host`
- `crates/host/src/engine/presets.rs`: `Engine::select_requested`
- `crates/params/src/set.rs`: `AudioParams::sync`
- `crates/ump/src/scale.rs`: `extend_14_to_32`
- `crates/ump/src/upgrade.rs`: `FIRST_SCALED`, `Entry::message`
- `crates/midi/src/encode.rs`: `bend_range`
- `crates/host/src/controllers.rs`: `MOST_STEPS`, `add_tied`, `listed_steps`, `check_controllers`
- `crates/host/src/vst3/component/profiles.rs`: `Told::reaches`
- `adapters/juce/HaptoPluginProcessor.cpp`: `setValue`
- test `crates/host/src/engine/tied/tests.rs`: module, `a_stepped_parameter_takes_a_share_of_the_32_bits_for_each_step`, `any_other_parameter_takes_the_32_bits_as_its_0_to_1`, `a_tied_controller_moves_its_parameter_and_leaves_the_block`, `the_host_is_shown_a_tied_controller_s_newest_value_once_and_records_nothing`, `a_tied_controller_after_a_program_change_is_written_again_after_the_load`, `a_claimed_controller_moves_its_parameter_where_its_profile_s_offers_are_on`, `a_skewed_or_uneven_range_or_one_of_too_many_steps_has_no_steps`, `a_midi_1_0_sender_reaches_every_step_up_to_the_most`
- test `crates/host/tests/registered_routing.rs`: module, `a_tied_controller_moves_its_parameter_in_its_block_and_leaves_the_block`, `an_rpn_of_midi_1_0_moves_the_parameter_at_its_14_bits`, `a_stepped_parameter_takes_a_share_for_each_step_and_an_on_off_parameter_its_halves`, `a_claimed_controller_moves_its_parameter_only_where_the_profile_is_on`, `a_sweep_shows_the_host_one_value_a_tick_and_nothing_at_rest`, `the_midi_that_the_plugin_sends_itself_moves_nothing`, `a_learned_controller_wins_over_a_tied_one_in_the_same_block`
- test `crates/host/tests/program_change.rs`: `a_tied_controller_after_a_program_change_keeps_its_value_through_the_load`
- test `crates/host/src/controllers/tests.rs`: `a_tied_parameter_with_many_steps_rests_at_its_default_s_own_step`, `a_registered_controller_both_listed_and_tied_is_refused`, `a_listed_controller_and_a_tied_one_of_another_bank_or_index_pass_the_check`
- test `crates/host/tests/alloc_gate.rs`: `tied_controllers_through_the_c_interface_move_their_parameters_without_allocating`, `an_idle_tick_of_a_plugin_that_ties_a_claimed_controller_does_not_allocate`
- `crates/host/src/vst3/component/mapping.rs`: module, `Component::midi2_list`, `registered_list`, `registered`
- `crates/host/src/vst3/test_host.rs`: `TestHost::audio_side`, `AudioSide::process_midi`, `TestHost::midi2_registered`, `TestHost::midi2_mappings`, `Registered`, `is_registered`
- `crates/host/src/vst3/test_host/midi.rs`: module, `HostMidi::new`, `HostMidi::registered_controller`
- test `crates/host/src/info/registered/tests.rs`: module, `a_bank_past_127_is_refused`, `an_index_past_127_is_refused`, `a_bank_or_an_index_of_127_beside_the_null_function_is_taken`, `the_null_function_is_refused`, `mpe_s_bipolar_pressure_is_refused`, `mpe_s_third_dimension_is_refused`, `the_mpe_bank_s_other_indexes_are_taken`, `a_registered_controller_without_a_key_is_refused`, `a_registered_controller_keeps_its_bank_index_and_key`, `registered_controllers_without_midi_input_are_refused`, `a_registered_controller_declared_twice_is_refused`, `two_registered_controllers_tied_to_one_parameter_are_refused`, `one_index_in_two_banks_and_keys_that_differ_in_any_byte_are_two`, `a_plugin_that_takes_no_midi_may_declare_no_registered_controller`, `registered_controllers_tied_to_declared_keys_pass`, `a_registered_controller_tied_to_an_undeclared_key_is_refused_and_named`, `every_undeclared_key_is_named_after_a_declared_one`
- test `crates/host/src/info/registered_refusals.rs`: module, `Twice`, `WithoutMidi`, `OneParameter`, `PastBank`, `PastIndex`, `NoKey`, `NullFunction`, `MpePressure`, `WithoutMidiInTheApp`
- test `crates/host/src/info/manifest_refusals.rs`: `FieldInNeither`
- test `crates/macros/src/manifest.rs`: `fields_left_out_take_their_defaults`
- test `crates/host/src/vst3/tests/registered.rs`: module, `each_registered_controller_is_listed_on_every_channel_of_every_group_with_its_parameter`, `a_registered_controller_sent_through_the_list_moves_its_parameter_at_full_resolution`, `an_rpn_through_the_controller_proxies_moves_the_parameter_and_leaves_the_plugin_s_midi`, `a_registered_controller_tied_to_no_parameter_builds_no_instance_and_says_why`, `midi_2_0_s_centre_moves_a_skewed_parameter_to_its_skew_centre`
- test `crates/host/src/vst3/tests/learn.rs`: `the_pool_s_proxies_follow_the_registered_controllers_and_a_read_still_frees_a_slot`
- test `crates/host/src/vst3/test_host/midi/tests.rs`: `a_registered_controller_that_the_plugin_ties_moves_its_parameter_with_all_32_bits`, `midi_2_0_s_centre_moves_a_tied_parameter_just_past_its_middle`, `a_registered_controller_sent_as_midi_1_or_not_tied_goes_through_the_proxies`
- test `crates/host/src/cabi/tests.rs`: `a_registered_controller_tied_to_no_parameter_builds_no_instance_through_the_cabi_exporter`
- test `crates/host/src/standalone/tests.rs`: `a_registered_controller_tied_to_no_parameter_builds_no_app`
- test `crates/host/tests/alloc_gate.rs`: `registered_controllers_through_the_vst3_test_host_s_audio_side_do_not_allocate`
- test `crates/host/src/vst3/tests/profiles.rs`: `the_organ_s_and_the_rotary_speaker_s_controllers_list_where_each_is_on`, `a_profile_added_or_removed_restarts_only_what_it_moves`

### D154. What a plugin's profiles bring to VST3

[Record section](decisions.md#d154-what-a-plugins-profiles-bring-to-vst3)

- `crates/host/src/vst3/component/profiles.rs`: module, `Item`, `Item::profile`, `Told`, `Told::NOTHING`, `Told::lists`, `Told::reaches`, `Told::played`, `Component::with_told`, `claims`, `changed`, `event_channels`
- `crates/host/src/controllers/claims.rs`: `ORCHESTRAL`, `PIANO`, `DRAWBAR_ORGAN`, `ROTARY_SPEAKER`, `is`
- `crates/host/src/vst3/component/expression.rs`: module, `Listed`, `Listed::describe`, `listed_on`, `listed`, `Component::on_channel`, `Component::find`
- `crates/host/src/vst3/component/articulations.rs`: module, `shown`, `played`, `note_on_type`, `describe`, `title`
- `crates/host/src/vst3/component/attribute.rs`: module, `decode_value`, `Attributes::read`
- `crates/host/src/vst3/component/mapping.rs`: module, `Component::midi2_list`, `registered_list`
- `crates/host/src/vst3/component.rs`: `Handler::READS_PROFILES`, `Handler::profiles_changed`, `Handler::claims`, `Handler::restart`
- `crates/host/src/engine/mod.rs`: `HostLink::READS_PROFILES`, `HostLink::profiles_changed`, `HostLink::claims`, `Restart::note_expressions`, `Answers::claims`, `Main::profiles`, `Engine::with_told`, `Engine::told_claims`, `Engine::tell_host`, `Engine::tell_lists`
- `crates/host/src/engine/midi_ci.rs`: `CiMain::listed`, `CiMain::tick`
- `crates/host/src/cabi/instance.rs`: `Callbacks`
- `crates/host/src/au/host.rs`: `Host`
- `crates/host/src/standalone.rs`: `Link`
- `crates/host/src/plugin.rs`: `Plugin::profiles`, `Plugin::articulations`
- `crates/host/src/info.rs`: `PluginInfo::note_controllers`, `PluginInfo::registered_controllers`
- `crates/host/src/info/registered.rs`: `RegisteredController`
- `crates/host/src/vst3/test_host.rs`: `RESTART_NOTE_EXPRESSIONS`, `RESTART_CONTROLLERS`, `TestHost::note_expression_types`, `TestHost::articulation_table`, `TestHost::expression_infos`
- `examples/midi-probe/src/lib.rs`: module
- test `crates/host/src/vst3/component/profiles/tests.rs`: module, `each_profile_claims_the_items_that_its_specification_defines`, `an_item_that_no_offer_claims_lists_on_every_channel`, `an_offer_that_is_on_reaches_its_channel_its_group_or_every_bus`, `a_profile_that_is_off_claims_its_items_and_lists_them_nowhere`, `an_item_lists_where_any_offer_of_its_profile_is_on`, `a_match_ignores_the_level_but_not_the_version`, `an_offer_reaches_nothing_for_an_item_that_no_profile_claims`, `the_articulations_played_are_kept_by_group_and_channel`, `an_offer_at_the_function_block_reaches_every_bus_whatever_group_it_names`, `only_an_offer_of_a_profile_that_claims_items_claims_any`
- test `crates/host/src/vst3/tests/profiles.rs`: module, `a_plugin_that_offers_no_profiles_lists_what_it_did_before`, `the_orchestral_profile_lists_its_items_on_its_channel_alone`, `each_attribute_type_lists_with_its_classification_s_title`, `the_piano_profile_lists_its_items_on_its_channel_alone`, `a_single_channel_profile_offered_at_a_group_reaches_every_channel_of_its_bus`, `the_organ_s_and_the_rotary_speaker_s_controllers_list_where_each_is_on`, `a_profile_turned_off_lists_nothing_and_restarts_with_the_flags_of_what_it_moved`, `a_profile_added_or_removed_restarts_only_what_it_moves`, `a_profile_with_no_counterpart_in_vst3_lists_nothing_and_restarts_nothing`, `a_change_that_moves_no_item_restarts_nothing_and_more_channels_claim_more`, `an_offer_on_a_group_that_the_plugin_doesn_t_take_reaches_no_bus`, `an_item_lists_once_where_any_offer_of_its_profile_that_is_on_reaches`, `a_profile_and_the_articulations_that_change_in_one_tick_restart_once`, `indexes_past_the_new_count_are_refused_and_an_old_count_reads_no_list`, `a_host_that_reads_inside_the_restart_reads_the_new_lists`, `a_change_made_with_no_host_linked_is_told_once_one_is`, `each_restart_names_only_the_lists_that_moved`, `profiles_that_swap_one_item_for_another_restart_the_note_expressions`, `an_assignable_per_note_controller_is_never_claimed`, `a_change_on_the_last_channel_of_the_second_bus_restarts_the_lists`, `a_profile_that_moves_to_another_channel_restarts_the_lists`, `articulations_that_a_profile_keeps_off_every_channel_restart_nothing`, `a_change_that_doesn_t_fit_the_processor_s_queue_is_listed_at_once`, `a_plugin_whose_offers_claim_nothing_lists_as_before_on_any_thread`, `a_plugin_lists_as_before_until_it_is_initialized`, `a_list_that_the_offers_scope_is_refused_whole_off_the_main_thread`
- test `crates/host/src/vst3/tests/attributes.rs`: `a_note_on_s_attribute_as_a_value_from_0_to_1_reaches_it_as_the_data_of_its_nearest_step`, `a_note_off_s_attribute_or_type_0_as_a_value_is_skipped`
- test `examples/midi-probe/tests/articulations.rs`: `a_vst3_host_reads_the_probe_s_articulations_on_channel_1_alone`

### D155. Controllers that learn shares

[Record section](decisions.md#d155-controllers-that-learn-shares)

- `crates/learn/src/shared.rs`: module, `SharedControllers`, `SharedControllers::share`, `SharedControllers::contains`, `SharedControllers::holds`
- `crates/learn/src/audio.rs`: `LearnAudio::process`, `Verdict`, `Rules::verdict`, `rewrite`
- `crates/learn/src/remap.rs`: `Remap`, `Play::is_own`
- `crates/learn/src/table.rs`: `Table`, `Table::shared`
- `crates/learn/src/mappings.rs`: `Config::exclusive`, `Learn::set_shared`, `Learn::shared`, `Learn::publish`
- `crates/host/src/plugin.rs`: `Plugin::shared_controllers`
- `crates/host/src/parts.rs`: `Ticked::shared`, `Driver::read_shared_controllers`
- `crates/host/src/engine/mod.rs`: `Engine::build`, `Engine::tick`, `Engine::read_shared`
- test `crates/learn/tests/shared.rs`: module, `a_learned_slider_moves_and_the_plugin_still_reads_its_controller_where_it_s_shared`, `a_shared_controller_is_learned_as_any_other_and_stays_while_learn_captures_it`, `a_remapped_pedal_and_its_own_shared_controller_both_play_it`, `a_shared_controller_that_plays_a_remap_is_read_as_itself_and_then_as_the_remap`, `two_pedals_swapped_on_shared_controllers_each_play_both`, `a_pedal_reversed_on_its_own_shared_controller_is_read_once_reversed`, `a_pedal_reversed_on_its_own_shared_controller_stays_reversed_while_learn_captures_it`, `a_pedal_taught_its_own_shared_controller_stays_while_a_slider_learns`, `a_shared_controller_that_plays_a_remap_plays_no_remap_while_learn_captures_it`, `a_full_block_drops_the_earliest_copies_so_a_pedal_ends_at_its_latest_value`, `a_copy_takes_the_room_of_a_message_that_learn_removes`, `a_list_on_one_group_leaves_every_other_group_and_channel_as_it_was`, `a_note_or_an_nrpn_of_a_shared_controller_s_number_is_not_shared`, `a_list_set_again_replaces_the_one_before_and_an_equal_one_changes_nothing`, `a_later_activation_s_audio_side_shares_what_learn_shares`, `an_empty_list_leaves_every_message_as_learn_leaves_it_without_one`, `a_list_holds_what_it_shares_on_each_channel_and_compares_by_it`, `sharing_a_controller_past_127_panics`, `sharing_the_sustain_pedal_shares_no_other_controller_of_its_channel`, `a_project_loaded_while_a_list_is_shared_keeps_the_list_and_saves_none_of_it`, `a_short_list_reads_as_a_roomy_one_less_its_earliest_copies`
- test `crates/learn/tests/remaps.rs`: `the_plugin_reads_what_a_model_says`
- test `crates/learn/tests/alloc_gate.rs`: `sharing_controllers_neither_allocates_nor_frees`, `copies_that_find_no_room_neither_allocate_nor_free`
- test `crates/host/tests/shared_controllers.rs`: module, `a_learned_slider_moves_and_the_processor_reads_its_controller_while_it_s_shared`, `a_remapped_pedal_and_its_own_shared_controller_both_play_it`, `a_list_that_changes_at_a_tick_applies_from_the_next_block`, `a_list_on_channel_1_leaves_every_other_channel_as_it_was`, `an_empty_list_plays_as_a_plugin_that_names_none`, `the_driver_hands_learn_nothing_while_the_plugin_holds_learn`, `the_driver_refuses_a_plugin_that_its_parts_were_not_made_for`, `the_c_interface_shares_from_the_first_block_and_follows_each_tick`, `a_set_profile_off_stops_the_sharing_from_the_block_after_its_tick`, `the_engine_never_reads_the_list_of_a_plugin_without_learn`, `a_panic_in_the_plugin_s_list_is_a_fault_and_learn_keeps_what_it_shared`, `a_panic_in_the_plugin_s_list_at_creation_fails_the_creation`
- test `crates/host/tests/alloc_gate.rs`: `shared_controllers_through_the_c_interface_and_the_ticks_that_read_them_do_not_allocate`

### D158. The app as a MIDI 2.0 endpoint

[Record section](decisions.md#d158-the-app-as-a-midi-20-endpoint)

- `crates/midi-devices/src/endpoint.rs`: module, `EndpointInfo`, `EndpointInfo::new`, `EndpointInfo::with_block`, `EndpointInfo::check`, `product_instance_id_fits`, `FunctionBlock`, `FunctionBlock::new`, `FunctionBlock::fits`, `BlockDirection`, `EndpointError`, `VirtualEndpoint`, `VirtualEndpoint::new`, `VirtualEndpoint::input`, `VirtualEndpoint::output`, `VirtualEndpoint::is_gone`, `VirtualEndpoint::others_devices_for_tests`, `VirtualEndpoint::holds_blocks_for_tests`, `VirtualEndpoint::drop_for_tests`, `own_key`, `KEY_PREFIX`, `NAME_BYTES`, `BLOCK_NAME_BYTES`, `PRODUCT_INSTANCE_ID_BYTES`, `MAX_BLOCKS`, `endpoint_devices`, `text_fits`, `FunctionBlock::ui_hint`, `VirtualEndpoint::drop_for_tests`
- `crates/midi-devices/src/endpoint/stream.rs`: module, `Replies`, `Replies::new`, `Replies::answer`, `Request`, `Request::read`, `Form`, `head`, `is_stream`, `block_info`, `text`
- `crates/midi-devices/src/lib.rs`: module
- `crates/midi-devices/src/windows_backend.rs`: module, `Reader::list`, `endpoint_ids`, `listed_id`
- `crates/midi-devices/src/midi_services/mod.rs`: `gave`, `place`, `holds`, `ready`
- `crates/midi-devices/src/midi_services/own.rs`: module, `OWN`, `Own`, `Own::is_there`, `Own::is_listed`, `Own::names`, `lists`, `place`, `holds`, `Endpoint`, `Endpoint::new`, `Endpoint::is_gone`, `Endpoint::others_devices`, `own_insert`, `configuration`, `Answers`, `Answers::open`, `Answers::answer`, `LISTED`, `KEPT`, `CLIENT_SIDE`, `kept_id`, `listed_product_instance_id`, `is_held`, `TURN`, `Turn`, `Turn::take`, `owns`, `pattern`
- `crates/midi-devices/src/midi_services/connections.rs`: module, `host`, `Own`, `connect`, `open`, `deliver`, `Connection::drop`
- `crates/midi-devices/src/midi_services/endpoints.rs`: `Route::Own`, `Route::pass`, `Table::ids`
- `crates/midi-devices/src/midi_services/watch.rs`: `arrival_where`
- `crates/midi-devices/src/midi_services/detect.rs`: `Detected::create_virtual_device`, `Detected::makes_virtual_devices`
- `crates/midi-devices/src/midi_services/input.rs`: `Input::open`, `Input::has_left`
- `crates/midi-devices/src/midi_services/output.rs`: `Output::open`, `Output::has_left`, `Sender::takes`, `send`
- `crates/midi-devices/src/midi_services/bindings.rs`: `MidiVirtualDevice`, `MidiVirtualDeviceCreationConfig`, `MidiVirtualDeviceManager`, `MidiDeclaredDeviceIdentity`
- `crates/midi-devices/src/coremidi/mod.rs`: module, `devices_of`, `find`, `endpoint_ids`, `listed_id`
- `crates/midi-devices/src/coremidi/own.rs`: module, `OWN`, `Shared`, `Shared::receive`, `Shared::answer`, `Shared::send`, `Shared::attach`, `Shared::detach`, `Shared::is_listed`, `find`, `others_id`, `others_side`, `holds`, `Endpoint`, `Endpoint::new`, `Endpoint::is_gone`, `FIRST_WAIT`, `LONGEST_WAIT`, `MOST_WAITING`, `retry_waits`, `retried`, `is_not_permitted`, `tries`, `Endpoint::holds_blocks`, `Endpoint::take_down`, `Endpoint::drop_saying`, `made`, `refused`, `why`, `function_block`, `OFF_MAIN_THREAD`, `Held`, `Held::of`, `Held::is`, `HeldBlock`, `ListedEndpoint`, `listed_endpoints`, `Sides`, `register`, `set_enabled`, `outcome`, `is_for_now`, `made`
- `crates/midi-devices/src/coremidi/input.rs`: module, `Input`, `From`, `Input::open`, `Input::has_left`, `Input::close`
- `crates/midi-devices/src/coremidi/output.rs`: module, `Output::open`, `Output::has_left`, `Watched`, `Target`, `Line::new`, `Line::flush`, `Line::add`
- `crates/midi-devices/src/alsa/mod.rs`: `OwnEndpoint`, `endpoint_ids`, `listed_id`
- `crates/midi-devices/src/none.rs`: `OwnEndpoint`, `endpoint_ids`, `listed_id`
- `crates/midi-devices/Cargo.toml`: `hapto-ci`, `MIDIUMPMutableEndpoint`, `objc2-foundation`, `libtest-mimic`, `own_endpoint`
- `xtask/src/generate.rs`: `MIDI_SERVICES_TYPES`
- `crates/standalone/src/endpoint.rs`: module, `Endpoint`, `Endpoint::new`, `Endpoint::with_name`, `Endpoint::with_product_instance_id`, `Endpoint::with_identity`, `Endpoint::with_block`, `Endpoint::info`, `Endpoint::fixes_its_id`, `product_instance_id`, `fnv1a`, `RESEARCH`, `MIDI_CI_VERSION`, `MADE_ID_CHARACTERS`, `BLOCK_NAME_BYTES`, `declare_midi_ci`, `what_to_change`, `cut`
- `crates/standalone/src/endpoint/offer.rs`: module, `Offer`, `Offer::new`, `Offer::devices`, `Offer::is_own`, `Offer::tick`, `Offer::make`, `Offer::say`, `copies`, `each_copy`, `may_pass`, `COPIES`, `LONGEST_WAIT`, `Made`, `Maker`, `Offer::with_maker`, `Offer::copies`, `FIRST_WAIT`, `AFTER_GONE`, `REFUSALS`
- `crates/standalone/src/lib.rs`: module, `App::with_endpoint`, `run`
- `crates/standalone/src/app.rs`: `MidiSetup`, `run`
- `crates/standalone/src/midi.rs`: module, `Midi::for_plugin`, `Midi::with_endpoint`, `Midi::refresh`, `Midi::is_own`, `Midi::tick`, `Midi::follow_inputs`, `Midi::follow_outputs`, `Midi::paired_outputs`, `Midi::plan`, `own`, `REFRESH`, `followed`, `passes`
- `examples/midi-probe/src/bin/standalone.rs`: `main`
- `scripts/run-midi-services-tests.sh`: `tests_of`, `run`
- `crates/midi-devices/src/outputs/feed.rs`: `Takes::Midi2Only`, `Feed::send`, `UPGRADED`
- `crates/midi-devices/src/coremidi/endpoint.rs`: `PRODUCT_INSTANCE_ID`, `Endpoint::product_instance_id`, `Endpoint::tag_product_instance_id`, `Endpoint::is_tagged`, `Endpoint::string_keyed`
- `.github/workflows/ci.yml`: `HAPTO_UMP_ENDPOINTS`
- `.github/workflows/nightly.yml`: `HAPTO_UMP_ENDPOINTS`
- test `crates/midi-devices/src/midi_services/endpoints/tests.rs`: `a_cable_takes_its_groups_messages_on_group_1_and_a_midi_2_device_takes_every_message`, `a_packet_goes_out_to_a_cable_on_its_group_and_to_a_midi_2_device_as_it_is`
- test `crates/midi-devices/src/endpoint/tests.rs`: module, `an_endpoint_discovery_gets_the_packets_that_microsofts_api_sends`, `each_bit_of_an_endpoint_discovery_asks_for_its_own_notification`, `a_function_block_discovery_gets_one_block_or_every_block_and_none_for_a_missing_one`, `a_block_that_replies_to_midi_ci_says_its_version`, `a_stream_configuration_request_gets_midi_2_without_timestamps_whatever_it_asks`, `notifications_parts_of_messages_and_other_midi_get_no_reply`, `a_name_spans_packets_from_a_start_through_continues_to_an_end`, `the_description_is_checked_against_the_specifications_limits`, `an_endpoints_devices_carry_its_key_and_pair_with_each_other`, `a_block_declares_its_own_hint_within_its_direction`
- test `crates/midi-devices/src/midi_services/own/tests.rs`: module, `Peer`, `the_service_lists_the_endpoint_to_other_apps_and_the_apps_own_lists_leave_it_out`, `another_app_discovers_the_endpoint_as_it_declares_itself`, `a_stream_configuration_request_gets_one_notification_and_a_missing_block_none`, `notes_reach_the_apps_input_and_what_the_app_sends_reaches_the_other_app`, `a_second_endpoint_with_a_product_instance_id_that_one_has_is_refused_first`, `after_the_service_restarts_the_endpoint_is_gone_and_is_made_again`, `an_id_is_kept_as_the_service_keeps_it_and_read_back_from_a_devices_id`, `other_apps_device`, `holding`, `an_endpoint_whose_id_the_service_cuts_is_left_out_of_the_apps_lists`, `each_copys_id_stays_its_own_past_the_services_cut_and_a_kept_one_is_taken`, `a_gone_endpoints_id_hides_no_other_apps_later_endpoint`, `an_id_whose_device_never_opened_stays_taken_so_the_next_copys_is_tried`, `a_discovery_of_every_block_first_gets_every_block`, `a_turn_that_an_app_ended_in_leaves_the_service_time_to_finish_its_device`
- test `crates/midi-devices/tests/own_endpoint.rs`: module, `main`, `trials`, `diagnose`, `said`, `made`, `expected`, `endpoint_notifications`, `block_notifications`, `text`, `the_endpoint_is_refused_off_the_main_thread_with_a_reason_that_says_so`, `the_list_leaves_the_endpoint_out_and_another_apps_holds_it_until_it_drops`, `the_endpoint_holds_exactly_its_blocks_and_not_another_list`, `coremidis_manager_lists_the_endpoint_as_it_declares_itself_until_it_drops`, `kept`, `macos_major`, `accept_direction_zero`, `another_app_discovers_the_endpoint_as_it_declares_itself_once`, `a_stream_configuration_request_gets_one_notification`, `notes_reach_the_apps_input_and_what_the_app_sends_reaches_the_other_app`, `notes_go_both_ways_with_another_apps_ports_that_the_crate_opens`, `a_second_endpoint_with_a_product_instance_id_that_one_has_is_refused`, `a_second_input_on_the_endpoint_is_refused_and_the_first_still_reads`, `once_the_endpoint_drops_an_output_on_it_closes_and_its_devices_dont_open`, `releasing_an_endpoint_that_is_on_removes_it_from_the_managers_list`, `each_variant_of_the_function_blocks_prints_how_it_went`, `waited`, `Sides`, `Sides::of`, `Sides::are_listed`, `Sides::left`, `integer`, `find_listed`, `manager_says_on`, `tried_in_a_pool`, `Peer`, `named`, `pump_until`, `run_loop`, `Listed`, `DeviceInfo`, `Block`, `listed`, `string`, `read`, `released_alone`, `device`, `mutable_endpoint`, `Shape`, `shape`, `Registration`, `Variant`, `variants`, `shapes`, `registrations`, `fields`, `try_variants`, `tried`, `function_block`, `reason`, `held`, `manager_lists`, `a_port_named_as_the_endpoint_opens_as_itself_and_not_as_the_endpoint`, `what_the_app_sends_on_its_endpoint_carries_the_hosts_time`, `an_id_that_another_apps_endpoint_has_is_taken`, `another_apps_endpoint_is_found_by_its_product_instance_id`, `an_endpoint_with_no_block_is_listed_with_static_blocks`, `another_process_endpoints_id_is_taken_and_its_devices_found_at_once`, `OTHER_PROCESS`, `other_process`, `an_endpoints_sides_before_it_is_on_and_after_a_release_without_it`, `midi_1_sent_to_the_endpoint_reaches_the_app_as_coremidi_translates_it`, `kept`, `Twin`, `Listener`, `OtherEndpoint`, `tags`, `all_of`, `all_named`, `sides_before_on_and_after_release`, `host_now`
- test `crates/midi-devices/src/coremidi/own/tests.rs`: module, `an_endpoint_is_refused_off_the_main_thread_with_a_reason_that_says_so`, `a_second_input_is_refused_while_one_is_attached`, `a_dropped_endpoint_is_never_found_and_a_send_on_it_finds_it_gone`, `the_list_leaves_out_an_own_endpoints_source_and_its_destination`, `an_own_endpoints_side_is_found_only_by_the_id_made_for_it`, `what_another_app_sends_reaches_the_input_but_no_stream_message_does`, `held_as_registered`, `a_registration_without_an_error_counts_only_when_the_endpoint_holds_exactly_its_blocks`, `the_waits_between_tries_double_from_10_ms_up_to_200_ms_for_2_s_at_most`, `retried_through`, `a_call_is_tried_again_only_while_coremidi_refuses_it_for_now`, `only_kmidinotpermitted_is_tried_again`, `retried_after`, `the_waits_of_one_endpoints_two_calls_add_up_to_2_s_at_most`
- test `crates/standalone/src/endpoint/tests.rs`: module, `what_the_author_leaves_out_comes_from_the_plugin`, `the_block_takes_and_sends_what_the_plugin_does`, `a_plugin_with_no_midi_ci_identity_declares_the_research_manufacturer`, `the_authors_choices_replace_the_plugins`, `the_product_instance_id_keeps_what_every_system_takes_and_leaves_room_for_a_copy`, `each_copys_id_is_tried_while_one_is_taken_and_the_authors_alone`, `a_failure_that_may_pass_is_tried_again_and_one_that_cant_is_not`, `the_offer_says_whether_this_system_made_the_endpoint`, `Rig`, `after_the_service_restarts_the_app_makes_its_endpoint_again_and_opens_it_at_once`, `midi_ci_sent_to_the_endpoint_gets_the_plugins_replies_on_the_endpoint`, `a_long_name_cuts_the_filled_in_blocks_name_to_91_bytes`, `only_the_block_that_holds_group_1_declares_midi_ci`, `a_block_off_group_1_that_declares_midi_ci_is_the_authors_mistake`, `a_plugin_that_replies_needs_a_block_that_holds_group_1`, `an_identity_other_than_the_plugins_midi_ci_identity_is_the_authors_mistake`, `a_name_that_the_endpoint_cant_declare_is_the_authors_mistake`, `an_endpoint_with_the_research_manufacturer_says_so_in_a_line`
- test `crates/midi-devices/tests/by_hand.rs`: `stream_line`, `another_apps_endpoint_declares_itself_and_lists_its_profiles`, `UmpOut`, `UmpOut::to`, `UmpOut::send`, `named`
- test `crates/standalone/src/midi.rs`: `the_endpoints_input_and_output_open_whatever_the_filters_say`, `the_endpoints_input_pairs_with_its_output_whatever_the_filter_of_midi_cis_outputs_says`, `a_filter_passes_the_endpoints_input_and_output_and_what_it_passes_itself`, `a_list_that_changed_is_read_again_at_the_next_tick`, `the_endpoints_of_the_apps_other_copies_are_left_out`

- test `crates/midi-devices/src/outputs/feed/tests.rs`: `the_apps_own_endpoint_gets_midi_1_upgraded_and_no_utility_or_stream_message`
- test `crates/standalone/src/endpoint/offer/tests.rs`: module, `Fake`, `Calls`, `maker`, `tries_at`, `a_failure_that_may_pass_is_tried_again_after_waits_that_double_up_to_a_minute`, `each_line_is_said_once_until_it_changes`, `a_refusal_stops_the_tries_after_three_in_a_row`, `an_endpoint_that_the_system_removed_is_made_again_a_second_later_keeping_its_old_ids`, `the_copies_ids_end_in_1_to_9_and_none_begins_another_unless_the_author_fixed_it`

### D156. The MIDI Message Report

[Record section](decisions.md#d156-the-midi-message-report)

- `crates/host/src/plugin.rs`: `Plugin::MIDI_REPORT`, `Processor::report`
- `crates/host/src/report.rs`: module, `MidiReport`, `MidiReport::new`, `MidiReport::kinds`, `MidiReport::is_full`, `MidiReport::covers`, `MidiReport::covers_group`, `MidiReport::send`, `MidiReport::send_packet`, `kind_of`, `is_left_out`, `Place`, `place`, `rank`
- `crates/host/src/engine/midi_ci/report.rs`: module, `REPORTS`, `Reports`, `Reports::push`, `Reports::cancel`, `Queued`, `ReportRoom`, `encode`, `decode`, `send_reports`, `Report`, `Report::new`, `Report::send`, `Report::order`, `Report::packets`, `Report::after_run`, `key`, `null_number`, `note_off`
- `crates/host/src/engine/midi_ci.rs`: `OutProtocol`, `CiQueues::of`, `CiQueues::sends_reports`, `CiQueues::set_protocol`, `CiMain::new`, `CiMain::tick`, `invalidated`, `CiLists`, `before_process`
- `crates/host/src/engine/midi_ci/device.rs`: `PluginDevice::report`
- `crates/host/src/engine/mod.rs`: `Engine::set_midi_1_out`, `HostLink::reports_midi`
- `crates/host/src/boundary/queue.rs`: `Queue::drain_while`
- `crates/host/src/engine/process.rs`: `Active::new`
- `crates/host/src/cabi/abi.rs`: `MIDI_OUT_1`, `MIDI_CI`, `MIDI_CI_EVENTS`, `HOST_NO_MIDI_REPORT`, `HaptoHost`, `ABI_VERSION`
- `crates/host/src/cabi/instance.rs`: `Callbacks`
- `crates/host/src/cabi/test_host.rs`: `TestHost::with_host_flags`
- `adapters/juce/HaptoPluginProcessor.cpp`: `PluginProcessor`
- `crates/ci/src/process.rs`: `ReportKinds`, `ReportRequest`, `ReportRequest::new`
- `crates/standalone/src/dev_host/midi/logged.rs`: `Logged::render`, `to_tab`
- `crates/standalone/src/dev_host/ci.rs`: `CiRequest::Report`, `MidiCi::reported_message`
- `examples/midi-probe/src/lib.rs`: `MidiProbe`, `Probe::process`, `Probe::report`
- test `crates/host/tests/midi_report.rs`: module, `a_plugin_that_declares_kinds_announces_process_inquiry_and_one_that_declares_none_refuses_it`, `a_full_report_goes_out_whole_in_midi_ci_s_order_ahead_of_the_plugin_s_own_midi`, `a_report_at_a_channel_covers_that_channel_alone`, `a_report_holds_the_state_after_a_profile_s_change_in_the_same_block`, `a_report_played_into_a_second_instance_leaves_both_in_the_same_state`, `to_a_host_that_takes_midi_1_0_a_report_ends_its_parameter_numbers_and_leaves_out_per_note_kinds`, `control_changes_below_64_keep_the_order_sent_so_high_bytes_lead_their_low_bytes`, `a_report_leaves_out_bank_select_and_the_parameter_numbers_sent_as_control_changes`, `a_block_continues_until_the_tick_and_sleeps_once_the_report_went_out`, `a_report_of_no_data_waits_behind_a_report_of_data_asked_before_it`, `with_reports_turned_off_a_plugin_that_declares_kinds_acts_as_one_that_declares_none`
- test `crates/host/tests/midi_report_room.rs`: module, `a_report_of_exactly_the_room_goes_out_and_one_packet_more_gets_nak_0x20`, `a_report_that_never_fits_gets_nak_0x20`, `what_the_request_leaves_out_takes_no_room`, `a_report_beside_the_block_s_other_replies_fits_to_the_last_packet_or_waits`, `two_reports_that_do_not_fit_one_block_go_out_in_two`, `a_nak_that_does_not_fit_beside_a_report_goes_out_in_the_next_block`, `sixteen_reports_go_out_in_one_block_and_a_seventeenth_gets_nak_0x40`, `a_report_waits_through_a_deactivation_a_reset_and_a_block_without_midi_ci`, `a_report_goes_out_from_no_muid_that_the_tick_retired`, `a_report_goes_to_no_initiator_that_an_invalidate_muid_named`
- test `crates/host/tests/midi_report_authors.rs`: module, `a_synth_s_report_played_into_a_second_instance_sets_the_same_state`, `a_synth_s_report_through_midi_1_0_sets_the_same_state_in_a_second_instance`, `a_synth_s_report_at_one_channel_holds_that_channel_alone`
- test `crates/host/tests/reporting/mod.rs`: module
- test `crates/host/src/report/tests.rs`: module, `each_kind_has_the_rank_of_its_bit_and_goes_only_where_it_is_asked_for`, `a_message_and_the_packet_that_it_encodes_to_report_the_same_kind`, `a_report_leaves_out_what_holds_no_state_that_it_carries`, `control_changes_below_64_keep_the_order_sent_and_the_rest_go_by_number`, `a_report_keeps_only_what_its_request_covers_so_the_rest_takes_no_room`
- test `crates/host/src/engine/midi_ci/report/tests.rs`: module, `a_request_goes_through_its_packet_whole`, `a_key_sorts_system_messages_then_each_channel_s_kinds_in_order`, `a_key_leaves_out_what_the_request_does_not_cover`, `a_note_on_s_note_off_names_its_note`, `a_message_counts_the_packets_that_it_takes_for_the_block_s_host`, `a_report_to_midi_1_0_counts_a_null_number_after_each_run_of_parameter_numbers`, `the_main_thread_cancels_a_stale_report_and_no_other`
- test `crates/host/src/boundary/queue.rs`: `a_drain_while_leaves_the_packet_that_it_refuses_and_those_after_it`
- test `crates/host/tests/alloc_gate.rs`: `a_midi_message_report_through_the_c_interface_does_not_allocate`
- test `crates/host/tests/standalone_midi_ci.rs`: `a_report_goes_to_the_port_that_asked_alone_ahead_of_the_plugin_s_own_midi`
- test `crates/standalone/src/routes/tests.rs`: `a_report_goes_to_the_output_paired_with_its_inquirys_input_and_not_with_the_plugins_own_midi`
- test `crates/standalone/src/dev_host/midi/tests.rs`: `a_report_s_channel_messages_go_to_the_tab_and_not_to_the_devices`, `a_report_with_no_end_keeps_no_later_block_s_messages_off_the_devices`
- test `crates/standalone/src/dev_host/ci/tests.rs`: `report_shows_each_message_of_the_report_between_its_beginning_and_its_end`
- test `examples/midi-probe/tests/midi_ci.rs`: `a_report_holds_the_controllers_that_the_probe_read_and_its_notes_held`, `a_report_holds_no_bank_select_and_only_the_current_mode`, `a_report_of_one_channel_or_of_the_notes_fits_beside_a_large_state`

### D159. CI's test builds

[Record section](decisions.md#d159-cis-test-builds)

- `.github/workflows/ci.yml`: `CARGO_PROFILE_DEV_DEBUG`, `CARGO_PROFILE_RELEASE_LTO`, `CARGO_PROFILE_RELEASE_CODEGEN_UNITS`, `rust:`, `linux:`, `loom:`, `Test (release)`
- `.github/workflows/nightly.yml`: `release-tests:`, `lane:`
- `.github/actions/macos-audio-output/action.yml`: module
- `.github/actions/linux-lane/action.yml`: module
- `Cargo.toml`: `[profile.release]`
- `crates/host/src/lib.rs`: module
- `crates/host/src/vst3/mod.rs`: `export_vst3`
- `crates/host/src/cabi/mod.rs`: `export_cabi`
- `crates/host/src/au_export.rs`: `export_au`
- `crates/host/src/info/group_refusals.rs`: module
- `crates/host/src/info/note_refusals.rs`: module
- `crates/testkit/src/lib.rs`: module
- `crates/testkit/src/alloc.rs`: `install_alloc_gate`, `allocations_in`, `assert_no_allocations`
- `scripts/check-example-coverage.py`: `RUNS`
- `scripts/run-loom.py`: `TIME_LIMIT`
- test `scripts/test-checks.py`: `test_a_block_that_compiles_counts_and_one_that_does_not_is_refused`
- test `crates/host/src/boundary/loom_models.rs`: `loom_the_midi_queue_hands_each_packet_that_fits_over_once_and_in_order`
- test `crates/params/src/host_events.rs`: `loom_a_relay_racing_a_drain_is_heard_with_each_newest_value`
- test `examples/eq/tests/parity_golden.rs`: `the_examples_ranges_snaps_writes_coefficients_and_audio_match_the_golden_file`

### D160. Factory presets and the host's program list

[Record section](decisions.md#d160-factory-presets-and-the-hosts-program-list)

- `crates/host/src/plugin.rs`: `Plugin::PRESETS`, `Plugin`
- `crates/host/src/presets.rs`: module, `Preset`, `MidiProgram`, `MidiProgram::bank_select`, `Presets`, `Presets::with_kept`, `Presets::with_program_change`, `Presets::is_none`, `Presets::program`, `Presets::by_program`, `PresetRef`, `CurrentPreset`, `PresetError`, `load_factory`
- `crates/host/src/presets/check.rs`: `check_presets`
- `crates/host/src/presets/declared.rs`: `check_declared`
- `crates/host/src/info.rs`: `check_info`
- `crates/host/src/presets/library.rs`: `PresetLibrary`, `PresetLibrary::load`, `PresetLibrary::save`, `PresetLibrary::rename`, `PresetLibrary::delete`, `PresetLibrary::refresh`, `PresetLibrary::folder`, `PresetLibrary::set_folder`, `PresetLibrary::load_at`, `PresetLibrary::tick`, `PresetLibrary::moved`, `PresetLibrary::take_baseline`, `PresetLibrary::capture_pending`, `PresetLibrary::file`, `shortest`, `PresetLibrary::find`, `PresetLibrary::keep_names`, `named`, `Pending`, `Marked`, `Baseline`
- `crates/host/src/presets/files.rs`: `checked`, `same_name`, `list`, `temporary`, `write`, `rename`, `delete`
- `crates/host/src/presets/mark.rs`: `SECTION`, `Mark`, `Mark::read`, `Mark::section`, `Marks`, `Marks::assign`, `Marks::name`, `Marks::modify`
- `crates/host/src/state/preset.rs`: `SavedState::load_preset`, `keep`, `keep_learned`, `set_entry`
- `crates/host/src/state.rs`: `SavedState::read`, `SavedState::upgraded`, `SavedState::assign`, `SavedState::write`, `put_preset_section`
- `crates/host/src/parts.rs`: `Parts::presets`, `Ticked::tick`, `Ticked::capture_pending`, `Driver::presets`
- `crates/host/src/editor.rs`: `EditorParts::presets`
- `crates/session/src/session.rs`: `Session::changes_except`, `Claim::changes`, `State::end`
- `crates/session/src/ui.rs`: `SessionUi::capture_held_up`, `SessionUi::take_failed_apply`
- `crates/host/src/engine/request.rs`: module, `Request`, `Engine::await_tick`
- `crates/host/src/engine/presets.rs`: module, `ADOPT_TICKS`, `PROGRAM_WAIT`, `Programs`, `Chosen`, `Engine::program`, `Engine::adopt_program`, `Engine::count_adopt_tick`, `Engine::select_program`, `Engine::choose_factory`, `Engine::load_factory`, `Engine::select_requested`, `Engine::await_program`, `Engine::forget_requested`, `Engine::take_preset_named`, `Engine::current_preset`, `Engine::preset_names`
- `crates/host/src/engine/mod.rs`: `Restart::preset`, `Engine::load_saved`, `Engine::tell_host`, `Engine::tick`
- `crates/host/src/engine/process.rs`: `Engine::play`
- `crates/host/src/faults.rs`: `Faults::report_refused_preset`
- `crates/host/src/vst3/component/program.rs`: module, `PROGRAM`, `programs`, `routes_program_change`, `fill_program`, `Component::getUnitByBus`, `Component::getProgramListInfo`
- `crates/host/src/vst3/component.rs`: `Component::setState`
- `crates/host/src/vst3/component/controller.rs`: `Component::setParamNormalized`, `Component::getParamNormalized`, `Component::getParameterInfo`
- `crates/host/src/vst3/test_host.rs`: `TestHost::programs`, `TestHost::program`, `TestHost::select_program`, `ParamInfo::is_program_change`
- `crates/host/src/au/presets.rs`: module, `factory_presets`, `present`, `Listed`
- `crates/host/src/au/properties.rs`: `Instance::load_factory`, `user_preset_name`
- `crates/host/src/au/host.rs`: `Host::restart`
- `crates/host/src/typescript.rs`: `hooks`
- `crates/bridge/src/protocol/presets.rs`: `PresetsState`, `PresetEntry`, `PresetRef`, `PresetKind`, `PresetReason`
- `crates/bridge/src/protocol.rs`: `PageMessage::LoadPreset`, `PageMessage::SavePreset`, `PageMessage::RenamePreset`, `PageMessage::DeletePreset`, `NativeMessage::Presets`, `CallResult`, `PROTOCOL_VERSION`
- `crates/bridge/src/dispatcher/presets.rs`: `PresetAccess`, `PresetFailure`, `NoPresets`
- `crates/bridge/src/dispatcher.rs`: `Dispatcher::with_presets`, `Dispatcher::request_preset`, `Dispatcher::reply`
- `crates/webview/src/native.rs`: `PartsPresets`, `failure`
- `crates/params/src/set.rs`: `ParamSet::request_rescan`
- `page/src/hooks.ts`: `usePresets`, `UsePresetsResult`
- `page/src/client.ts`: `bindPresets`, `BoundPresets`, `CallError`
- `page/src/mocks.ts`: `answerPreset`, `goodName`, `listed`
- `examples/synth/src/lib.rs`: `Synth`, `SynthParams`
- test `crates/host/tests/presets.rs`: module, `a_factory_preset_loads_its_parameters_and_sections_and_becomes_current`, `a_preset_from_an_older_schema_loads_through_the_migration`, `a_preset_keeps_the_bypass_learn_and_the_keys_the_plugin_names`, `a_change_after_the_load_marks_the_preset_modified_and_a_kept_one_does_not`, `the_current_preset_comes_back_with_a_hosts_load_of_the_saved_block`, `a_user_preset_saves_lists_loads_renames_and_deletes`, `a_save_right_after_a_load_stays_current_once_the_load_applies`, `a_user_preset_from_an_older_schema_loads_through_the_migration`, `a_name_that_cannot_be_a_file_name_on_every_system_is_refused`, `a_plugin_without_presets_refuses_every_request_and_saves_no_section`
- test `crates/host/tests/preset_check.rs`: module
- test `crates/host/tests/preset_state.rs`: module
- test `crates/host/tests/preset_keeps.rs`: module
- test `crates/host/tests/preset_files.rs`: module
- test `crates/host/src/presets/tests.rs`: module
- test `crates/host/tests/program_change.rs`: module
- test `crates/host/tests/alloc_gate.rs`: `a_block_with_a_program_change_does_not_allocate`, `an_idle_tick_with_a_preset_loaded_does_not_allocate`
- test `crates/host/src/vst3/tests/presets.rs`: module
- test `crates/host/src/vst3/tests/offline.rs`: module
- test `crates/host/src/au/tests/presets.rs`: module
- test `crates/session/tests/changed.rs`: `the_count_of_changes_leaves_out_the_keys_named_and_outlives_a_registration`, `held_up_participants_are_captured_without_an_apply_pass`
- test `crates/bridge/tests/presets.rs`: module
- test `crates/webview/src/native.rs`: `the_page_lists_loads_and_saves_the_plugin_s_presets`, `a_preset_saved_right_after_a_value_is_set_holds_the_value`, `a_refused_preset_request_tells_the_page_why`
- test `page/test/usePresets.test.ts`: module
- test `examples/synth/tests/presets.rs`: module

### D161. A plugin's own files

[Record section](decisions.md#d161-a-plugins-own-files)

- `crates/host/src/bundle.rs`: module, `module_file`, `resources_folder`, `resources_of`
- `crates/host/src/engine/module.rs`: `file`, `mapped_file`
- `crates/host/Cargo.toml`: `au`
- `crates/cli/src/bundle/resources.rs`: module, `Resources`, `Resources::of`, `Resources::copy_into_bundle`, `Resources::copy_to`, `holds`, `copy`, `let_owner_write`
- `crates/cli/src/dev.rs`: `run`, `in_app`, `Copies::new`
- `crates/cli/src/bundle.rs`: `Site`, `Site::lay_out`
- `crates/cli/src/workspace.rs`: `Plugin`, `package`
- `crates/macros/src/manifest.rs`: `RESOURCES`, `Reader::resources`
- test `crates/cli/src/bundle/resources/tests.rs`: `a_file_and_a_folder_go_in_under_their_own_names`, `a_folder_that_holds_its_own_copy_is_refused`, `a_read_only_file_s_copy_can_be_written_over`, `a_script_s_copy_can_still_be_run`, `a_link_to_a_folder_inside_a_listed_folder_is_refused`, `a_resource_that_can_t_be_read_fails_the_copy_with_its_path`, `a_resource_that_is_not_there_is_refused_with_its_path`, `two_resources_that_take_one_name_are_refused`, `two_names_that_differ_in_the_case_of_any_letter_are_one_name`, `a_path_that_ends_in_no_name_is_refused`
- test `crates/cli/src/bundle/tests.rs`: `a_bundle_holds_the_listed_resources_before_it_is_finished_and_no_others`
- test `crates/cli/src/dev/tests.rs`: `copies_an_earlier_session_left_are_cleared_and_one_still_there_is_passed`
- test `crates/cli/src/workspace/tests.rs`: `the_plugin_s_resources_are_read_from_the_metadata`, `resources_that_are_no_array_of_paths_are_refused`
- test `crates/macros/src/manifest.rs`: `the_resources_are_an_array_of_paths`
- test `crates/host/src/engine/module/tests.rs`: `an_address_in_a_mapping_has_the_whole_path_of_its_file`, `a_mapping_ends_before_its_end_address`, `a_file_replaced_since_it_was_mapped_keeps_the_path_it_was_loaded_from`, `memory_that_maps_no_file_has_no_path`
- test `crates/host/src/bundle/tests.rs`: `a_module_two_folders_below_contents_has_its_bundle_s_resources`, `a_module_in_no_bundle_has_the_folder_that_it_is_in`, `a_path_in_no_folder_has_no_resources_folder`, `a_test_s_module_is_its_program_and_its_resources_are_beside_it`

### D162. The app that ships

[Record section](decisions.md#d162-the-app-that-ships)

- `crates/cli/src/bundle/plan.rs`: module, `Output`, `AppStep`, `Plan`, `Plan::of`, `Plan::module`, `refuse_undeclared`, `refuse_install_of_the_app_alone`, `refuse_no_component`
- `crates/cli/src/bundle.rs`: `Line`, `Options`, `Bundles`, `run`, `build`, `Site::move_in`, `Site::replaced`, `Site::put_aside`, `Site::sweep`
- `crates/cli/src/bundle/app.rs`: module, `Places`, `Places::new`, `Site::lay_out_app`, `Site::remove_app`, `program_name`, `bin`, `cargo_build`, `build`
- `crates/cli/src/bundle/mach_o.rs`: `Kind`, `Kind::package_type`, `Universal::build`, `Universal::build_app`, `Universal::lay_out_app`, `Universal::join`, `Universal::lay_out`, `Universal::plist`
- `crates/cli/src/bundle/plist.rs`: `Value`
- `crates/cli/src/bundle/resources.rs`: `Resources::named`
- `crates/cli/src/workspace.rs`: `Package`, `Plugin`, `package`
- `crates/cli/src/validate.rs`: `BUNDLES`, `run`
- `crates/macros/src/manifest.rs`: `STANDALONE`, `Reader::standalone`
- `.github/workflows/ci.yml`: `template`
- test `crates/cli/src/bundle/plan/tests.rs`: `a_run_lays_out_every_output_unless_it_is_narrowed`, `an_app_that_the_manifest_doesn_t_ship_is_removed_unless_the_run_is_narrowed_to_others`, `a_format_that_the_crate_doesn_t_declare_is_refused_before_the_build`, `an_install_of_a_run_narrowed_to_the_app_alone_is_refused`, `a_run_narrowed_to_the_component_is_refused_when_the_module_exports_none`
- test `crates/cli/src/bundle/tests.rs`: `the_formats_are_read_one_by_one_or_as_a_list`, `the_app_moves_into_place_only_once_it_is_whole_with_its_resources_beside_the_program`, `an_app_that_is_running_is_replaced_and_removed_whole`, `an_app_with_a_file_held_open_stays_and_the_build_says_what_to_quit`, `a_move_that_fails_puts_the_earlier_app_back`, `run_refuses_what_it_can_before_the_build_and_a_missing_component_before_the_install`, `build_checks_what_the_bundle_needs_before_it_starts_anything`
- test `crates/cli/src/bundle/app/tests.rs`: `the_app_is_a_folder_on_windows_and_linux_and_a_bundle_on_macos`, `the_app_is_built_from_the_crate_s_standalone_binary`, `a_resource_named_as_a_file_of_the_app_s_own_is_refused_where_they_share_a_folder`, `the_app_s_build_is_the_standalone_binary_s_without_the_features_that_dev_adds`
- test `crates/cli/src/bundle/mach_o/tests.rs`: `the_app_s_plist_says_that_it_is_an_application`, `plutil_accepts_the_plists`, `a_run_narrowed_to_one_bundle_leaves_the_other_as_it_was`, `the_app_holds_the_program_and_the_resources_is_signed_and_starts`
- test `crates/cli/src/validate/tests.rs`: `the_build_lays_out_no_app`
- test `crates/cli/src/workspace/tests.rs`: `whether_the_app_ships_is_read_from_the_metadata`
- test `crates/macros/src/manifest.rs`: `whether_the_app_ships_is_true_or_false`
- test `crates/cli/src/init/tests.rs`: `the_app_of_a_new_effect_is_laid_out_and_starts`

### D163. Where the engine keeps a processor

[Record section](decisions.md#d163-where-the-engine-keeps-a-processor)

- `crates/host/src/engine/process.rs`: `Active::processor`, `Active::new`, `Active::around`, `Active::into_parts`, `pieces`
- `crates/host/src/engine/process/boxed.rs`: module, `build`, `hand_back`
- `crates/host/src/engine/mod.rs`: `Engine`, `Engine::activate`, `Engine::deactivate`, `Main`, `boxed`
- `crates/host/src/plugin.rs`: `Plugin::activate`, `Processor`
- test `crates/host/tests/large_plugin.rs`: module, `vst3_makes_a_large_plugin_on_a_small_stack`, `the_c_interface_makes_a_large_plugin_on_a_small_stack`, `the_standalone_app_makes_a_large_plugin_on_a_small_stack`, `audio_units_makes_a_large_plugin_on_a_small_stack`
- test `crates/host/tests/large_processor.rs`: module, `vst3_activates_a_large_processor_on_a_small_stack`, `the_c_interface_activates_a_large_processor_on_a_small_stack`, `the_standalone_app_activates_a_large_processor_on_a_small_stack`, `audio_units_activates_a_large_processor_on_a_small_stack`
- test `crates/host/src/engine/tests.rs`: `a_panic_in_deactivate_is_a_fault_and_the_processor_drops_once`, `reactivations_while_another_thread_plays_hand_each_processor_back_once`

### D164. Where a live value is kept

[Record section](decisions.md#d164-where-a-live-value-is-kept)

- `crates/params/src/live/heap.rs`: module, `Heap`, `Heap::from_ref`, `Heap::copy_from`
- `crates/params/src/live.rs`: module, `BY_VALUE_LIMIT`, `ByValue`, `ByValue::FITS`, `ByValue::MERGES`, `LiveValue::new`, `LiveValue::from_ref`, `LiveValue::writer`, `LiveValue::get`, `LiveValue::with`, `LiveWriter`, `LiveWriter::write`, `LiveWriter::merge`, `LiveWriter::publish`, `LiveWriter::write_max`, `Live`, `Live::changes`, `Live::lock`, `Kept`, `Ticked::tick`
- `crates/params/src/live/refusals.rs`: module, `NewByValue`, `GetByValue`, `WriteByValue`, `MergeByValue`, `WriteMaxByValue`, `ByReference`
- `crates/bridge/src/dispatcher.rs`: `Bound::read`
- `crates/host/src/values/private.rs`: `MakeField::make`
- `Cargo.toml`: `unsafe_code`
- `scripts/run-miri.py`: `LANES`
- `xtask/src/frames.rs`: module, `TARGET`, `CODE_FLAGS`, `OBJECT_FLAGS`, `LOCALS`, `Frame`, `Guard`, `Watched`, `Exception`, `Checked`, `GUARDS`, `EXCEPTIONS`, `frames`, `owner`, `check`, `named`, `tally`, `unused`, `run`, `nightly`, `is_nightly`, `build`, `holds`, `holds_crate`, `matches`
- `xtask/src/frames/elf.rs`: module, `stack_sizes`, `sections`, `symbols`, `slice_at`
- `xtask/src/main.rs`: `frames`
- `.github/workflows/ci.yml`: `frames:`, `stack frames`, `The scope's page installs`, `cargo hapto check -p hapto-example-scope`
- `docs/style.md`: `Live values`
- `examples/scope/src/lib.rs`: module, `LENGTH`, `STEP`, `Trace`, `SILENT`, `Trace::push`, `Scope`, `ScopeValues`, `Scope::with_trace`, `Scope::new`, `ScopeProcessor`
- `examples/scope/page/src/Scope.tsx`: `Scope`, `points`
- `crates/cli/template/Cargo.toml.tmpl`: `large_stack_frames`, `large_stack_arrays`
- `crates/cli/template/clippy.toml.tmpl`: `stack-size-threshold`, `array-size-threshold`
- `clippy.toml`: `stack-size-threshold`, `array-size-threshold`
- `crates/cli/src/init.rs`: `COMMON`
- test `crates/params/src/live/heap.rs`: `a_copy_from_a_reference_holds_the_same_value_at_its_own_address`, `a_clone_is_a_second_allocation_that_changes_alone`, `a_copy_over_the_value_held_replaces_all_of_it`, `no_copy_calls_the_type_s_clone`, `a_value_of_no_size_is_copied_too`
- test `crates/params/tests/large_values.rs`: module, `every_call_by_reference_runs_a_megabyte_on_a_stack_of_256_kib`, `a_live_value_at_the_limit_is_passed_by_value_on_a_stack_of_256_kib`
- test `crates/params/tests/live_stack.rs`: module, `a_write_in_place_needs_no_room_for_the_value_on_the_stack`, `a_tick_needs_no_room_for_the_value_on_the_stack`
- test `crates/params/tests/live.rs`: `a_value_made_from_a_reference_rests_at_a_copy_of_it`, `a_read_by_reference_lends_what_the_last_tick_took`, `a_writer_of_a_large_value_is_small`, `a_reader_never_sees_a_torn_or_an_older_value_while_others_write_and_tick`, `a_value_read_after_the_change_count_is_at_least_as_new_as_the_count`
- test `crates/bridge/tests/large_value.rs`: module, `a_snapshot_and_a_tick_read_a_live_value_of_a_megabyte_on_a_stack_of_256_kib`
- test `crates/host/tests/values.rs`: `KeyView`, `the_derive_makes_a_live_value_that_is_too_large_to_pass_by_value`
- test `xtask/tests/frames.rs`: module, `object`, `each_entry_names_its_function_through_its_section_or_its_own_symbol`, `functions_that_share_a_section_are_named_through_its_symbol_and_their_offsets`, `each_stack_sizes_section_is_read_with_its_own_relocations`, `a_second_symbol_at_a_function_s_place_doesn_t_rename_it`, `an_object_that_it_cant_read_is_refused`, `a_header_that_points_past_the_end_is_refused_without_a_panic`, `a_frame_with_room_for_more_copies_than_it_may_hold_is_over_its_budget`, `a_function_is_checked_for_each_value_whose_whole_type_its_name_holds`, `the_test_s_own_functions_that_aren_t_generic_aren_t_checked`, `a_function_of_hapto_s_that_holds_none_of_the_values_may_take_its_locals`, `an_exception_allows_its_copies_and_is_marked_used`, `the_tally_counts_and_reports_each_frame_over_its_budget`, `a_value_that_no_function_of_hapto_s_is_instantiated_for_fails_after_the_report`, `an_exception_that_matched_no_function_fails_the_check`, `a_pattern_matches_a_whole_name_where_each_star_stands_for_any_text`, `a_function_s_owner_is_its_crate_only_when_it_isn_t_generic`, `the_check_reads_a_debug_build_without_inlining_and_symbols_that_name_generics`, `a_nightly_is_told_from_another_compiler_by_its_version`, `the_tool_s_exit_code_says_whether_a_task_found_something_or_failed`, `each_guard_test_and_exception_in_the_table_exists`
- test `examples/scope/tests/scope.rs`: module, `the_trace_holds_the_mean_of_the_last_samples_that_played`, `the_page_gets_the_sample_furthest_from_0_among_each_sixteen`, `audio_plays_through_the_vst3_exporter_unchanged`, `audio_plays_through_the_c_interface_unchanged`
- test `examples/scope/tests/alloc_gate.rs`: module, `a_block_through_the_vst3_exporter_allocates_nothing`
- test `examples/scope/page/src/Scope.test.tsx`: `draws the trace that the plugin sends, from the oldest point to the newest`, `draws no line for a plugin that hasn't sent its trace`
- test `crates/cli/src/init/tests.rs`: `a_new_crate_warns_of_a_large_frame_or_array_on_the_stack`, `Written::passes`

### D165. Where a plain value is kept

[Record section](decisions.md#d165-where-a-plain-value-is-kept)

- `crates/params/src/value.rs`: `SIZE_LIMIT`, `State`, `State::replaced`, `State::replaced_in_gesture`, `Value`, `Value::FITS`, `Value::new`, `Value::store`, `Value::close`, `Tracker::take_before`
- `crates/params/src/value/refusals.rs`: module, `NewTooLarge`
- `crates/host/src/values.rs`: `ValueFields::FITS`
- `crates/host/src/values/private.rs`: `FieldValue::FITS`
- `crates/macros/src/values.rs`: module, `fields`
- `crates/cli/template/Cargo.toml.tmpl`: `[profile.dev]`
- `crates/cli/template/clippy.toml.tmpl`: `stack-size-threshold`
- test `crates/cli/src/init/tests.rs`: `a_new_crate_s_debug_build_is_optimised_a_little`, `DEEP_VALUE`, `deep_value`, `a_new_effect_loads_the_deepest_plain_value_at_the_limit`
- test `crates/params/tests/alloc_gate.rs`: `a_plain_values_second_gesture_outside_undo_does_not_allocate`
- test `crates/params/tests/drops.rs`: `every_value_a_plain_value_lets_go_of_drops_after_the_unlock`, `no_write_clones_the_value_and_a_take_whose_clone_panics_takes_nothing`
- test `crates/params/tests/value.rs`: `an_untracked_gesture_keeps_one_change_over_any_number_of_loads`, `a_gesture_tracked_after_a_load_is_one_change_from_the_loaded_value`
- test `crates/undo/tests/plain_stack.rs`: module, `a_plain_value_at_the_limit_goes_through_undo_on_a_stack_of_512_kib`
- test `crates/bridge/tests/plain_stack.rs`: module, `a_page_writes_a_value_at_the_limit_on_a_stack_of_1_mib`, `a_page_writes_a_vec_of_40_kib_on_a_stack_of_256_kib`, `a_page_writes_a_shared_slice_of_40_kib_on_a_stack_of_256_kib`
- test `crates/host/src/values/refusals.rs`: `TooLarge`
- test `crates/host/tests/saved_values.rs`: `Song`, `a_saved_value_at_the_limit_loads_on_a_stack_of_1_mib`
- test `crates/host/tests/values.rs`: `a_fields_type_may_name_self`

### D167. A value that the host shows and doesn't record

[Record section](decisions.md#d167-a-value-that-the-host-shows-and-doesnt-record)

- `crates/params/src/shown.rs`: module, `LATE_TICKS`, `ECHO_TICKS`, `ECHOES`, `Shown`, `Waiting`, `ParamSet::show_values`, `ParamSet::skip_values`, `ParamSet::take_echo`, `Echoes`, `packed`, `shown_at`, `ShownTicks`
- `crates/params/src/ring.rs`: module, `Ring`
- `crates/params/src/set.rs`: `AudioParams::sync`, `AudioParams::learned_write`, `AudioParams::mapped_write`, `AudioParams::write_own`
- `crates/params/src/set/param_cell.rs`: `ParamCell::learned_write`, `ParamCell::wait`, `ParamCell::stop_waiting`
- `crates/params/src/host_events.rs`: `HEARS`, `Hears`, `HostQueue::set_hears`, `HostQueue::is_editing`, `HostEventDrain::tick`, `HostEventDrain::take_late`
- `crates/params/src/origin.rs`: `Origin`
- `crates/host/src/engine/mod.rs`: `HostLink::shows_at_tick`, `HostLink::show_value`, `Engine`, `Engine::controller_write`, `Engine::tell_host`, `Engine::show_values`
- `crates/host/src/engine/process.rs`: `Engine::show_in_block`
- `crates/host/src/engine/mod.rs`: `Engine::controllers_mapped`
- `crates/host/src/engine/automation.rs`: `Points::show_tied`, `write`
- `crates/host/src/engine/tied.rs`: `Tied::apply`, `Tied::after_program`, `Tied::map`, `Tied::mapped`, `Tied::moves`
- `crates/host/src/vst3/component.rs`: `add_change`, `host_name`
- `crates/host/src/vst3/component/mapping.rs`: `Component::getMidi2ControllerAssignments`
- `crates/host/src/au/host.rs`: `Host`
- `crates/host/src/standalone.rs`: `Link`
- `crates/host/src/cabi/abi.rs`: `ABI_VERSION`, `RESTART_VALUES`, `HaptoShown`, `HaptoProcess`, `HaptoHost`, `HaptoPlugin`
- `crates/host/src/cabi/mod.rs`: `process`, `take_echo`
- `crates/host/src/cabi/instance.rs`: `Callbacks`
- `crates/host/src/cabi/test_host.rs`: `HostCall::Show`, `show_value`
- `crates/host/src/vst3/test_host.rs`: `TestHost::output_changes`, `AudioSide::output_changes`, `Changes`, `Queue`
- `crates/host/src/vst3/test_host/application.rs`: module
- `crates/learn/src/mappings.rs`: `Config::tell_host`
- `crates/standalone/src/dev_host/hosted.rs`: module
- `adapters/juce/HaptoPluginProcessor.h`: module
- `adapters/juce/HaptoPluginProcessor.cpp`: `PluginProcessor::processBlock`, `PluginProcessor::onShowValue`, `PluginProcessor::onRestart`, `setValue`, `tell`
- test `crates/params/tests/shown.rs`: module
- test `crates/params/src/shown.rs`: `loom_a_sync_racing_a_show_is_shown_with_its_newest_value`, `loom_two_threads_that_show_at_once_lose_and_repeat_nothing`, `loom_a_value_written_back_at_once_is_known_as_an_echo`
- test `crates/params/src/host_events.rs`: `loom_a_drain_racing_a_gesture_hears_one_balanced_bracket`
- test `crates/params/tests/relay.rs`: `a_sync_from_the_audio_thread_is_no_gesture_and_asks_for_no_re_read`
- test `crates/host/src/engine/tests/shown.rs`: module, `a_host_that_writes_shown_values_back_late_never_steps_the_parameter_back`, `values_written_back_after_a_stop_are_ignored_and_a_user_s_are_not`, `a_value_written_back_while_the_song_plays_counts_as_come_back`, `a_block_that_is_refused_before_an_activation_shows_nothing`, `reaper_is_shown_nothing_and_every_other_host_is`, `automation_of_a_value_that_was_just_shown_lands`, `a_value_that_the_host_never_wrote_back_is_the_user_s_after_half_a_second`, `values_that_no_block_takes_end_in_one_re_read`, `a_value_that_the_host_has_no_room_for_goes_out_with_the_next_block`, `a_flush_without_buses_shows_values_too`
- test `crates/host/src/engine/tied/tests.rs`: `the_host_is_shown_a_tied_controller_s_newest_value_once_and_records_nothing`
- test `crates/host/src/engine/automation.rs`: `every_way_to_write_a_tied_parameter_has_the_host_shown_its_value`
- test `crates/host/src/vst3/tests/registered.rs`: `a_host_that_read_the_list_is_shown_what_it_writes_to_a_tied_parameter`, `a_controller_that_the_host_sends_to_its_parameter_is_shown_and_never_stepped_back`
- test `crates/host/src/cabi/tests/shown.rs`: module, `a_block_s_list_takes_the_values_it_has_room_for_and_the_rest_wait`, `a_caller_that_takes_no_values_is_asked_to_re_read_them`, `a_write_of_a_value_that_the_host_was_shown_is_an_echo_once`
- test `crates/host/tests/registered_routing.rs`: `a_sweep_shows_the_host_one_value_a_tick_and_nothing_at_rest`
- test `crates/host/tests/alloc_gate.rs`: `a_learned_value_shown_with_each_block_and_written_back_does_not_allocate`, `tied_controllers_through_the_c_interface_move_their_parameters_without_allocating`

### D168. Windows on Arm

[Record section](decisions.md#d168-windows-on-arm)

- `crates/cli/src/bundle/windows.rs`: module, `Processor`, `Processor::ARM`, `Processor::target`, `Processor::targets`, `Processor::arch`, `Processor::rust_name`, `chosen`, `processors`, `targets_of`, `is_arm_pc`, `missing_arm_targets`, `build`, `run`
- `crates/cli/src/bundle/windows/arm64x.rs`: module, `EXPORTS`, `Arm64X`, `Arm64X::build`, `crate_types`, `write_exports`, `link_args`
- `crates/cli/src/bundle/targets.rs`: module, `check`, `missing`
- `crates/cli/src/bundle/format/arm64ec.rs`: module, `CHPE_METADATA_POINTER`, `holds_arm64ec`
- `crates/cli/src/bundle/format.rs`: `Arch`, `Format::read`
- `crates/cli/src/bundle/layout.rs`: `PE`, `Layout::module_folder`
- `crates/cli/src/bundle/plan.rs`: `refuse_arch`
- `crates/cli/src/bundle.rs`: `Line`, `Options`, `Purpose`, `Purpose::root`, `build`, `Site::lay_out`
- `crates/cli/src/info.rs`: `find_build_tools`, `find_windows_arm`, `missing_build_tools`, `missing_tools`
- `crates/cli/src/info/needs.rs`: `ARM_TOOLS`, `windows_arm`
- `crates/cli/src/validate.rs`: `run`
- `crates/host/src/boundary.rs`: `control`
- `crates/webview/src/platform/windows.rs`: `set_bounds_again`
- `scripts/check-arm-modules.py`: `load`, `problems`
- `scripts/check-notices.py`: `WINDOWS`, `WINDOWS_APP`
- `.github/workflows/ci.yml`: `windows-arm-lint:`, `windows-arm:`, `validators:`
- test `crates/cli/src/bundle/windows/tests.rs`: `the_named_processors_are_built_once_each_in_their_order`, `a_run_that_names_none_builds_for_both_arm_processors_on_an_arm_pc_alone`, `pluginval_gets_the_x64_module_on_an_arm_pc`, `a_run_that_names_processors_doesn_t_ask_what_this_pc_is`, `each_processor_has_the_name_that_windows_gives_it_and_rust_s_target`, `an_arm64ec_host_s_module_is_built_from_both_arm_targets`, `the_arm_targets_are_missing_until_their_libraries_are_there`
- test `crates/cli/src/bundle/windows/arm64x/tests.rs`: `the_link_takes_the_arm64_half_and_exports_its_entry_points`, `the_exports_file_has_another_name_when_the_arm64_half_changes`, `the_arm64_build_makes_a_static_library_beside_the_plugin_s_own_crate_types`
- test `crates/cli/src/bundle/format/arm64ec/tests.rs`: `a_module_with_a_pointer_to_hybrid_metadata_holds_arm64ec_code`, `a_module_with_no_pointer_to_read_holds_no_arm64ec_code`, `a_module_cut_short_or_with_its_load_configuration_in_no_section_is_an_error`
- test `crates/cli/src/bundle/format/tests.rs`: `each_format_s_machine_number_reads_as_its_processor`, `an_arm64ec_module_is_refused_with_its_cause_and_what_builds_a_safe_one`
- test `crates/cli/src/bundle/layout/tests.rs`: `the_bundle_holds_the_module_under_its_architecture`
- test `crates/cli/src/bundle/plan/tests.rs`: `a_processor_is_refused_off_windows_and_for_the_app_alone`
- test `crates/cli/src/bundle/tests.rs`: `the_processors_are_read_one_by_one_or_as_a_list`, `a_validated_bundle_leaves_the_author_s_alone`, `a_bundle_holds_a_module_for_each_processor_and_none_from_an_earlier_build`
- test `crates/cli/src/info/tests.rs`: `a_module_for_windows_on_arm_needs_both_rust_targets_and_visual_studio_s_arm_tools`, `a_failed_build_names_its_processor_s_build_tools_only_when_they_are_missing`
- test `crates/host/src/boundary/tests.rs`: `denormals_flush_inside_and_not_after`, `a_denormal_input_reads_as_zero_inside`
- test `crates/webview/tests/hidden_window/page.rs`: `a_page_has_the_size_that_it_was_opened_and_placed_with`
- test `examples/eq/tests/parity_golden.rs`: module

## Parameters

### P1. One store per parameter

[Record section](decisions.md#p1-one-store-per-parameter)

- `crates/params/src/lib.rs`: module
- `crates/params/src/set.rs`: module, `ParamSet`, `ParamSet::normalized`, `ParamSet::cells`
- `crates/params/src/set/param_cell.rs`: module, `ParamCell`, `ParamCell::store_then_publish`
- `crates/params/src/set/value_cell.rs`: module, `Packed::value`, `ValueCell`
- test `crates/params/src/set/tests.rs`: `loom_racing_writers_leave_one_writers_value_with_its_origin`
- test `crates/params/tests/set.rs`: module

### P2. Every write snaps, per kind

[Record section](decisions.md#p2-every-write-snaps-per-kind)

- `crates/params/src/meta.rs`: `ParamDecl::format_real`
- test `crates/host/tests/state.rs`: `save_load_save_gives_the_same_bytes_on_linear_skewed_and_stepped_ranges`
- test `crates/params/tests/snap.rs`: module, `a_stepped_range_snaps_to_the_nearest_lattice_point_or_its_end`, `a_host_reaches_both_ends`

### P3. A non-finite value never reaches the store

[Record section](decisions.md#p3-a-non-finite-value-never-reaches-the-store)

- `crates/params/src/decl.rs`: `Kind::snap`, `ParamDecl`
- test `crates/params/tests/snap.rs`: module

### P4. Defaults are legal values

[Record section](decisions.md#p4-defaults-are-legal-values)

- `crates/params/src/decl.rs`: `ParamDecl::default_value`
- test `crates/params/tests/snap.rs`: module

### P5. "Changed" means the snapped value differs from the store

[Record section](decisions.md#p5-changed-means-the-snapped-value-differs-from-the-store)

- `crates/params/src/ui.rs`: module, `ParamGesture::shown`, `UiParams`, `UiParams::would_change`
- test `crates/params/tests/writes.rs`: module, `a_click_that_changes_nothing_does_nothing`, `a_user_write_compares_with_the_value_the_gesture_shows`

### P6. Write origins decide every side effect

[Record section](decisions.md#p6-write-origins-decide-every-side-effect)

- `crates/params/src/audio_thread.rs`: module
- `crates/params/src/lib.rs`: module
- `crates/params/src/set.rs`: `AudioParams`
- `crates/params/src/ui.rs`: module
- test `crates/params/tests/writes.rs`: module, `a_user_write_while_a_restore_applies_is_refused_in_debug`

### P7. The host write: sanitise, clamp, convert, snap, store, publish

[Record section](decisions.md#p7-the-host-write-sanitise-clamp-convert-snap-store-publish)

- `adapters/juce/HaptoPluginProcessor.cpp`: `PluginProcessor`
- `crates/host/src/cabi/abi.rs`: `HaptoPlugin::set`
- `crates/host/src/cabi/mod.rs`: module
- `crates/host/src/vst3/mod.rs`: module
- `crates/params/src/decl.rs`: `ParamDecl::host_value`
- `crates/params/src/set.rs`: module, `ParamSet`, `ParamSet::read`, `ParamSet::store_then_publish`, `AudioParams`, `AudioParams::host_write`
- `crates/params/src/set/param_cell.rs`: `ParamCell::store_then_publish`
- `examples/eq/examples/parity/cases.rs`: `normalized`
- test `crates/params/src/set/tests.rs`: `loom_a_read_never_has_a_count_newer_than_its_value`, `loom_a_user_write_and_a_sync_publish_their_count_and_request_after_their_value`
- test `crates/params/tests/alloc_gate.rs`: module
- test `crates/params/tests/set.rs`: module, `a_host_write_sanitises_snaps_and_always_publishes`, `WRITES`
- test `crates/params/tests/watch.rs`: `WRITES`

### P8. The restore and learned write: real units, no gesture

[Record section](decisions.md#p8-the-restore-and-learned-write-real-units-no-gesture)

- `crates/host/src/state.rs`: `SavedState::load`
- `crates/learn/src/audio.rs`: `LearnAudio`
- `crates/learn/src/curve.rs`: `Curve::apply`
- `crates/params/src/decl.rs`: `ParamDecl::restore_value`, `ParamDecl::learned_value`
- `crates/params/src/program.rs`: `ProgramParams`, `Load::restore`
- `crates/params/src/set.rs`: module, `AudioParams::learned_write`
- test `crates/params/tests/alloc_gate.rs`: module
- test `crates/params/tests/set.rs`: module, `a_load_marks_the_restore_stored_before_writing_real_units`

### P9. One loud write path

[Record section](decisions.md#p9-one-loud-write-path)

- `crates/params/src/host_events.rs`: module
- `crates/params/src/program.rs`: `ProgramParams::sync`
- `crates/params/src/set.rs`: `ParamSet::store_then_publish`
- `crates/params/src/set/param_cell.rs`: `ParamCell::store_then_publish`
- `crates/params/src/ui.rs`: module, `UiState::write`, `UiParams`
- test `crates/params/src/host_events.rs`: `loom_a_drain_racing_a_gesture_hears_one_balanced_bracket`
- test `crates/params/src/set/tests.rs`: `loom_a_user_write_and_a_sync_publish_their_count_and_request_after_their_value`
- test `crates/params/tests/writes.rs`: module

### P10. Identity and order

[Record section](decisions.md#p10-identity-and-order)

- `crates/host/src/cabi/abi.rs`: `HaptoPlugin::param_info`
- `crates/host/src/cabi/mod.rs`: module
- `crates/host/src/state.rs`: `SavedState::save`
- `crates/params/src/decl.rs`: `Range::new`
- `crates/params/src/set.rs`: module, `ParamSetBuilder::build`, `declaration_order`
- test `crates/host/src/cabi/tests.rs`: module
- test `crates/host/tests/state.rs`: `set`, `a_block_is_version_parameters_extra_in_that_order_with_each_value_typed_by_kind`
- test `crates/params/tests/set.rs`: module
- test `examples/eq/tests/eq.rs`: `every_declaration_is_accepted_with_its_own_host_id`

### P11. Gestures are counted, and collapse

[Record section](decisions.md#p11-gestures-are-counted-and-collapse)

- `crates/params/src/host_events.rs`: module, `HostEventDrain`, `Requeue`
- `crates/params/src/ui.rs`: module
- test `crates/params/tests/writes.rs`: module, `a_panicking_emit_keeps_a_gestures_end_for_the_next_drain`

### P12. An open gesture holds back host-shaped writes from surfaces

[Record section](decisions.md#p12-an-open-gesture-holds-back-host-shaped-writes-from-surfaces)

- `crates/learn/src/target.rs`: `Target::held`
- `crates/params/src/lib.rs`: module
- `crates/params/src/ui.rs`: `ParamGesture::shown`, `UiParams::shown`, `Edit`
- `crates/params/src/watch.rs`: module, `Watch`
- test `crates/params/tests/watch.rs`: module, `a_watch_made_mid_drag_shows_what_the_others_show`, `a_second_token_opened_mid_drag_does_not_show_a_held_host_write`, `an_open_program_edit_holds_back_a_host_write`, `Model`, `every_watch_shows_what_the_model_says`
- test `crates/params/tests/writes.rs`: module, `a_touch_reaches_the_host_before_anything_changes`

### P13. How a change reaches a surface

[Record section](decisions.md#p13-how-a-change-reaches-a-surface)

- `crates/params/src/watch.rs`: `Watch`
- test `crates/params/tests/watch.rs`: `WRITES`, `poll_checked`

### P14. Subscribe, then seed

[Record section](decisions.md#p14-subscribe-then-seed)

- `crates/params/src/set.rs`: `ParamSet::read`
- `crates/params/src/watch.rs`: `Watch::new`
- test `crates/params/src/set/tests.rs`: `loom_a_read_never_has_a_count_newer_than_its_value`
- test `crates/params/tests/set.rs`: `WRITES`
- test `crates/params/tests/watch.rs`: `WRITES`, `watches_made_while_a_host_thread_writes_end_on_the_store`

### P15. Every surface keeps its own position

[Record section](decisions.md#p15-every-surface-keeps-its-own-position)

- `crates/params/src/watch.rs`: `Watch`
- test `crates/params/tests/watch.rs`: `two_watches_on_one_parameter_one_dropped_the_survivor_follows`, `every_watch_shows_what_the_model_says`

### P16. A surface shows the store, not the announcement

[Record section](decisions.md#p16-a-surface-shows-the-store-not-the-announcement)

- `crates/params/src/lib.rs`: module
- `crates/params/src/watch.rs`: module, `Watch`
- test `crates/params/tests/watch.rs`: module, `two_writers_racing_leave_the_watch_on_the_store`, `every_watch_shows_what_the_model_says`

### P17. Host-facing metadata

[Record section](decisions.md#p17-host-facing-metadata)

- `crates/host/src/cabi/mod.rs`: `param_info`
- `crates/params/src/lib.rs`: module
- `crates/params/src/meta.rs`: module, `stepped_decimals`
- `crates/params/src/declare/rules.rs`: `labels`, `whitespace`
- `crates/params/src/set.rs`: `DeclError::EmptyChoiceLabel`, `DeclError::PaddedChoiceLabel`, `DeclError::DuplicateChoiceLabel`
- test `crates/params/tests/meta.rs`: module, `text_uses_the_steps_decimals`, `text_counts_the_starts_and_the_steps_places_so_every_point_shows_as_itself`
- test `crates/params/tests/set.rs`: `bad_declarations_are_refused_in_every_build`

### P18. Coalesced and debounced observation

[Record section](decisions.md#p18-coalesced-and-debounced-observation)

- `crates/params/src/lib.rs`: module

## Undo

### U1. Enrollment by kind

[Record section](decisions.md#u1-enrollment-by-kind)

- `crates/undo/src/enroll.rs`: module, `History::enroll_param`, `History::enroll`
- `crates/undo/src/lib.rs`: module
- `crates/undo/src/list.rs`: `History::enroll_list`
- test `crates/undo/tests/enroll.rs`: module, `a_value_is_enrolled_once_in_every_build`
- test `crates/undo/tests/list.rs`: `a_forgotten_list_records_nothing_more_and_its_steps_replay_as_nothing`

### U2. Enrollment records nothing

[Record section](decisions.md#u2-enrollment-records-nothing)

- `crates/undo/src/enroll.rs`: `History::enroll_param`, `History::enroll`
- `crates/undo/src/list.rs`: `History::enroll_list`
- test `crates/undo/tests/enroll.rs`: `enrolling_records_nothing_and_earlier_writes_never_record`

### U3. Enrolling during an open gesture

[Record section](decisions.md#u3-enrolling-during-an-open-gesture)

- `crates/undo/src/enroll.rs`: `History::enroll_param`
- test `crates/undo/tests/enroll.rs`: `a_gesture_open_at_enrollment_records_from_its_open_value`

### U4. A gesture is one step

[Record section](decisions.md#u4-a-gesture-is-one-step)

- `crates/undo/src/enroll.rs`: `History::enroll_param`
- test `crates/undo/tests/enroll.rs`: `a_gesture_is_one_step_and_a_host_write_during_it_never_joins`, `a_plain_value_gesture_back_to_its_start_records_nothing_and_a_later_step_starts_at_its_end`

### U5. Writes outside a gesture

[Record section](decisions.md#u5-writes-outside-a-gesture)

- `crates/params/src/value.rs`: module, `Commit`, `State::replaced`
- `crates/undo/src/enroll.rs`: module, `Enrolled::poll`, `History::enroll`
- `crates/undo/src/lib.rs`: module
- test `crates/undo/tests/enroll.rs`: module, `outside_a_gesture_a_value_records_each_change_and_a_parameter_nothing`, `a_plain_value_gesture_records_from_its_first_open_after_what_came_before`

### U6. Transactions

[Record section](decisions.md#u6-transactions)

- `crates/undo/src/history.rs`: `Scope`, `History::transaction`
- `crates/undo/src/lib.rs`: module
- test `crates/undo/tests/restore.rs`: `a_transaction_open_across_a_clear_or_a_restore_starts_a_new_entry`
- test `crates/undo/tests/transaction.rs`: module, `every_step_in_a_transaction_joins_one_entry_named_by_the_outermost`, `an_undo_inside_a_transaction_ends_its_entry_and_the_next_keeps_its_name`

### U7. No-op writes record nothing, by a reflexive equality

[Record section](decisions.md#u7-no-op-writes-record-nothing-by-a-reflexive-equality)

- `crates/undo/src/enroll.rs`: `Enrolled::poll`
- `crates/undo/src/eq.rs`: module, `UndoEq`, `undo_by_eq`, `undo_by_fields`
- `crates/undo/src/history.rs`: module
- `crates/undo/src/lib.rs`: module
- test `crates/undo/tests/enroll.rs`: module, `a_no_op_write_keeps_the_redo_nan_payloads_included`, `a_plain_value_gesture_back_to_its_start_records_nothing_and_a_later_step_starts_at_its_end`

### U8. The first change after a replay

[Record section](decisions.md#u8-the-first-change-after-a-replay)

- `crates/params/src/value.rs`: `State::replaced`, `State::settle`
- test `crates/undo/tests/enroll.rs`: `the_next_change_after_a_replay_starts_from_what_the_replay_left`
- test `crates/undo/tests/replay.rs`: module, `an_edit_after_undo_starts_from_the_undone_state`

### U9. A replay never records itself

[Record section](decisions.md#u9-a-replay-never-records-itself)

- `crates/params/src/list.rs`: `TrackedList`
- `crates/params/src/ui.rs`: `UiParams::replay`
- `crates/undo/src/enroll.rs`: `ParamStep`, `ValueStep`
- `crates/undo/src/history.rs`: `Step`
- test `crates/undo/tests/enroll.rs`: `the_next_change_after_a_replay_starts_from_what_the_replay_left`
- test `crates/undo/tests/replay.rs`: module, `a_replay_drives_the_value_through_its_normal_path_and_records_nothing`

### U10. Writes caused by a replay

[Record section](decisions.md#u10-writes-caused-by-a-replay)

- `crates/params/src/lib.rs`: module
- `crates/params/src/list.rs`: `List`, `List::read`, `List::derived`
- `crates/params/src/set.rs`: `ParamSet`, `ParamSet::read`
- `crates/params/src/value.rs`: `Value`, `Value::read`, `Value::set_from`
- `crates/undo/src/enroll.rs`: `Enrolled::poll`
- `crates/undo/src/lib.rs`: module
- test `crates/params/tests/read.rs`: `a_value_derived_from_a_reading_passes_on_the_origin_of_the_value_it_used`
- test `crates/params/tests/writes.rs`: `every_write_leaves_its_origin_beside_the_change_count`
- test `crates/undo/tests/enroll.rs`: module, `a_write_derived_from_a_change_records_nothing_and_follows_its_replays`, `a_change_derived_from_a_parameter_or_a_list_records_nothing`, `a_list_kept_in_step_with_a_value_records_nothing_and_follows_its_replays`, `a_value_and_a_list_start_with_the_restore_origin`
- test `crates/undo/tests/restore.rs`: `a_write_under_the_applying_mark_is_the_restores_and_nothing_derived_records`

### U11. What a replay does

[Record section](decisions.md#u11-what-a-replay-does)

- `crates/params/src/ui.rs`: `UiParams::replay`
- `crates/undo/src/enroll.rs`: `ParamStep`
- test `crates/undo/tests/replay.rs`: module, `a_parameter_replay_is_one_complete_host_gesture_and_a_no_op_is_nothing`, `a_replay_drives_the_value_through_its_normal_path_and_records_nothing`

### U12. Replays are atomic (new in Rust)

[Record section](decisions.md#u12-replays-are-atomic-new-in-rust)

- `crates/undo/src/history.rs`: module, `History`, `History::record`
- test `crates/undo/src/history/tests.rs`: `a_request_made_during_a_replay_is_refused_and_the_cursor_moves_once`
- test `crates/undo/tests/enroll.rs`: `a_destructor_that_an_undo_runs_may_forget_its_value_and_enroll_it_again`

### U13. Stale steps replay as no-ops

[Record section](decisions.md#u13-stale-steps-replay-as-no-ops)

- `crates/params/src/list.rs`: `TrackedList`
- `crates/undo/src/enroll.rs`: module, `Enrolled`, `ValueStep`, `History::forget_param`, `History::forget`
- `crates/undo/src/lib.rs`: module
- `crates/undo/src/list.rs`: module, `History::forget_list`
- test `crates/undo/tests/enroll.rs`: module, `a_forgotten_or_dropped_value_replays_as_nothing`
- test `crates/undo/tests/list.rs`: module, `every_element_drops_exactly_once_whatever_drops_first`, `a_forgotten_list_records_nothing_more_and_its_steps_replay_as_nothing`, `every_guard_on_a_steps_handle_makes_it_a_no_op`
- test `crates/undo/tests/replay.rs`: module

### U14. One history thread

[Record section](decisions.md#u14-one-history-thread)

- `crates/params/src/value.rs`: module
- `crates/undo/src/enroll.rs`: `Enrolled::poll`, `History::enroll`
- `crates/undo/src/history.rs`: module, `History`
- `crates/undo/src/lib.rs`: module
- test `crates/undo/tests/enroll.rs`: `writes_between_two_ticks_coalesce_latest_winning`

### U15. Host exclusion

[Record section](decisions.md#u15-host-exclusion)

- `crates/params/src/value.rs`: `State::settle`, `Value`, `Value::store`
- `crates/undo/src/enroll.rs`: module, `History::enroll_param`
- test `crates/undo/tests/enroll.rs`: module, `a_gesture_is_one_step_and_a_host_write_during_it_never_joins`, `outside_a_gesture_a_value_records_each_change_and_a_parameter_nothing`, `only_a_plain_values_own_writes_record`, `a_derived_write_inside_a_drag_follows_its_origin`

### U16. Restores are not edits

[Record section](decisions.md#u16-restores-are-not-edits)

- `crates/params/src/clock.rs`: module, `RestoreWriter::applying`, `RestoreReader::applying`
- `crates/params/src/value.rs`: module, `State::replaced_in_gesture`, `Value`, `Value::store`
- `crates/session/src/lib.rs`: module
- `crates/session/src/ui.rs`: `UiState::apply`
- `crates/undo/src/enroll.rs`: `Enrolled::poll`
- `crates/undo/src/lib.rs`: module
- test `crates/params/tests/clock.rs`: `the_applying_mark_belongs_to_the_thread_that_took_it`
- test `crates/params/tests/writes.rs`: `a_user_write_while_a_restore_applies_is_refused_in_debug`
- test `crates/undo/src/history/tests.rs`: `a_replay_stops_before_its_next_write_when_a_restore_is_stored`
- test `crates/undo/tests/list.rs`: `a_verb_made_while_a_restore_applies_records_nothing`
- test `crates/undo/tests/restore.rs`: module, `history_from_before_a_restore_is_cleared_and_never_replays`, `writes_under_the_applying_mark_record_nothing_and_clear_nothing`, `a_plain_value_gesture_open_across_a_restore_records_from_the_restored_value`, `a_parameter_drag_across_a_restore_keeps_its_before_and_the_restore_stands`, `the_step_after_a_plain_value_gesture_across_a_restore_starts_from_the_restored_value`, `a_write_under_the_applying_mark_is_the_restores_and_nothing_derived_records`

### U17. Lists

[Record section](decisions.md#u17-lists)

- `crates/params/src/lib.rs`: module
- `crates/params/src/list.rs`: module, `TrackedList`, `ListCommit`
- `crates/undo/src/lib.rs`: module
- `crates/undo/src/list.rs`: module, `ClearStep`, `InsertStep`, `RemoveStep`, `History::enroll_list`
- test `crates/undo/tests/list_stack.rs`: module, `large_elements_go_through_each_verb_and_its_undo_on_a_small_stack`
- test `crates/undo/src/list.rs`: `a_clear_undone_into_a_list_that_is_not_empty_keeps_its_elements`
- test `crates/undo/tests/list.rs`: module, `a_reset_records_nothing_and_makes_earlier_steps_replay_as_nothing`, `every_element_drops_exactly_once_whatever_drops_first`, `every_guard_on_a_steps_handle_makes_it_a_no_op`
- test `crates/undo/tests/restore.rs`: `list_verbs_made_after_a_reset_an_apply_or_a_restore_undo_as_usual`

### U18. The history listing

[Record section](decisions.md#u18-the-history-listing)

- `crates/undo/src/history.rs`: module, `History`, `History::record`
- test `crates/undo/src/history/tests.rs`: `undo_and_redo_each_move_the_listing_counter`, `a_step_joining_an_entry_moves_the_counter_only_when_pruning_drops_one`
- test `crates/undo/tests/restore.rs`: `the_listing_counter_reads_the_clock`
- test `crates/undo/tests/transaction.rs`: module, `an_undo_inside_a_transaction_ends_its_entry_and_the_next_keeps_its_name`

### U19. A bounded history

[Record section](decisions.md#u19-a-bounded-history)

- `crates/undo/src/history.rs`: module, `booked`, `State::prune`
- `crates/undo/src/size.rs`: module, `UndoSize`
- test `crates/undo/src/history/tests.rs`: `a_step_joining_an_entry_moves_the_counter_only_when_pruning_drops_one`, `a_dropped_redo_gives_back_its_units`
- test `crates/undo/tests/bound.rs`: module
- test `crates/undo/tests/list.rs`: module, `a_clear_books_every_element_it_holds`

## Session

### S1. One section per owner

[Record section](decisions.md#s1-one-section-per-owner)

- `crates/session/src/session.rs`: module, `kept`, `Session::save`
- `crates/session/src/ui.rs`: `SessionUi::register`
- test `crates/session/tests/session.rs`: module, `sections_compose_under_extra_and_nothing_to_save_leaves_the_key_out`

### S2. The session does not own participants

[Record section](decisions.md#s2-the-session-does-not-own-participants)

- `crates/session/src/lib.rs`: module, `Participant`
- `crates/session/src/ui.rs`: module, `Entry::live`, `SessionUi::register`, `Registration`
- test `crates/session/tests/session.rs`: `a_registration_and_its_session_end_in_either_order`, `a_participant_ending_its_registration_in_its_own_apply_is_not_recaptured`

### S3. Threads

[Record section](decisions.md#s3-threads)

- `crates/session/src/session.rs`: module, `Session`, `Session::restore`
- `crates/session/src/ui.rs`: `UiState::apply`
- test `crates/session/tests/session.rs`: `a_restore_stores_every_section_at_once_and_applies_on_a_later_tick`

### S4. Save reads snapshots

[Record section](decisions.md#s4-save-reads-snapshots)

- `crates/host/src/state.rs`: `SavedState::save`
- `crates/learn/src/mappings/session.rs`: `Learn::save`
- `crates/learn/src/saved.rs`: `encode`
- `crates/session/src/session.rs`: `Session::save`, `accept`
- `crates/session/src/ui.rs`: module, `SessionUi::register`, `Registration::changed`
- test `crates/session/tests/depth.rs`: module
- test `crates/session/tests/session.rs`: `a_save_runs_no_participant_code_and_a_change_recaptures`

### S5. Store now, apply later

[Record section](decisions.md#s5-store-now-apply-later)

- `crates/session/src/session.rs`: module, `Session::restore`
- `crates/session/src/ui.rs`: `SessionUi::tick`
- test `crates/session/tests/session.rs`: `a_restore_stores_every_section_at_once_and_applies_on_a_later_tick`, `two_host_threads_restoring_at_once_settle_on_one_applied_once`

### S6. The apply pass

[Record section](decisions.md#s6-the-apply-pass)

- `crates/session/src/ui.rs`: module, `UiState::passing`, `SessionUi::tick`
- test `crates/session/tests/session.rs`: `the_pass_applies_in_registration_order_and_recaptures_each`, `passes_never_nest`, `the_session_writes_the_restore_clock`, `a_tick_inside_a_late_apply_does_nothing`, `a_pass_that_left_a_busy_participant_owed_is_not_completed`, `a_registration_made_while_unwinding_owes_no_pass`
- test `crates/undo/tests/enroll.rs`: `clear_records_what_changed_first_so_nothing_from_before_it_lists_after`

### S7. Complete assignment, contained failures

[Record section](decisions.md#s7-complete-assignment-contained-failures)

- `crates/session/src/session.rs`: module, `kept`, `Session::restore`
- `crates/session/src/ui.rs`: `UiState::apply`
- test `crates/session/tests/session.rs`: `a_missing_key_a_null_section_or_no_object_resets_to_defaults`, `a_failed_or_panicking_apply_keeps_its_state_and_raw_section_and_the_others_apply`
- test `crates/undo/tests/enroll.rs`: `a_refused_undo_records_nothing`

### S8. A pending restore outranks live edits

[Record section](decisions.md#s8-a-pending-restore-outranks-live-edits)

- `crates/session/src/session.rs`: `State::restores`
- `crates/session/src/ui.rs`: `UiState::capture`, `Registration::changed`
- test `crates/session/tests/session.rs`: `a_pending_section_is_the_saved_one_until_its_apply_even_over_a_change`, `a_restore_landing_during_a_capture_wins_over_it`
- test `crates/undo/tests/restore.rs`: `steps_recorded_between_a_store_and_its_apply_are_dropped_at_completion`

### S9. The stale-apply stamp

[Record section](decisions.md#s9-the-stale-apply-stamp)

- `crates/session/src/session.rs`: module, `Stamp`, `State::restores`
- `crates/session/src/ui.rs`: `UiState::apply`
- test `crates/session/tests/session.rs`: module, `a_restore_landing_during_an_apply_keeps_its_section_and_applies_after`, `a_restore_landing_during_a_late_apply_keeps_its_section_and_applies_after`

### S10. Late participants

[Record section](decisions.md#s10-late-participants)

- `crates/session/src/lib.rs`: `Participant::apply`
- `crates/session/src/session.rs`: `State::unclaimed`, `State::register`, `Session::restore`
- `crates/session/src/ui.rs`: module, `SessionUi::register`
- test `crates/session/tests/session.rs`: `a_participant_registering_after_a_restore_applies_its_section_then_captures_it`, `a_failed_late_apply_keeps_the_raw_section_and_the_registration_stands`, `a_participant_registering_while_a_pass_is_owed_applies_once_at_registration`, `a_participant_registering_inside_another_apply_applies_once_with_the_newest_section`

### S11. Kept sections

[Record section](decisions.md#s11-kept-sections)

- `crates/session/src/session.rs`: `State::unclaimed`, `State::end`, `Session::restore`
- `crates/session/src/ui.rs`: `SessionUi::register`, `Registration`
- test `crates/session/tests/session.rs`: `sections_no_participant_holds_are_saved_back_verbatim`, `ending_a_registration_keeps_its_section_for_every_save_and_the_next_registration`, `a_restore_while_a_key_is_unheld_replaces_or_drops_its_kept_section`, `a_last_capture_of_nothing_leaves_nothing_behind`, `a_registration_ending_before_its_pending_apply_keeps_the_restored_section`

### S12. What a restore does to undo

[Record section](decisions.md#s12-what-a-restore-does-to-undo)

- `crates/session/src/ui.rs`: `UiState::apply`, `SessionUi::tick`
- test `crates/session/tests/session.rs`: module, `the_session_writes_the_restore_clock`

### S13. Parameters first

[Record section](decisions.md#s13-parameters-first)

- `crates/host/src/state.rs`: module, `SavedState`, `SavedState::load`
- test `crates/host/tests/state.rs`: module, `a_block_that_is_not_recognised_changes_nothing_at_all`, `parameters_are_assigned_before_the_session_applies_extra`, `parameters_land_before_a_participant_applies_while_the_ui_thread_ticks`

## MIDI learn

### L1. Registering a target is not mapping it

[Record section](decisions.md#l1-registering-a-target-is-not-mapping-it)

- `crates/learn/src/audio.rs`: `LearnAudio::refresh_slots`
- `crates/learn/src/mappings.rs`: module, `Learn`, `Learn::register`
- `crates/learn/src/table.rs`: module, `Table`
- test `crates/learn/src/table.rs`: `the_lookup_finds_what_a_scan_finds`
- test `crates/learn/tests/dispatch.rs`: module, `only_mapped_targets_take_a_slot`, `one_source_drives_every_target_mapped_to_it_and_a_target_has_one`
- test `crates/learn/tests/targets.rs`: `a_registered_target_starts_unmapped_and_its_key_is_its_own`

### L2. What can be learned

[Record section](decisions.md#l2-what-can-be-learned)

- `crates/learn/src/capture.rs`: `Policy`
- `crates/learn/src/mappings.rs`: `Config::reserved_nrpns`, `Config::reserved_ccs`, `Learn::map`, `policy`
- `crates/learn/src/parse.rs`: module
- `crates/learn/src/reservation.rs`: module, `CcReservation`, `NrpnReservation`, `ReservationError`
- `crates/learn/src/source.rs`: module, `Control::Cc`
- test `crates/learn/tests/capture.rs`: module, `a_refused_message_leaves_the_target_armed`, `a_reserved_controller_can_still_be_mapped_by_hand_and_dispatches`, `a_midi_2_assignable_controller_learns_as_an_nrpn`, `a_controller_reservation_on_one_group_leaves_the_others_free`
- test `crates/learn/tests/dispatch.rs`: module, `a_fine_binding_reads_each_pair_and_waits_out_a_high_byte_alone`, `a_partial_nrpn_sequence_is_dropped`, `rpn_data_entry_never_dispatches_as_the_last_nrpn`, `the_upgrade_keeps_an_address_sent_while_nothing_is_mapped`, `the_parameter_number_controllers_never_bind`, `each_group_and_channel_keeps_its_own_nrpn_state`, `reset_all_controllers_deselects_the_nrpn`, `a_reserved_nrpn_is_never_bound`, `the_null_parameter_number_selects_nothing`, `a_data_entry_low_byte_sent_first_waits_for_its_high_byte`, `a_waiting_low_byte_waits_for_its_own_numbers_high_byte`, `an_address_byte_alone_keeps_the_other_byte_held`, `reset_all_controllers_forgets_the_address`
- test `crates/learn/src/parse.rs`: `upgraded_midi_1_parses_as_a_model_of_midi_1_0_reads_it`

### L3. The learn flow

[Record section](decisions.md#l3-the-learn-flow)

- `crates/learn/src/audio.rs`: `LearnAudio`
- `crates/learn/src/capture.rs`: module, `Policy`, `Stager::offer`
- `crates/learn/src/lib.rs`: module
- `crates/learn/src/mappings.rs`: `Learn`, `Learn::arm`, `Learn::map`, `Learn::edited`, `policy`
- test `crates/learn/tests/alloc_gate.rs`: `dispatch_neither_allocates_nor_frees`
- test `crates/learn/tests/capture.rs`: module, `arming_captures_the_next_message_and_the_poll_commits_it`, `several_captures_before_a_poll_commit_only_the_newest_legal_one`, `a_refused_message_leaves_the_target_armed`, `a_message_staged_for_one_arm_never_commits_to_the_next`, `cancelling_leaves_the_mappings_alone_and_drops_what_was_staged`, `editing_the_armed_targets_mapping_cancels_the_arm`, `an_nrpn_high_byte_waits_for_its_low_byte_through_polls_with_no_block_between`, `a_14_bit_controller_pair_learns_its_high_byte`, `a_controller_32_to_63_learns_itself_a_tick_later_unless_its_high_byte_came_just_before`, `an_arm_between_a_pairs_halves_waits_through_polls_and_learns_the_high_byte_that_follows`
- test `crates/learn/src/capture/tests.rs`: `loom_a_low_byte_in_the_next_block_is_never_missed`
- test `crates/learn/tests/saved.rs`: `a_restore_ends_the_arm_drops_old_held_entries_and_closes_bursts`
- test `crates/learn/tests/targets.rs`: `a_custom_target_learns_like_a_parameter_and_each_keeps_its_tier`

### L4. The dispatch snapshot

[Record section](decisions.md#l4-the-dispatch-snapshot)

- `crates/learn/src/snapshot.rs`: module
- `crates/learn/src/table.rs`: module
- test `crates/learn/tests/alloc_gate.rs`: module

### L5. The audio entry

[Record section](decisions.md#l5-the-audio-entry)

- `crates/learn/src/audio.rs`: module, `LearnAudio::process`
- test `crates/learn/tests/alloc_gate.rs`: module, `dispatch_neither_allocates_nor_frees`, `staging_ui_targets_and_polling_neither_allocate_nor_free`
- test `crates/learn/tests/dispatch.rs`: module, `messages_apply_in_order_so_the_block_ends_on_the_last`, `every_packet_reaches_the_processor_untouched_and_in_order`

### L6. From controller value to target value

[Record section](decisions.md#l6-from-controller-value-to-target-value)

- `crates/learn/src/curve.rs`: module
- `crates/learn/src/lib.rs`: module
- test `crates/learn/tests/dispatch.rs`: module, `a_curve_inverts_then_skews_then_windows`, `curves_are_checked_when_made`

### L7. Which origin a learned write uses

[Record section](decisions.md#l7-which-origin-a-learned-write-uses)

- `crates/learn/src/audio.rs`: module, `LearnAudio`
- `crates/learn/src/lib.rs`: module
- `crates/learn/src/mappings.rs`: `Custom`, `Learn`, `Learn::poll`, `Learn::drop`
- `crates/learn/src/table.rs`: module
- `crates/learn/src/target.rs`: module, `TargetId`, `Target`, `Target::held`, `BURST_IDLE_TICKS`
- test `crates/learn/tests/alloc_gate.rs`: `staging_ui_targets_and_polling_neither_allocate_nor_free`
- test `crates/learn/tests/saved.rs`: `a_restore_ends_the_arm_drops_old_held_entries_and_closes_bursts`
- test `crates/learn/tests/targets.rs`: module, `a_burst_is_one_gesture_of_the_newest_values_closed_after_15_idle_ticks`, `while_the_user_holds_the_target_the_burst_closes_and_the_value_waits`, `dropping_learn_closes_every_open_burst`, `a_custom_target_learns_like_a_parameter_and_each_keeps_its_tier`, `a_value_staged_while_the_user_holds_applies_once_they_let_go`, `each_new_value_restarts_the_idle_count`

### L8. Mapping changes take effect at once

[Record section](decisions.md#l8-mapping-changes-take-effect-at-once)

- `.github/workflows/ci.yml`: `loom:`
- `crates/learn/src/lib.rs`: module
- `crates/learn/src/mappings.rs`: module, `Custom::staging`, `Custom::close`, `Learn`, `Learn::detach`, `Learn::map`, `Learn::insert`, `Learn::unmap`
- `crates/learn/src/table.rs`: module, `Route::Staged`
- `crates/learn/src/target.rs`: module, `Staging`
- test `crates/learn/src/target.rs`: `loom_the_newest_staged_value_is_the_last_one_taken`
- test `crates/learn/tests/targets.rs`: module, `an_unmapped_target_closes_its_burst_once_and_a_new_mapping_starts_empty`, `a_detached_target_closes_its_burst_drops_and_is_unknown_after`, `a_re_pointed_target_never_applies_a_value_its_old_source_staged`

### L9. Saved mappings

[Record section](decisions.md#l9-saved-mappings)

- `crates/learn/src/lib.rs`: module
- `crates/learn/src/mappings.rs`: module, `DEFAULT_MAX_MAPPINGS`, `Config::max_mappings`, `Learn::held`, `Learn::register`, `Learn::detach`
- `crates/learn/src/mappings/session.rs`: module, `Learn::save`, `Learn::restore`, `Learn::attach`
- `crates/learn/src/saved.rs`: module
- test `crates/learn/tests/dispatch.rs`: `the_ceiling_refuses_a_new_mapping_but_never_a_re_point`
- test `crates/learn/tests/saved.rs`: module, `the_section_is_schema_1_sorted_by_key_with_the_identity_curve_left_out`, `save_restore_save_gives_the_same_section_and_routes_without_writing_values`, `a_restore_replaces_every_mapping_and_drops_a_bad_entry_on_its_own`, `an_entry_for_a_target_not_registered_yet_is_held_saved_back_and_lands_at_registration`, `attached_to_a_session_learn_saves_each_change_and_restores_through_it`, `a_restore_ends_the_arm_drops_old_held_entries_and_closes_bursts`, `a_held_entry_landing_or_dropping_at_registration_reaches_the_session`, `a_section_of_another_schema_is_refused_and_clears_the_routing`
- test `crates/learn/tests/targets.rs`: `a_detached_target_keeps_its_mapping_until_its_key_registers_again`

### L10. Learn in the menu and the poll

[Record section](decisions.md#l10-learn-in-the-menu-and-the-poll)

- `crates/learn/src/snapshot.rs`: module
- test `crates/learn/tests/alloc_gate.rs`: `staging_ui_targets_and_polling_neither_allocate_nor_free`
- `crates/webview/src/menus.rs`: `learn_items`, `runner`

### L11. A learning plugin declares MIDI input

[Record section](decisions.md#l11-a-learning-plugin-declares-midi-input)

- `crates/host/src/lib.rs`: module

## The saved block and the host boundary

### H1. The saved block

[Record section](decisions.md#h1-the-saved-block)

- `Cargo.toml`: `float_roundtrip`
- `crates/host/src/lib.rs`: module
- `crates/host/src/parts.rs`: `Parts::saved`
- `crates/host/src/state.rs`: module, `STATE_VERSION`, `HAPTO_VERSION`, `PLUGIN_VERSION`, `SavedState::save`, `SavedState::with_migration`
- `crates/host/src/vst3/mod.rs`: module
- test `crates/host/tests/state.rs`: module, `a_block_is_version_parameters_extra_in_that_order_with_each_value_typed_by_kind`, `save_load_save_gives_the_same_bytes_on_linear_skewed_and_stepped_ranges`, `a_save_racing_loads_writes_one_block_or_the_other_never_a_mix`, `save_load_save_is_a_fixpoint_for_any_double_in_a_section_or_a_kept_key`
- test `crates/session/tests/float_fixpoint.rs`: module
- test `examples/eq/tests/eq.rs`: `a_saved_state_loads_into_a_fresh_instance_on_another_thread`

### H2. Loading tolerates anything

[Record section](decisions.md#h2-loading-tolerates-anything)

- `adapters/juce/HaptoPluginProcessor.cpp`: `PluginProcessor::setStateInformation`
- `crates/host/src/cabi/abi.rs`: `HaptoPlugin::load`
- `crates/host/src/cabi/mod.rs`: `load`
- `crates/host/src/parts.rs`: `Parts::saved`
- `crates/host/src/state.rs`: `SavedState::load`, `versions`, `whole`
- `crates/host/src/vst3/component.rs`: `Component::setState`
- `crates/host/src/vst3/stream.rs`: `read_all`
- test `crates/host/src/engine/tests.rs`: `a_block_padded_with_nuls_loads_and_one_followed_by_anything_else_fails`
- test `crates/host/tests/hostile.rs`: module, `structured_blocks_keep_every_promise`, `random_bytes_never_panic_and_keep_every_promise`, `cut_flipped_and_padded_blocks_keep_every_promise`
- test `crates/host/tests/state.rs`: `a_block_that_is_not_recognised_changes_nothing_at_all`, `a_recognised_block_assigns_every_parameter_whatever_was_there_before`, `a_save_racing_loads_writes_one_block_or_the_other_never_a_mix`, `a_block_past_the_limit_is_refused_unread`, `a_number_past_f64s_range_is_refused_alone_and_the_rest_loads`, `a_version_past_u64s_range_or_written_as_a_float_still_loads`, `json_whitespace_around_the_object_is_part_of_the_block`
- test `examples/eq/tests/eq.rs`: `a_saved_state_loads_into_a_fresh_instance_on_another_thread`

### H3. Restore ordering

[Record section](decisions.md#h3-restore-ordering)

- `crates/host/src/lib.rs`: module
- `crates/host/src/state.rs`: module, `SavedState`, `SavedState::load`
- `crates/host/src/vst3/mod.rs`: module
- `crates/params/src/program.rs`: `ProgramParams::load`
- test `crates/host/tests/state.rs`: module, `parameters_are_assigned_before_the_session_applies_extra`, `a_load_marks_the_clock_every_history_of_the_set_reads`
- test `crates/params/tests/set.rs`: `a_load_marks_the_restore_stored_before_writing_real_units`
- test `crates/undo/tests/restore.rs`: `an_undo_between_a_loads_writes_and_its_store_replays_nothing`
- test `examples/eq/tests/eq.rs`: `loads_racing_the_audio_thread_end_on_the_last_one`

### H4. The learn host relay

[Record section](decisions.md#h4-the-learn-host-relay)

- `crates/params/src/host_events.rs`: module, `RELAY_IDLE_TICKS`, `HostQueue::relay`, `HostQueue::take_relayed`, `HostQueue::telling`, `Burst`, `Relayed`, `HostEventDrain::drain`, `HostEventDrain::drain_relayed`, `HostEventDrain::tick`, `HostEventDrain::end_bursts`, `HostEventDrain::finish`
- `crates/params/src/set.rs`: `AudioParams`, `AudioParams::edit`, `AudioParams::sync`, `AudioParams::learned_edit`, `AudioParams::relaying`, `AudioParams::write_own`
- `crates/learn/src/mappings.rs`: `Config::tell_host`, `Learn::set_tell_host`, `Learn::publish`
- `crates/learn/src/audio.rs`: `LearnAudio::process`
- `crates/learn/src/table.rs`: `Route::Told`
- `crates/host/src/engine/mod.rs`: `Engine::tell_host`, `Engine::end_relayed`, `Engine::controller_write`, `Engine::echoed_write`
- `crates/host/src/engine/automation.rs`: `Points::queue`, `Points::point`
- `crates/host/src/engine/timer_slot.rs`: `Engine::set_frame_run_loop`
- `crates/host/src/cabi/mod.rs`: `set`
- test `crates/params/tests/relay.rs`: module, `a_burst_is_one_gesture_with_the_newest_value_at_each_tick`, `a_learned_edit_is_told_only_when_it_changes_the_value`, `a_burst_that_begins_while_the_user_holds_the_parameter_is_not_told`, `a_burst_stops_telling_the_host_when_the_user_takes_hold_and_their_gesture_ends_it`, `a_finish_ends_the_burst_and_a_new_drain_hears_nothing_from_before_it`, `every_parameter_written_at_every_tick_is_told_once_at_each`, `a_parameter_written_again_leaves_the_others_in_the_ring`, `a_gesture_that_opens_with_no_write_stops_the_host_hearing_a_burst`, `a_controller_turned_a_step_a_third_of_a_second_stays_one_gesture`, `a_value_starts_the_burst_s_quiet_time_again`, `a_relayed_value_that_another_write_replaced_is_not_told`, `a_sync_from_the_audio_thread_is_no_gesture_and_asks_for_no_re_read`, `a_typed_parameter_is_edited_and_one_made_at_run_time_is_stored_untold`, `after_a_finish_a_burst_while_the_user_holds_the_parameter_is_not_told`, `ending_the_bursts_ends_the_gesture_that_the_host_hears_and_no_user_s`, `undo_records_none_of_it`, `the_host_hears_balanced_brackets_that_close_once_everything_rests`
- test `crates/params/src/host_events.rs`: `loom_a_relay_racing_a_drain_is_heard_with_each_newest_value`, `loom_two_writers_lose_no_parameter_in_a_ring_of_two`, `loom_a_drain_made_while_the_audio_thread_edits_leaves_the_ring_in_step`
- test `crates/host/src/engine/tests/relay.rs`: module, `a_learned_burst_is_one_gesture_with_the_snapped_value_at_each_tick`, `the_relay_stands_aside_while_the_user_holds_the_parameter`, `the_processor_s_own_edit_is_told_and_its_gesture_ends_after_a_deactivation`, `a_relayed_value_that_the_user_replaced_before_the_tick_is_not_told`, `a_burst_open_as_the_instance_is_destroyed_is_ended`, `the_c_interface_ignores_the_values_that_its_host_sends_back_during_a_burst`, `a_vst3_host_s_values_sent_back_during_a_burst_are_ignored`
- test `crates/host/src/vst3/tests.rs`: `a_burst_told_to_a_host_that_ticks_from_begin_edit_is_one_gesture`
- test `crates/learn/tests/dispatch.rs`: `a_learned_write_is_an_edit_to_the_host_only_when_learn_tells_it_and_one_made_at_run_time_never_is`
- test `crates/params/tests/alloc_gate.rs`: `relayed_edits_and_the_drains_that_tell_them_do_not_allocate`
- test `crates/learn/tests/alloc_gate.rs`: `dispatch_that_tells_the_host_neither_allocates_nor_frees`
- test `crates/host/tests/alloc_gate.rs`: `a_learned_write_that_the_host_hears_and_the_quiet_ticks_after_it_do_not_allocate`

### H5. Smaller boundary rules

[Record section](decisions.md#h5-smaller-boundary-rules)

- `adapters/juce/HaptoPluginProcessor.h`: `PluginProcessor`
- `crates/host/src/plugin.rs`: `Plugin`
- `crates/params/src/set.rs`: `ParamSet::id_at`

### D128. Generated values and one bindings file

[Record section](decisions.md#d128-generated-values-and-one-bindings-file)

- `crates/macros/src/values.rs`: module, `fields`
- `crates/macros/src/lib.rs`: `derive_value_fields`
- `crates/macros/src/docs.rs`: module, `first_paragraph`
- test `crates/macros/src/values/tests.rs`: `each_shape_that_no_struct_of_values_can_have_is_refused_with_its_reason`, `each_field_is_a_value_keyed_by_its_name_raw_or_not`
- `crates/host/src/lib.rs`: `__private`
- `crates/host/src/values.rs`: module, `Values`, `Values::NONE`, `Values::fields`, `Values::is_none`, `Values::keys`, `Values::interface`, `Values::bind`, `Holder`, `ValueFields`
- `crates/host/src/values/private.rs`: module, `Field`, `Field::of`, `BindValue`, `FieldValue`
- test `crates/host/src/values/refusals.rs`: module
- `crates/host/src/typescript.rs`: module, `page_bindings`, `interface`, `hooks`, `RESERVED`, `TypeScript::channel_of`
- test `crates/host/src/typescript.rs`: `a_type_with_a_name_that_the_bindings_use_is_refused`, `a_type_named_as_one_of_the_page_s_imports_is_declared`
- `crates/host/src/plugin.rs`: `Plugin::VALUES`
- `crates/host/src/parts.rs`: `Parts::values`
- `crates/host/src/editor.rs`: `EditorParts::bind_values`, `EditorParts::names_values`
- `crates/host/src/commands.rs`: `Commands::interface`
- test `crates/host/tests/values.rs`: `the_values_are_keyed_by_their_fields_names_in_order`, `the_bindings_type_the_values_beside_the_commands_and_bind_the_hooks`, `bindings_whose_commands_take_no_channel_import_none`, `an_editor_binds_each_field_of_the_struct_that_the_plugin_names`, `an_editor_that_binds_another_struct_panics`, `an_editor_that_binds_values_that_the_plugin_doesnt_name_panics`, `a_struct_that_a_macro_derives_for_binds_its_fields`
- `crates/webview/src/lib.rs`: `Page::values`, `Page::into_editor`, `Binding`
- test `crates/webview/src/lib.rs`: `the_values_are_bound_by_their_fields_names`, `values_bound_twice_panic`, `a_page_that_binds_none_of_the_values_that_the_plugin_names_panics`, `a_page_of_a_plugin_that_names_no_values_binds_none`, `values_of_another_struct_panic`
- test `crates/webview/src/fixtures.rs`: `Plain`, `plain`
- `crates/bridge/src/dispatcher.rs`: `BoundValues`
- `page/src/hooks.ts`: `webviewHooks`, `hooksOn`
- test `page/test/webviewTransport.test.ts`: `makes no client until a hook first renders`, `makes one client, at the first hook's render, for every hook`, `makes the client of a page of commands alone at its first render`
- `crates/standalone/src/page_bindings.rs`: `FILE`, `bindings`
- test `crates/standalone/src/page_bindings/tests.rs`: `the_bindings_hold_each_declaration_and_value`
- `crates/cli/src/page_bindings.rs`: `FILE`, `HEADER`
- test `crates/cli/src/page_bindings/tests.rs`: `each_kind_s_bindings_start_with_its_header`
- `crates/cli/template/page/src/generated/hapto.ts.tmpl`: module
- `crates/cli/src/init.rs`: `KindTemplate::knob_name`
- test `crates/cli/src/init/tests.rs`: `each_kind_s_page_controls_parameters_that_it_declares`
- `crates/cli/template/page/src/main.tsx.tmpl`: module
- `examples/gain/src/lib.rs`: `GainValues`, `Gain::editor`
- `examples/gain/page/src/generated/hapto.ts`: `Values`, `useValue`
- test `crates/webview/tests/hidden_window/page.rs`: `ProbeValues`

### D129. A fake WebView for a page's tests

[Record section](decisions.md#d129-a-fake-webview-for-a-pages-tests)

- `page/src/window.ts`: module, `WindowClient`, `WindowGlobals`, `windowClient`, `closeWindowClient`
- `page/src/client.ts`: `AbandonableClient`, `openClient`, `abandon`
- `page/src/transport.ts`: `WebViewTransport`, `NativeEnd`, `webviewTransport`
- `page/src/hooks.ts`: `webviewHooks`, `hooksOn`
- `page/src/mocks.ts`: module, `MockParam`, `MockOptions`, `MockWebView`, `mockWebView`, `clearMocks`, `snapshot`, `paramState`, `reply`, `json`
- `page/package.json`: `./mocks`
- test `page/test/mocks.test.ts`: `replies to ready with a snapshot of its parameters and values`, `leaves a value given as undefined out of the snapshot`, `records what the page sends, and delivers what the test sends`, `sends a parameter's state and a value by the names that the test gives`, `replies to a command with what invoke returns, and with null for undefined`, `fails a command with what invoke throws or rejects with`, `fails a command whose result JSON can't carry, and goes on`, `fails every command when it has no invoke`, `leaves the keyboard's hand-back out of what the page sends`, `starts each fake with a new client, and a replaced fake delivers nothing`, `moves mounted hooks to the new client when they render again`, `closes the window's client and removes the fake`, `leaves a command in flight unsettled`, `stops the old client, which sends nothing to the next fake`, `leaves the next hook to make a new client, which sends ready again`, `does nothing in a window with no fake and no client`
- test `page/test/webviewTransport.test.ts`: `closes by removing its own __hapto and its listeners, and no later transport's`, `stops watching the keyboard when it closes`, `shares the window's one client among every set of hooks made in it`, `makes a new client at the next render after the window's client closes`
- test `page/test/keyScope.ts`: `click`
- `examples/gain/page/src/Gain.tsx`: `Gain`
- test `examples/gain/page/src/Gain.test.tsx`: `renderGain`, `labelsSent`, `shows the gain, the label and the plugin's version`, `Learn arms learn on the gain, and shows the state that the plugin reports`, `a renamed label goes to the plugin once the field loses the focus, then shows the plugin's`, `Enter stores the label being typed, once`, `Escape drops the label being typed`, `a label typed back to the plugin's stores nothing`, `Enter while an input method composes keeps the text being typed`
- `examples/gain/page/vite.config.ts`: `jsdom`
- `.github/workflows/ci.yml`: `The gain's page passes its tests`

### D134. A parameter's menu and MIDI learn

[Record section](decisions.md#d134-a-parameters-menu-and-midi-learn)

- `crates/bridge/src/protocol.rs`: `LearnState`, `MenuItem`, `ParamState::learn`, `PageMessage::Learn`, `PageMessage::Forget`, `PageMessage::Menu`, `PageMessage::ListMenu`, `PageMessage::Choose`, `NativeMessage::MenuChosen`, `NativeMessage::MenuItems`
- `crates/bridge/src/dispatcher.rs`: `Learning`, `NoLearning`, `MenuCall`, `MenuChoice`, `MenuList`, `Dispatcher::with_learning`, `Dispatcher::with_menus`, `Dispatcher::tick`, `Dispatcher::state`
- `crates/bridge/src/typescript.rs`: `declarations`
- `crates/params/src/decl.rs`: `ParamDecl::learnable`, `ParamDecl::with_learnable`
- `crates/params/src/declare.rs`: `FloatDecl::with_learnable`, `BoolDecl::with_learnable`, `ChoiceDecl::with_learnable`
- `crates/macros/src/lib.rs`: `OPTIONS`
- `crates/learn/src/mappings.rs`: `Learn::is_target`, `Learn::takes`, `LearnError::NotLearnable`
- `crates/host/src/menu.rs`: module, `HostMenus`, `ContextMenu`, `ContextMenu::popup`, `MenuItem`, `Menus`, `Menu`, `Tags`
- `crates/host/src/vst3/menu.rs`: module, `ViewMenus`, `HostMenu`, `HostMenu::item`, `HostMenu::count`, `entry`, `item_flags`, `Target`
- `crates/host/src/boundary/system_menu.rs`: module, `SystemMenu`, `SystemMenu::menu`, `Popup`, `Window`, `append`, `flags`, `label`, `make_menu`
- `crates/host/src/boundary/classes.rs`: module, `class`, `module_token`
- `crates/host/src/boundary/window.rs`: `ParentWindow::host_menus`, `ParentWindow::system_menu`
- `crates/host/src/editor.rs`: `EditorParts::with_learn`, `EditorParts::has_learn`
- `crates/host/src/parts.rs`: `Driver::with_learn`, `Ticked::learn`, `Ticked::with_learn`, `LearnLink`, `LearnLink::with`
- `crates/webview/src/lib.rs`: `Page::with_learn_texts`, `LearnTexts`
- `crates/webview/src/menus.rs`: module, `Popups`, `ParamMenus`, `ParamMenus::answer`, `ParamMenus::runner`, `ParamMenus::learn_items`, `run_ours`, `own`, `page_item`
- `crates/webview/src/native.rs`: `Native`, `Native::tick`, `ParamLearn`, `ParamLearn::read`, `PartsLearning`, `armed`
- `crates/webview/src/editor.rs`: `EditorPopups`, `EditorPopups::system_menu`, `EditorPopups::open_in`
- `crates/webview/src/wire.rs`: `Request::Menu`, `FromHelper::Chosen`, `Menu`
- `crates/webview/src/helper.rs`: `OpenPage::menu`, `OpenPage::popup_menu`, `OpenPage::close_menu`, `keep_right_clicks`, `add_items`
- `crates/webview/src/platform/linux.rs`: `WebKitGtk::menu`, `HelperMenu`, `WebKitGtk::menus`, `Connection::take_choice`
- `page/src/menu.ts`: module, `ParamMenuItem`, `named`, `toProtocol`, `fromProtocol`
- `page/src/hooks.ts`: `learnController`, `forgetController`, `openMenu`, `listMenu`
- `page/src/control.ts`: `onContextMenu`
- `page/src/client.ts`: `menuTakers`, `listTakers`, `endMenus`
- `page/src/held.ts`: `LearnMenuWrite`, `BARRIERS`, `isBarrier`
- `page/src/native.ts`: `isLearnState`, `isMenuItem`
- `page/src/mocks.ts`: `MockOptions`, `choose`, `filled`, `find`
- `docs/style.md`: `with_borrow_mut`
- `examples/gain/src/lib.rs`: `Gain::new`
- `examples/gain/page/src/Gain.tsx`: `LEARN_SAYS`, `LearnButton`, `GainSlider`
- test `crates/bridge/tests/learn_menus.rs`: module, `a_learn_or_a_menu_for_a_parameter_that_isn_t_listed_is_counted_and_a_list_of_it_is_empty`, `a_learn_armed_from_the_page_and_ended_elsewhere_reaches_the_page_as_off`, `a_learn_state_that_can_t_be_read_keeps_the_one_the_page_has`, `a_snapshot_taken_while_learn_can_t_be_read_gets_the_state_at_the_next_tick`
- test `crates/params/tests/derive.rs`: `a_derived_struct_declares_what_the_one_written_by_hand_declares`
- test `crates/learn/tests/saved.rs`: `a_parameter_declared_without_learn_is_no_target_and_its_saved_mapping_is_dropped`
- test `crates/learn/tests/targets.rs`: `a_parameter_made_at_run_time_without_learn_is_no_target`
- test `crates/webview/src/native.rs`: `a_parameter_s_menu_pops_up_at_the_tick_and_a_chosen_item_of_the_page_s_goes_back_to_it`, `learn_and_forget_in_a_parameter_s_menu_reach_the_plugin_s_learn`, `a_page_that_draws_its_own_menu_lists_learn_and_forget_and_runs_them`, `a_plugin_with_learn_off_shows_only_the_page_s_items`, `a_menu_asked_for_before_the_session_ended_never_pops_up`, `a_page_s_learn_and_forget_reach_the_plugin_s_learn_and_its_state_comes_back`, `a_parameter_declared_without_learn_has_no_learn_or_forget_in_its_menu`, `a_page_s_message_while_a_menu_is_up_reaches_the_dispatcher`, `a_host_s_menu_pops_up_with_learn_forget_and_the_page_s_items_and_takes_the_choice`, `a_page_drawn_menu_lists_the_host_s_items_first_and_runs_each_side_s`, `a_host_with_no_menu_for_the_parameter_and_no_items_of_ours_pops_nothing_up`, `only_the_newest_of_the_menus_asked_for_in_one_tick_pops_up`, `a_learned_parameter_armed_again_is_armed`, `a_page_s_learn_does_nothing_for_a_plugin_with_learn_off`, `a_page_s_message_while_the_plugin_holds_learn_is_answered_and_learn_is_read_after`, `the_texts_that_the_page_sets_label_learn_and_forget_and_never_name_the_controller`, `a_menu_asked_for_while_the_plugin_holds_learn_has_only_the_page_s_items`
- test `crates/webview/src/platform/linux.rs`: `a_menu_s_choice_waits_for_its_open_page_and_a_closed_page_s_is_dropped`
- test `crates/webview/src/wire.rs`: `every_frame_reads_back_as_it_was_written`
- test `crates/host/src/boundary/system_menu.rs`: `the_system_menu_returns_the_id_of_the_item_chosen_in_a_submenu`, `an_item_after_a_submenu_is_numbered_past_the_submenu_s_items`, `a_system_menu_closed_without_a_choice_chooses_nothing`, `an_item_s_flags_gray_it_and_check_it_and_its_label_keeps_each_ampersand`
- test `crates/host/src/menu.rs`: `a_tag_names_the_item_it_was_given_for_and_no_other`
- test `crates/host/src/vst3/view/tests.rs`: `gain_menus`, `the_host_s_menu_lists_its_own_items_with_a_group_as_a_submenu_and_runs_them`, `a_host_item_past_the_menu_s_end_or_one_that_can_t_be_chosen_runs_nothing`, `a_group_that_the_host_leaves_open_ends_with_the_menu`, `the_editor_s_items_go_after_the_host_s_with_their_flags`, `a_host_s_menu_pops_up_at_the_view_s_scale`, `a_choice_of_the_editor_s_item_comes_back_by_its_id_and_runs_none_of_the_host_s`, `a_separator_goes_between_the_host_s_items_and_the_editor_s_only_when_both_have_some`, `once_the_view_goes_its_menus_make_none`
- test `crates/host/src/vst3/test_host.rs`: `TestHost::offer_menu_items`, `TestHost::choose_in_host_menu`, `MenuLog`
- test `page/test/client.test.ts`: `learn, forget, a menu, a list and a choice become protocol messages`, `the item chosen goes to the parameter's newest menu, once`, `each list of a parameter's menu is answered in order, and a failure answers the rest with none`, `a list or a menu that doesn't fit among the held barriers is answered with none at once`
- test `page/test/useParam.test.ts`: `shows the parameter's learn, and arms and forgets it`, `a menu sends the page's items, and the chosen one's action runs`, `a menu's items come from the native side, and each one's action chooses it`, `a choice from an older menu of the parameter runs none of a newer menu's items`
- test `page/test/useControl.test.tsx`: `a right-click opens the parameter's menu at the pointer, with the page's items`, `a control inside another opens its own menu alone`, `a right-click ends the drag that its press began, as a Ctrl press does on macOS`, `a page's listener that cancels every right-click, as a release build's does, still lets the menu open`, `a switch's right-click opens its menu too, with no items of the page's`
- test `page/test/mocks.test.ts`: `chooses in a menu the item of the page's whose text menu returns`, `lists a menu's items with what listMenu returns, and none without it`, `chooses no disabled item, and fills in what a listed item leaves out`
- test `examples/gain/page/src/Gain.test.tsx`: `a right-click on the gain opens its menu, whose Reset resets the gain`, `Learn is off where learn can't drive the gain`

### D138. The controller that drives a parameter

[Record section](decisions.md#d138-the-controller-that-drives-a-parameter)

- `crates/learn/src/source.rs`: `Control`, `Source`
- `crates/bridge/src/protocol.rs`: `PROTOCOL_VERSION`, `ParamState::controller`
- `crates/bridge/src/dispatcher.rs`: `LearnReading`, `Learning::read`, `Dispatcher::tick`, `Dispatcher::state`
- `crates/webview/src/native.rs`: `ParamLearn::read`, `PartsLearning`
- `crates/webview/src/menus.rs`: `ParamMenus::labels`
- `crates/webview/src/lib.rs`: `Page::with_learn_texts`
- `page/src/hooks.ts`: `controller`, `shownOf`, `updated`
- `page/src/native.ts`: `isParamState`
- `page/src/mocks.ts`: `MockParam`, `paramState`
- `examples/gain/page/src/Gain.tsx`: `LearnButton`
- test `crates/learn/src/source.rs`: `a_control_goes_by_its_kind_and_number_and_a_note_by_its_key`, `a_source_names_its_channel_and_its_group_but_never_the_first_group`
- test `crates/bridge/tests/learn_menus.rs`: `a_snapshot_names_the_controller_of_each_parameter_that_has_one`, `a_parameter_moved_to_another_controller_reaches_the_page_though_it_stays_learned`, `a_controller_s_name_stays_while_learn_waits_for_another_and_goes_once_it_is_forgotten`, `a_state_posted_for_another_reason_still_names_the_controller`
- test `crates/bridge/tests/alloc_gate.rs`: `a_tick_reads_learn_once_for_each_change_to_it_and_otherwise_does_not_allocate`
- test `crates/webview/src/native.rs`: `a_controller_s_name_reaches_the_page_as_it_is_mapped_replaced_and_forgotten`, `a_loaded_project_s_controllers_reach_the_page`, `learn_s_count_of_changes_moves_once_for_each_change`, `forget_names_the_controller_that_it_forgets`, `the_texts_that_the_page_sets_label_learn_and_forget_and_never_name_the_controller`
- test `page/test/useParam.test.ts`: `names the controller that drives the parameter, and none before one does or once it is forgotten`, `a control that mounts later names the controller at once`, `a controller that changes during a drag shows at once, and the drag keeps its value`
- test `page/test/mocks.test.ts`: `gives a parameter the controller that the test names, which is learned unless the test says otherwise`
- test `examples/gain/page/src/Gain.test.tsx`: `shows which controller drives the gain`

### D139. Values that skip equal writes

[Record section](decisions.md#d139-values-that-skip-equal-writes)

- `crates/params/src/value.rs`: `Value::set_if_changed`, `Value::store`
- `crates/host/src/values.rs`: `ValueFields::new`
- `crates/host/src/values/private.rs`: `MakeFields`, `MakeField`
- `crates/macros/src/values.rs`: module, `fields`
- test `crates/params/tests/value.rs`: module, `a_value_that_differs_is_written_as_set_writes_it`, `an_equal_value_moves_no_count_keeps_the_origin_and_commits_nothing`, `a_gesture_takes_only_the_values_that_differ`, `an_equal_value_is_no_write_while_a_restore_applies_either`, `a_value_that_isnt_equal_to_itself_is_written_at_every_call`, `of_two_threads_that_write_one_value_only_one_writes_it`
- test `crates/params/tests/drops.rs`: `every_value_a_plain_value_lets_go_of_drops_after_the_unlock`, `no_write_clones_the_value_and_a_take_whose_clone_panics_takes_nothing`
- test `crates/params/tests/audio_thread.rs`: `a_value_write_is_refused_on_the_audio_thread_though_it_is_equal`
- test `crates/bridge/tests/dispatcher.rs`: `a_value_refreshed_at_each_tick_is_posted_only_as_it_changes`
- test `crates/host/tests/values.rs`: `new_makes_each_value_at_its_default_in_the_set_that_it_is_given`, `a_type_of_the_plugin_s_may_have_any_short_name`
- test `crates/host/src/values/refusals.rs`: `NoDefault`

### D140. Values that the processor writes

[Record section](decisions.md#d140-values-that-the-processor-writes)

- `crates/params/src/live.rs`: module, `LiveValue`, `LiveValue::new`, `LiveValue::from_ref`, `LiveValue::writer`, `LiveValue::get`, `LiveValue::with`, `LiveValue::changes`, `LiveWriter`, `LiveWriter::write`, `LiveWriter::write_with`, `LiveWriter::merge`, `LiveWriter::publish`, `LiveWriter::write_max`, `Live`, `Kept`, `Ticked::tick`, `LiveValues`, `is_itself`, `finite`, `larger`
- `crates/params/src/set.rs`: `ParamSet::tick_live`, `ParamSet::live`
- `crates/host/src/key_set.rs`: module, `KeySet`
- test `crates/host/tests/key_set.rs`: module
- test `crates/host/tests/values.rs`: `the_bindings_type_a_key_set_as_a_list_of_numbers`
- `crates/audio/src/audio.rs`: `Audio::peaks`, `largest`
- `crates/audio/src/layout.rs`: `Layout::Peaks`, `Layout::peaks_of`
- `crates/host/src/engine/blocks.rs`: module, `STOPPED`, `Blocks`
- `crates/host/src/engine/mod.rs`: `Engine::tick`
- `crates/host/src/engine/process.rs`: `Engine::play`
- `crates/host/src/parts.rs`: `Driver::tick`, `Driver::tick_parts`
- `crates/host/src/values/private.rs`: `BindValue::live_value`, `FieldValue::READ_ONLY`, `Field::of`
- `crates/host/src/values.rs`: `ValueFields`, `Values::interface`
- `crates/webview/src/lib.rs`: `Binding`
- `crates/bridge/src/dispatcher.rs`: `BoundValues::live_value`, `Refusals::read_only_values`, `Unwritten`
- `page/src/hooks.ts`: `UseLiveValueResult`, `WritableKey`, `Same`, `Writable`
- `page/src/falling.ts`: `useFalling`
- test `page/test/falling.test.ts`: `shows a higher level at once`, `falls to a lower level at the rate, though no other level arrives`, `stops drawing once it arrives`, `falls at the rate while its level changes faster than frames are drawn`, `rises at once from a fall, and falls again from there`, `shows a level that isn't finite at once, and any level after it`, `draws nothing once its component is gone`
- `examples/gain/src/lib.rs`: `GainValues`, `Gain::level`, `GainProcessor`
- `examples/gain/page/src/Gain.tsx`: `LevelMeter`
- test `crates/params/src/live.rs`: `a_tick_lets_go_of_each_value_that_has_no_handle_left`
- test `crates/params/tests/live.rs`: module, `a_tick_takes_the_newest_value_written`, `a_write_in_place_starts_from_the_last_value_written`, `a_tick_takes_the_newest_value_written_in_place`, `merge_combines_with_a_value_written_in_place`, `a_new_writer_s_first_write_in_place_starts_from_the_resting_value`, `a_write_in_place_after_a_resting_tick_starts_from_the_value_before`, `a_write_in_place_that_panics_writes_nothing_and_the_next_starts_from_what_it_left`, `a_writer_of_a_large_value_is_small`, `a_tick_takes_the_largest_value_written_since_the_one_before`, `a_tick_takes_the_largest_of_each_channel`, `the_largest_of_each_channel_is_what_merge_gives_with_a_maximum`, `a_value_taken_while_the_next_is_merged_is_shown_twice_and_never_lost`, `merge_combines_the_last_value_written_with_the_one_it_is_given`, `a_plain_write_replaces_the_largest_so_far`, `only_a_value_that_differs_counts_as_a_change`, `a_nan_is_the_resting_value_and_counts_as_one_change`, `the_largest_value_is_a_finite_number_whatever_is_written`, `a_nan_is_its_own_channel_s_resting_value_and_leaves_the_others`, `a_resting_value_that_is_a_nan_panics`, `a_resting_value_from_a_reference_that_is_a_nan_panics`, `a_value_made_from_a_reference_rests_at_a_copy_of_it`, `a_read_by_reference_lends_what_the_last_tick_took`, `a_read_that_panics_leaves_the_value_to_the_next_read_and_tick`, `a_dropped_writer_leaves_the_resting_value`, `a_new_writer_replaces_the_one_before_which_may_still_write`, `a_value_rests_while_the_host_runs_no_blocks_and_comes_back_when_it_does`, `each_value_of_a_set_is_taken_while_it_has_a_handle`, `a_writer_goes_to_the_audio_thread_and_a_value_to_any_other`, `a_reader_never_sees_a_torn_or_an_older_value_while_others_write_and_tick`, `a_value_read_after_the_change_count_is_at_least_as_new_as_the_count`, `no_peak_is_lost_while_another_thread_ticks`
- test `crates/params/tests/live_stack.rs`: module, `a_write_in_place_needs_no_room_for_the_value_on_the_stack`, `a_tick_needs_no_room_for_the_value_on_the_stack`
- test `crates/params/tests/alloc_gate.rs`: `writing_a_live_value_does_not_allocate`
- test `crates/params/tests/audio_thread.rs`: `a_live_value_is_written_on_the_audio_thread`, `a_live_value_read_is_refused_on_the_audio_thread`, `a_live_value_read_by_reference_is_refused_on_the_audio_thread`, `a_live_value_s_tick_is_refused_on_the_audio_thread`, `making_a_live_value_s_writer_is_refused_on_the_audio_thread`, `dropping_a_live_writer_is_refused_on_the_audio_thread`
- test `crates/audio/tests/audio.rs`: `peaks_are_each_channel_s_largest_magnitude`, `a_nan_is_its_own_channel_s_peak_alone`, `the_peaks_of_no_frames_are_silence_and_of_no_channels_none`
- test `crates/host/src/engine/blocks.rs`: `blocks_have_stopped_once_none_has_played_for_half_a_second`
- test `crates/host/src/engine/tests/live_values.rs`: module, `a_tick_takes_the_peak_of_the_blocks_since_the_one_before`, `a_tick_after_a_deactivation_finds_each_value_at_rest`, `an_activation_while_active_shows_what_its_processor_writes`, `the_values_rest_once_the_host_runs_no_block_for_half_a_second`, `the_values_rest_once_the_processor_has_panicked`, `a_tick_inside_another_leaves_a_peak_for_the_next`, `a_tick_that_finds_the_plugin_busy_leaves_a_peak_for_the_next`, `blocks_of_no_frames_count_as_none`, `an_engine_bound_to_no_thread_takes_the_values_too`
- test `crates/host/tests/values.rs`: `the_bindings_make_each_value_that_the_processor_writes_readonly`, `an_editor_binds_the_values_that_the_processor_writes_with_the_others`, `a_type_that_is_copy_reaches_the_page_as_a_list`, `a_driver_takes_the_live_values_of_a_plugin_that_dropped_its_parts`
- test `crates/host/src/values/refusals.rs`: `NotCopy`
- test `crates/bridge/tests/dispatcher.rs`: `a_live_value_reaches_the_page_at_the_tick_and_once_however_often_it_is_written`, `a_live_value_that_hasnt_changed_or_is_a_nan_at_every_tick_posts_nothing`, `a_snapshot_holds_a_live_value_as_the_last_tick_took_it`, `a_set_value_of_a_live_value_stores_nothing_is_counted_and_answered_with_the_value_held`, `a_live_value_bound_under_another_s_key_panics`
- test `crates/bridge/tests/alloc_gate.rs`: `a_tick_with_nothing_moved_does_not_allocate`
- test `page/test/types.ts`: `typeChecks`, `read`, `write`
- test `examples/gain/tests/gain.rs`: `the_meter_shows_the_peak_of_the_output_since_the_last_tick`
- test `examples/gain/page/src/Gain.test.tsx`: `the meter shows the output's level in each channel, from -60 dB to full scale`, `the meter falls to a lower level, though the plugin sends it once`, `the meter shows silence for a plugin that hasn't sent its level`

### D141. Values that the plugin hands its processor

[Record section](decisions.md#d141-values-that-the-plugin-hands-its-processor)

- `crates/host/src/handoff.rs`: module, `Handoff`, `Handoff::send`, `Handoff::clear`, `Handoff::receiver`, `HandoffReceiver`, `HandoffReceiver::take_newest`, `HandoffReceiver::get_mut`, `Sent`, `State`, `Shared::update`, `Handoffs::tick`
- `crates/host/src/mailbox.rs`: `Mailbox::handoffs`
- `crates/host/src/parts.rs`: `Parts::handoff`, `Driver::tick`
- `crates/host/src/engine/mod.rs`: `Engine::tick`
- test `crates/host/src/handoff/tests.rs`: module, `a_processor_holds_the_newest_value_that_it_took`, `a_value_that_the_processor_replaced_is_freed_at_the_next_tick`, `a_send_frees_a_value_that_the_processor_replaced_or_never_took`, `a_take_waits_for_the_tick_while_the_value_replaced_before_is_not_freed`, `a_value_waits_for_the_first_processor`, `the_next_processor_gets_the_value_of_the_last_one`, `the_next_processor_gets_a_value_that_the_last_one_never_took`, `a_dropped_processor_frees_each_value_that_a_newer_one_replaced`, `a_processor_gets_the_value_of_the_one_it_replaces_while_that_plays`, `a_new_processor_gets_a_value_that_the_one_it_replaces_never_took`, `a_value_sent_after_a_new_processor_is_made_goes_to_that_one`, `a_value_goes_to_the_next_processor_though_the_last_to_drop_had_it`, `a_clear_takes_the_value_from_the_processor`, `a_clear_frees_a_value_that_no_processor_took`, `a_value_cleared_for_an_activation_does_not_reach_its_processor`, `the_last_value_is_freed_with_the_last_handle`, `a_tick_forgets_a_handoff_that_has_dropped`, `a_value_whose_drop_panics_leaves_the_others_to_the_next_tick`, `a_drop_that_panics_in_a_tick_leaves_the_other_handoffs_to_the_next_one`, `a_value_s_drop_may_call_its_handoff_whatever_frees_it`, `a_value_may_be_one_that_only_one_thread_at_a_time_may_use`, `a_handoff_is_refused_on_the_audio_thread`, `every_value_is_freed_once_while_two_threads_hand_them_over`
- test `crates/host/tests/large_plugin.rs`: `a_handoff_takes_a_large_value_on_a_small_stack`
- test `crates/host/src/engine/tests/handoff.rs`: module, `a_processor_plays_a_value_from_the_block_after_the_send`, `a_tick_frees_the_value_that_the_processor_replaced`, `a_deactivation_frees_the_value_that_the_processor_replaced`, `a_value_plays_on_after_a_deactivation_and_an_activation`, `a_value_sent_while_inactive_plays_once_active`, `a_value_plays_on_after_an_activation_while_active`, `a_value_cleared_plays_no_more_and_the_tick_frees_it`, `the_last_value_is_freed_as_the_instance_ends`, `a_value_whose_drop_panics_is_one_fault`, `a_tick_of_an_instance_bound_to_no_thread_frees_the_value_replaced_too`
- test `crates/host/tests/alloc_gate.rs`: `a_processor_s_take_of_a_value_handed_to_it_does_not_allocate`, `an_idle_tick_of_a_plugin_s_parts_does_not_allocate`

### D136. MIDI from a plugin to its own processor

[Record section](decisions.md#d136-midi-from-a-plugin-to-its-own-processor)

- `crates/host/src/midi_sender.rs`: module, `ROOM`, `LATE_TICKS`, `MidiSender`, `MidiSender::send`, `MidiInbox`, `MidiInbox::hand_to_engine`, `MidiInbox::push`, `MidiInbox::lose`, `MidiInbox::clear`, `MidiInbox::take`, `Lost`, `is_note_on`
- `crates/host/src/parts.rs`: `Parts::midi_sender`, `Parts::midi_inbox`, `Driver::sent_midi`
- `crates/host/src/boundary/queue.rs`: module, `Queue::push_whole_leaving`, `Queue::claim`, `Queue::drain_while`
- `crates/host/src/engine/process.rs`: `add_sent`, `ends_a_sound`, `ENDING_SHARE`, `install`, `pieces`
- `crates/host/src/engine/mod.rs`: `Engine::build`, `Engine::tick`
- `crates/ump/src/lib.rs`: `Origin::Plugin`
- `crates/midi/src/message.rs`: `NoteOff::new`
- test `crates/host/src/engine/tests/sent_midi.rs`: module, `what_a_plugin_sends_lands_at_frame_0_of_the_next_block_ahead_of_the_host_s_midi`, `an_activation_drops_what_was_sent_before_it_ends`, `a_block_after_half_a_second_without_one_drops_the_note_ons_that_wait`, `a_reset_leaves_what_was_sent_before_it`, `a_note_off_waits_behind_a_fader_s_moves_that_filled_their_room`, `a_driver_takes_no_sent_midi_from_a_plugin_that_a_host_runs`, `a_block_before_the_first_message_sent_counts_as_one`, `what_a_plugin_sends_waits_through_a_block_of_no_frames`, `what_a_plugin_sends_itself_and_passes_on_goes_out_through_vst3`, `what_a_plugin_sends_itself_and_passes_on_goes_out_through_the_c_interface`, `what_a_plugin_sends_lands_ahead_of_the_app_s_midi_and_goes_out_with_it`, `what_finds_no_room_beside_the_host_s_midi_plays_in_the_next_block`
- test `crates/host/src/engine/process/tests.rs`: `what_the_plugin_sends_is_in_the_first_piece_ahead_of_the_block_s_own_events`, `learn_reads_nothing_that_the_plugin_sends`, `sent_messages_that_find_no_room_are_in_the_block_s_drops`
- test `crates/host/src/engine/process.rs`: `loom_an_activation_empties_the_inbox_while_no_block_takes_from_it`
- test `crates/host/src/midi_sender.rs`: `a_message_that_finds_no_room_is_lost_whole_and_counted_once`, `the_last_part_of_the_room_takes_only_what_ends_a_sound`, `what_a_block_has_no_room_for_waits_in_order_for_the_next`, `a_note_on_turns_late_behind_full_blocks_and_stays_so_until_all_is_taken`, `what_found_no_room_before_an_activation_is_not_counted_after_it`, `a_sysex_is_whole_in_one_block_and_over_two`, `a_clone_on_another_thread_sends_to_the_same_processor`, `a_message_on_a_group_past_the_plugin_s_is_dropped_and_a_debug_build_says_so`, `a_send_on_the_audio_thread_panics`
- test `crates/host/src/boundary/queue.rs`: `packets_pushed_whole_go_in_together_or_not_at_all`, `a_push_that_leaves_slots_free_finds_no_room_in_them`, `packets_pushed_whole_go_round_the_end_of_the_slots`, `a_drain_stops_at_what_was_pushed_before_it_began`
- test `crates/host/src/boundary/loom_models.rs`: `loom_packets_pushed_whole_come_out_of_one_drain_side_by_side`, `loom_pushes_that_leave_a_slot_free_never_take_it_between_them`, `loom_packets_pushed_whole_into_a_full_queue_go_in_together_or_not_at_all`
- test `crates/host/tests/plugin.rs`: `a_midi_sender_is_refused_to_a_plugin_that_takes_no_midi`, `a_midi_sender_sends_on_each_group_that_the_plugin_declares_and_no_other`
- test `crates/host/tests/alloc_gate.rs`: `a_block_with_what_the_plugin_sent_does_not_allocate`

### D142. A learned controller and the plugin's MIDI

[Record section](decisions.md#d142-a-learned-controller-and-the-plugins-midi)

- `crates/learn/src/mappings.rs`: `Config::exclusive`, `Learn::commit`, `Learn::map`
- `crates/learn/src/audio.rs`: `LearnAudio::process`, `always_stays`
- `crates/learn/src/capture.rs`: `Offers::captures`, `Stager::captures`
- `crates/learn/src/table.rs`: `Table::matches`
- `crates/host/src/engine/process.rs`: `pieces`
- test `crates/learn/tests/exclusive.rs`: module, `a_mapped_control_change_is_removed_once_it_has_moved_its_target`, `a_mapped_nrpn_is_removed_with_both_bytes_of_its_value`, `a_mapped_note_s_note_on_is_removed_and_its_note_off_stays`, `a_mapping_on_one_channel_or_group_leaves_the_controller_on_every_other`, `several_mappings_and_two_on_one_controller_each_move_in_one_block`, `a_controller_of_a_ui_tier_target_or_a_run_time_parameter_is_removed`, `a_message_that_teaches_is_removed_and_so_is_each_one_until_the_poll_maps_it`, `a_message_that_no_target_learns_stays_while_one_is_armed`, `everything_else_stays_unchanged_and_in_order`, `a_pedal_taught_while_it_was_down_still_lifts`, `a_mapped_channel_mode_message_still_reaches_the_plugin`, `an_unmapped_controller_reaches_the_plugin_again`, `the_audio_side_of_a_later_activation_is_exclusive_too`, `no_block_beside_the_poll_that_maps_a_controller_lets_it_through`, `an_exclusive_learn_removes_what_a_model_says_and_moves_the_same_targets`
- test `crates/learn/tests/alloc_gate.rs`: `an_exclusive_learn_neither_allocates_nor_frees`
- test `crates/host/tests/learn.rs`: module, `a_plugin_that_makes_learn_exclusive_never_reads_the_controller_it_learned`
- test `crates/learn/src/capture/tests.rs`: `loom_a_controller_is_captured_or_mapped_in_every_block`
- test `crates/learn/src/table.rs`: `the_lookup_finds_what_a_scan_finds`
- test `crates/host/src/engine/process/tests.rs`: `an_exclusive_learn_s_controller_moves_its_parameter_and_never_reaches_the_processor`, `a_note_whose_note_on_an_exclusive_learn_removed_still_gets_its_note_off`

### D143. A remap

[Record section](decisions.md#d143-a-remap)

- `crates/learn/src/remap.rs`: module, `Remap`, `Fate`, `Play::event`, `Fates`
- `crates/learn/src/mappings/remaps.rs`: module, `Learn::played_by`, `Learn::set_reversed`, `Learn::reset`, `Learn::clashing`, `Learn::take_from_others`, `check`
- `crates/learn/src/mappings.rs`: `Config::remaps`, `Learn::register`, `Learn::arm`, `Learn::commit`, `Learn::check`, `Learn::target_for`, `Learn::publish`
- `crates/learn/src/mappings/session.rs`: `Learn::save`, `Learn::insert_entries`
- `crates/learn/src/saved.rs`: module, `REMAP`
- `crates/learn/src/audio.rs`: `LearnAudio::process`
- `crates/learn/src/capture.rs`: `Policy::captures`, `ArmWord`
- `crates/learn/src/table.rs`: `Table`
- `crates/learn/src/target.rs`: `TargetId::Remap`
- `crates/ump/src/lib.rs`: `EventList::retain_mut`
- `crates/host/src/plugin.rs`: `Plugin::REMAPS`
- `crates/host/src/parts.rs`: `Parts::midi_learn`
- `crates/host/src/editor.rs`: `EditorParts::remaps`
- `crates/host/src/typescript.rs`: `page_bindings`, `hooks`
- `crates/bridge/src/protocol.rs`: `RemapState`, `PageMessage::CancelLearn`, `PageMessage::LearnRemap`, `PageMessage::ForgetRemap`, `PageMessage::CancelLearnRemap`, `PageMessage::ReverseRemap`, `NativeMessage::Remap`
- `crates/bridge/src/dispatcher.rs`: `Learning::cancel`, `Learning::remaps`, `Dispatcher::teach_param`, `Dispatcher::teach_remap`, `Dispatcher::read_remaps`
- `crates/webview/src/native.rs`: `ParamLearn::remaps`, `ParamLearn::on_remap`, `ParamLearn::learn_or_cancel`, `remap_state`
- `page/src/client.ts`: `BoundRemap`, `bindRemap`
- `page/src/hooks.ts`: `useRemap`, `UseRemapResult`, `cancelLearning`
- `page/src/mocks.ts`: `MockRemap`, `remapState`
- `page/src/native.ts`: `isRemapState`
- test `crates/learn/tests/remaps.rs`: module, `until_one_is_taught_every_message_stays_as_it_is`, `a_taught_controller_becomes_the_remap_s_own_at_full_resolution_in_its_place`, `a_taught_nrpn_plays_at_14_bits_or_at_7_from_a_sender_of_high_bytes_alone`, `a_reversed_controller_plays_upside_down_to_both_ends`, `a_curve_changes_what_the_plugin_reads`, `the_remap_s_own_controller_plays_nothing_where_the_taught_one_listens`, `two_remaps_can_swap_controllers`, `a_remap_takes_its_controller_from_every_target_that_the_controller_drove`, `a_target_that_registers_again_takes_no_controller_back_from_a_remap`, `a_target_takes_a_controller_from_the_remap_that_it_played`, `a_remap_shares_its_own_controller_with_a_parameter_until_another_one_plays_it`, `an_exclusive_learn_keeps_a_remap_s_own_controller_for_the_parameter_that_learned_it`, `an_older_project_s_controller_drives_what_it_did_once_the_plugin_names_it_as_a_remap`, `a_pedal_that_teaches_something_else_comes_up_in_the_plugin`, `a_footswitch_that_is_no_piano_pedal_comes_up_in_the_plugin_too`, `what_teaches_a_remap_is_removed_and_the_next_one_plays_it`, `a_remap_learns_any_remap_s_controller_however_it_s_reserved_and_no_other_reserved_one`, `an_exclusive_learn_still_lets_a_remap_play`, `a_reversed_remap_stays_reversed_on_another_controller_until_it_is_reset`, `a_remap_that_nothing_plays_is_not_reversed_and_a_reset_takes_its_controller_back`, `a_bad_mapping_of_a_remap_is_refused_and_changes_nothing`, `two_remaps_of_one_key_are_refused`, `two_remaps_of_one_controller_are_refused`, `a_remap_plays_no_parameter_number_s_controller_and_no_channel_mode_message`, `a_remap_is_saved_under_a_key_of_its_own_and_loads_again`, `a_remap_reversed_or_reset_reaches_the_session_at_its_next_tick`, `a_saved_entry_that_a_remap_can_t_have_is_dropped_and_the_last_of_two_lands`, `a_project_whose_entries_clash_loads_the_same_whatever_their_order`, `the_plugin_reads_what_a_model_says`, `no_pedal_stays_down_in_the_plugin`
- test `crates/learn/tests/alloc_gate.rs`: `rewriting_a_remap_s_controllers_neither_allocates_nor_frees`
- test `crates/host/tests/learn.rs`: `a_controller_taught_to_a_remap_reaches_the_processor_as_the_remap_s_own`, `learn_takes_the_remaps_that_the_plugin_names_and_no_other`, `a_config_that_names_remaps_is_refused`
- test `crates/host/tests/values.rs`: `the_bindings_of_a_plugin_with_remaps_name_them_and_bind_their_hook`
- test `crates/host/src/vst3/tests/learn.rs`: `a_remap_s_controller_is_listed_for_the_host_and_plays_the_remap`
- test `crates/bridge/tests/learn_menus.rs`: `a_learn_cancelled_from_the_page_is_answered_with_the_controller_that_it_keeps`
- test `crates/bridge/tests/remaps.rs`: module, `a_snapshot_carries_each_remap_s_state_and_none_for_a_plugin_with_no_remaps`, `a_message_about_a_remap_reaches_learn_and_is_answered_with_the_remap_s_state`, `a_remap_that_loses_its_controller_to_another_reaches_the_page_at_the_tick`, `a_remap_that_changes_elsewhere_reaches_the_page_once_when_learn_says_that_one_did`, `a_remap_that_can_t_be_read_keeps_the_state_the_page_has_until_it_can`, `the_remaps_of_a_snapshot_taken_while_they_can_t_be_read_come_at_a_later_tick`, `a_message_about_a_remap_that_the_plugin_lacks_is_counted_and_unanswered`
- test `crates/webview/src/native.rs`: `a_page_teaches_reverses_and_forgets_a_remap`, `a_learn_that_ends_with_no_mapping_reaches_the_page`, `a_page_s_cancel_stops_learn_waiting_on_its_own_target_alone`, `a_page_keeps_its_remaps_while_the_plugin_holds_learn`, `a_controller_that_goes_from_one_target_to_another_reaches_the_page_for_both`, `a_plugin_with_learn_off_shows_each_remap_on_its_own_controller_and_teaches_none`
- test `page/test/useRemap.test.ts`: module, `shows no controller before the snapshot, and the remap's own after it`, `a control that mounts later shows the remap at once`, `follows each state that the plugin reports, and no other remap's`, `a state that repeats renders nothing`, `teaches, forgets, cancels and reverses the remap, in the order of the calls`, `a component that goes or changes its remap cancels the learn that it had armed`, `a hook whose key changes shows and teaches the new remap`, `a hook whose new key has no state shows none`, `a failed client shows its failure and sends nothing`
- test `page/test/useParam.test.ts`: `a component that goes or changes its parameter cancels the learn that it had armed`
- test `page/test/mocks.test.ts`: `gives a remap the state that the test names`

### D144. The audio thread's writes and the host

[Record section](decisions.md#d144-the-audio-threads-writes-and-the-host)

- `crates/params/src/host_events.rs`: module, `RELAY_IDLE_TICKS`, `HostQueue::relay`, `HostQueue::take_relayed`, `HostQueue::telling`, `Burst`, `Relayed`, `HostEventDrain::drain`, `HostEventDrain::drain_relayed`, `HostEventDrain::tick`, `HostEventDrain::end_bursts`, `HostEventDrain::finish`
- `crates/params/src/set.rs`: `AudioParams`, `AudioParams::edit`, `AudioParams::sync`, `AudioParams::learned_edit`, `AudioParams::relaying`, `AudioParams::write_own`
- `crates/learn/src/mappings.rs`: `Config::tell_host`, `Learn::set_tell_host`, `Learn::publish`
- `crates/learn/src/audio.rs`: `LearnAudio::process`
- `crates/learn/src/table.rs`: `Route::Told`
- `crates/host/src/engine/mod.rs`: `Engine::tell_host`, `Engine::end_relayed`, `Engine::controller_write`, `Engine::echoed_write`
- `crates/host/src/engine/automation.rs`: `Points::queue`, `Points::point`
- `crates/host/src/engine/timer_slot.rs`: `Engine::set_frame_run_loop`
- `crates/host/src/cabi/mod.rs`: `set`
- test `crates/params/tests/relay.rs`: module, `a_burst_is_one_gesture_with_the_newest_value_at_each_tick`, `a_learned_edit_is_told_only_when_it_changes_the_value`, `a_burst_that_begins_while_the_user_holds_the_parameter_is_not_told`, `a_burst_stops_telling_the_host_when_the_user_takes_hold_and_their_gesture_ends_it`, `a_finish_ends_the_burst_and_a_new_drain_hears_nothing_from_before_it`, `every_parameter_written_at_every_tick_is_told_once_at_each`, `a_parameter_written_again_leaves_the_others_in_the_ring`, `a_gesture_that_opens_with_no_write_stops_the_host_hearing_a_burst`, `a_controller_turned_a_step_a_third_of_a_second_stays_one_gesture`, `a_value_starts_the_burst_s_quiet_time_again`, `a_relayed_value_that_another_write_replaced_is_not_told`, `a_sync_from_the_audio_thread_is_no_gesture_and_asks_for_no_re_read`, `a_typed_parameter_is_edited_and_one_made_at_run_time_is_stored_untold`, `after_a_finish_a_burst_while_the_user_holds_the_parameter_is_not_told`, `ending_the_bursts_ends_the_gesture_that_the_host_hears_and_no_user_s`, `undo_records_none_of_it`, `the_host_hears_balanced_brackets_that_close_once_everything_rests`
- test `crates/params/src/host_events.rs`: `loom_a_relay_racing_a_drain_is_heard_with_each_newest_value`, `loom_two_writers_lose_no_parameter_in_a_ring_of_two`, `loom_a_drain_made_while_the_audio_thread_edits_leaves_the_ring_in_step`
- test `crates/host/src/engine/tests/relay.rs`: module, `a_learned_burst_is_one_gesture_with_the_snapped_value_at_each_tick`, `the_relay_stands_aside_while_the_user_holds_the_parameter`, `the_processor_s_own_edit_is_told_and_its_gesture_ends_after_a_deactivation`, `a_relayed_value_that_the_user_replaced_before_the_tick_is_not_told`, `a_burst_open_as_the_instance_is_destroyed_is_ended`, `the_c_interface_ignores_the_values_that_its_host_sends_back_during_a_burst`, `a_vst3_host_s_values_sent_back_during_a_burst_are_ignored`
- test `crates/host/src/vst3/tests.rs`: `a_burst_told_to_a_host_that_ticks_from_begin_edit_is_one_gesture`
- test `crates/learn/tests/dispatch.rs`: `a_learned_write_is_an_edit_to_the_host_only_when_learn_tells_it_and_one_made_at_run_time_never_is`
- test `crates/params/tests/alloc_gate.rs`: `relayed_edits_and_the_drains_that_tell_them_do_not_allocate`
- test `crates/learn/tests/alloc_gate.rs`: `dispatch_that_tells_the_host_neither_allocates_nor_frees`
- test `crates/host/tests/alloc_gate.rs`: `a_learned_write_that_the_host_hears_and_the_quiet_ticks_after_it_do_not_allocate`
- `crates/params/src/origin.rs`: `Origin`

### D145. A parameter's own text

[Record section](decisions.md#d145-a-parameters-own-text)

- `crates/params/src/decl.rs`: `ParamDecl::format`, `ParamDecl::parse`, `ParamDecl::with_format`, `ParamDecl::with_parse`, `same_format`, `same_parse`
- `crates/params/src/meta.rs`: `ParamDecl::format_real`, `ParamDecl::parse_real`
- `crates/params/src/declare.rs`: `FloatDecl::with_format`, `FloatDecl::with_parse`, `FloatDecl::declare`, `RunTime::store`
- `crates/params/src/set.rs`: `DeclError::TextNotContinuous`, `DeclError::UnitInText`, `ParamSetBuilder::check`, `unit_shown_once`
- `crates/params/src/text.rs`: module, `hertz`, `parse_hertz`, `milliseconds`, `parse_milliseconds`, `decibels`, `parse_decibels`, `strip_unit`, `ends_with_unit`
- `crates/host/src/cabi/mod.rs`: `text`, `parse`
- `crates/host/src/au/params.rs`: `string_from_value`, `value_from_string`
- `crates/midi/src/values.rs`: `key_name`, `parse_key_name`
- `crates/macros/src/lib.rs`: `OPTIONS`
- `crates/bridge/src/dispatcher.rs`: `text`
- `crates/host/src/au/test_host.rs`: `TestHost::text`, `TestHost::parse`
- `examples/eq/src/params.rs`: `frequency`
- test `crates/params/tests/text.rs`: module
- test `crates/params/tests/derive.rs`: `a_derived_struct_declares_what_the_one_written_by_hand_declares`, `a_mark_takes_a_closure_that_captures_nothing_as_its_format`
- test `crates/params/src/declare/derive_refusals.rs`: `FormatOnBool`, `ParseOnChoice`
- test `crates/params/src/declare/refusals.rs`: `ParseOnBool`, `FormatOnChoice`, `CapturingFormat`
- test `crates/midi/tests/key_name.rs`: module
- test `crates/host/src/engine/tests/text.rs`: module, `a_declaration_s_format_and_parse_are_what_the_host_shows_and_reads`, `a_format_or_a_parse_that_panics_is_a_fault_of_the_call_that_asked`
- test `crates/bridge/tests/dispatcher.rs`: `a_declaration_s_format_is_the_page_s_text_and_its_parse_reads_an_entry`
- test `examples/eq/tests/vst3.rs`: `a_frequency_shows_in_hertz_or_kilohertz_and_reads_either`
- test `examples/eq/tests/cabi.rs`: `a_frequency_shows_in_hertz_or_kilohertz_and_reads_either`

## The page

### B1. The page seeds after subscribing

[Record section](decisions.md#b1-the-page-seeds-after-subscribing)

- `crates/bridge/src/protocol.rs`: `PageMessage::Ready`, `NativeMessage::Snapshot`, `NativeMessage::Reject`
- `crates/bridge/src/dispatcher.rs`: `Dispatcher::ready`
- `page/src/client.ts`: `createClient`
- test `crates/bridge/tests/dispatcher.rs`: `a_ready_of_this_version_is_answered_with_every_parameter_and_value_in_order`, `a_ready_of_another_version_is_rejected_with_this_sides_version`
- test `page/test/client.test.ts`: `sends ready only after the listener is installed`, `repeats until a snapshot arrives`

### B2. A drag owns the control

[Record section](decisions.md#b2-a-drag-owns-the-control)

- `crates/bridge/src/dispatcher.rs`: module, `Dispatcher::write`, `Dispatcher::answer`, `Dispatcher::tick`
- test `crates/bridge/tests/dispatcher.rs`: `every_set_and_gesture_end_is_answered_changed_or_not`, `a_set_outside_a_drag_is_one_host_gesture_and_one_undo_step`, `two_gestures_on_one_parameter_reach_the_host_as_one`, `a_load_that_lands_mid_drag_reaches_the_page_at_the_drags_end`

### B3. The page is typed from the declarations

[Record section](decisions.md#b3-the-page-is-typed-from-the-declarations)

- `crates/bridge/src/typescript.rs`: `protocol`
- `crates/bridge/src/param_map.rs`: module, `param_map`, `string`
- `crates/standalone/src/page_bindings.rs`: `bindings`
- test `crates/standalone/src/page_bindings/tests.rs`: `the_bindings_hold_each_declaration_and_value`
- `crates/host/src/typescript.rs`: `page_bindings`
- `page/src/hooks.ts`: `createHooks`

### B4. Decoding never guesses

[Record section](decisions.md#b4-decoding-never-guesses)

- `crates/bridge/src/protocol.rs`: `PageMessage::decode`
- test `crates/bridge/src/protocol.rs`: `a_fractional_or_out_of_range_integer_is_rejected_not_truncated`, `unknown_fields_and_types_are_rejected`, `a_position_outside_0_to_1_is_refused_not_clamped`

### B5. A `ready` starts a new page session

[Record section](decisions.md#b5-a-ready-starts-a-new-page-session)

- `crates/bridge/src/dispatcher.rs`: `Dispatcher::ready`, `Dispatcher::end_session`, `Listed`
- test `crates/bridge/tests/dispatcher.rs`: `a_repeated_ready_mid_drag_closes_the_drag_once_and_answers_again`, `a_reject_ends_the_session_before_it_too`, `dropping_it_closes_the_gestures_the_page_left_open`, `an_ended_session_closes_its_gestures_and_posts_nothing_until_a_ready`

### M1. Menus: A menu is flat, renderer-neutral data: items with namespaced string ids and parent-id nesting, in contribution order, invoked by id, never by position.

[Record section](decisions.md#m1-to-m3-menus)

- `crates/bridge/src/protocol.rs`: `MenuItem`
- `page/src/menu.ts`: `ParamMenuItem`

### M2. Menus: Contributors are asked in registration order and append items only for targets they recognise.

[Record section](decisions.md#m1-to-m3-menus)

- test `crates/params/tests/snap.rs`: `the_step_count_is_the_number_of_values_snapping_reaches`
- `crates/webview/src/menus.rs`: `LEARN`, `FORGET`, `PAGE`, `answer`

### M3. Menus: Reset to default is a user edit inside one gesture (one host begin and end, one undo step), offered disabled when the value is already at its default.

[Record section](decisions.md#m1-to-m3-menus)

- `crates/webview/src/menus.rs`: `learn_items`, `runner`

## Properties the tests check

### property 1. Snapping is idempotent: a value snapped twice equals the value snapped once, for every kind.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/params/tests/snap.rs`: module, `snapping_twice_equals_snapping_once`, `snapping_inside_a_stepped_range_is_idempotent`

### property 2. One gesture: any writes inside one gesture give at most one step; it exists if and only if the final value differs from the value at open; undo gives the open value.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/params/tests/writes.rs`: `a_drag_back_to_its_start_makes_no_step`
- test `crates/undo/tests/enroll.rs`: module, `each_step_is_one_user_gesture_and_the_host_never_writes_one`, `a_plain_value_records_what_the_model_says`

### property 3. Transactions: one entry per outermost transaction that recorded anything; undoing it restores every touched value.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/undo/tests/transaction.rs`: module, `one_entry_per_outermost_transaction`

### property 4. Replay is pure: any sequence of undo, redo and jumps leaves the entry count unchanged, and the state after k applied steps is the same however k was reached.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/undo/tests/replay.rs`: module, `replay_is_pure`

### property 5. Edit after undo: the new step's before-value is the value after the undo.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/undo/tests/replay.rs`: `an_edit_after_undo_starts_from_the_undone_state`

### property 6. Host exclusion: with random host writes, program writes and gestures interleaved, the step count is the number of gestures with a net user change, and no host-written value is ever an after-value.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/undo/tests/enroll.rs`: `each_step_is_one_user_gesture_and_the_host_never_writes_one`

### property 7. No-op writes keep redo, NaN payloads included.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/undo/tests/enroll.rs`: `a_no_op_write_keeps_the_redo_nan_payloads_included`

### property 8. Host gesture balance: any interleaving of begins and ends on several controls reaches the host as balanced, non-overlapping begin and end pairs per parameter.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- `crates/params/src/host_events.rs`: `HostEventDrain`
- test `crates/params/src/host_events.rs`: `loom_a_drain_racing_a_gesture_hears_one_balanced_bracket`
- test `crates/params/tests/writes.rs`: module, `check_balanced`, `the_host_sees_balanced_brackets`

### property 9. Two surfaces, one dropped: the survivor follows every later host write (P15).

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/params/tests/watch.rs`: module, `every_watch_shows_what_the_model_says`

### property 10. Session: random restores, registrations and releases racing saves never lose a section, never save an older section after a newer one, and the last restore wins.

[Record section](decisions.md#7-properties-the-rust-tests-check)

- test `crates/session/tests/race.rs`: module

## Cited by the record, defined outside it

### C2. Edits reach the host right after each tick (cited in the VST3 exporter's decision).

Cited in the record's [D59
section](decisions.md#d59-the-shape-of-the-vst3-exporter).

- `adapters/juce/HaptoPluginProcessor.h`: module
- `crates/host/src/cabi/mod.rs`: module
- `crates/host/src/engine/mod.rs`: `Engine::tick`, `Engine::tell_host`
- `crates/host/src/plugin.rs`: `Plugin::idle`
- `crates/host/src/vst3/mod.rs`: module

### C4. A sync of many parameters through JUCE reaches the host as edits outside a gesture, which Cubase 16 records and Logic Pro 12.2 doesn't; to check with Pro Tools (cited in the JUCE adapter's decision).

Cited in the record's [D65
section](decisions.md#d65-what-a-host-sees-through-juce).

- `adapters/juce/HaptoPluginProcessor.cpp`: `PluginProcessor::onRestart`

### C5. MIDI crosses the C interface as UMP both ways, with the exporters' MIDI input (cited in the C interface's decision).

Cited in the record's [D62
section](decisions.md#d62-the-c-interface-for-the-juce-adapter).

- `crates/host/src/cabi/mod.rs`: module
