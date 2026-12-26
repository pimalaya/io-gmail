---
cairn: change
id: two-level-tests
status: active
created: 2026-12-14
---

# Two-level tests

## Why

GUIDELINES tests-002 and the owner's rulings of 2026-12-14 (io-free cairn/changes/family-two-level-tests, rulings 1 to 9 and its correction): a crate tests on two levels. Unit tests live in src/, touch no network and drive a coroutine by hand. Integration tests live in tests/ and run production code through the public API against real implementations: here the Google test account (pimalaya.org Workspace). A hand-written peer or a module standing in for the network inside an `app!` catalogue is a fake and goes. A test installing a process-global instrument stays in tests/, alone in its binary, and drives its coroutine by hand.

This revision replaces the inventory written earlier on 2026-12-14, before rulings 2, 5, 6, 8 and 9 and before the correction. Its main change: tests/scripted/ holds two different things, read from the code rather than its name:

- a hand driver (tests/scripted/mod.rs `script`, `refused`, `Run`, the `HttpOutput` and `HttpResponse` builders, `wire`, `name`, `kind`, `IO`; lines 30-31, 76-214 and 283-302, 161 lines): a `Pump` over `Http` resumed by the test, each yield answered in process with a canned reply, no socket and no host module. A test using it is H, a unit test that happens to live in tests/;
- a fake (tests/scripted/mod.rs `blocking` and `futures` catalogues, `run`, `layered`, lines 33-74, plus the wire byte builders `json_response`, `empty_response`, `http_response`, `batch_response`, `batch_part`, lines 216-281; tests/scripted/net.rs `NetCanned`, 98 lines): a net module serving canned bytes inside an `app!` catalogue, under io-http's real layer. A test using it is F, or U or D when what it pins is a pure function or is covered elsewhere.

This change is the inventory and the plan; it changes no code.

## What

### Summary

| Category | Count | Target |
|---|---|---|
| D, duplicate | 9 | delete |
| U, unit | 34 | a pure unit test of the named function, in its file (14 of them run through the fake today) |
| H, hand driver in tests/ | 24 | stays or moves to src/ per Q6; helper tests/scripted/mod.rs `script`/`refused`, 161 lines |
| F, fake module | 13 | rewritten by hand (11), as integration on the Google account (1), or a compile-time check or deleted (1) |
| C, coroutine by hand | 0 | none: the tests that went through the fake are F |
| O, orchestration | 0 | none (library) |
| P, policy | 0 | none: the retry advice is already pure (`GmailApiError::is_retryable`, `is_rate_limited`), counted as U |
| G, global instrument | 2 | stay in tests/, alone in their binaries; both run through the fake today and need rewriting by hand |
| I, integration | 1 | keep (tests/gmail.rs, Google account) |
| K, keep otherwise | 0 | none |
| Total | 83 | |

| tests/ file | Tests | D | U | H | F | G | I |
|---|---|---|---|---|---|---|---|
| tests/coroutines.rs | 37 | 4 | 18 | 8 | 7 | 0 | 0 |
| tests/batch.rs | 20 | 0 | 14 | 4 | 2 | 0 | 0 |
| tests/client.rs | 11 | 4 | 2 | 1 | 4 | 0 | 0 |
| tests/history_poll.rs | 12 | 1 | 0 | 11 | 0 | 0 | 0 |
| tests/logs.rs | 1 | 0 | 0 | 0 | 0 | 1 | 0 |
| tests/memory.rs | 1 | 0 | 0 | 0 | 0 | 1 | 0 |
| tests/gmail.rs | 1 | 0 | 0 | 0 | 0 | 0 | 1 |

Unit tests in src/ today: 0. Doc tests: 1 run (src/lib.rs), 5 `ignore`, untouched. The fuzz target (fuzz/fuzz_targets/batch.rs) carries its own pump; it is neither src/ nor tests/ and stays.

### The live suite

tests/gmail.rs `gmail` (ignored by default, run by CI on the pimalaya.org Workspace account through a service account with domain-wide delegation) runs every step on one `app!` catalogue over io-net-std and one `GmailSession`: profile get; labels list, create, get, update, patch (with list and message visibilities); message send with an attachment, get (full), attachment get, modify (add, remove label), list (`q`, `maxResults`, `includeSpamTrash`), trash, untrash; thread modify, list, get, trash, untrash, delete; message insert, import, history list (`messageAdded`), batch modify, delete, batch delete; history poll (`Started`, then `Diff` rounds until the added then removed message shows); draft create, get (raw), list, update, delete, send. Cleanup deletes drafts, messages, history-found leftovers and the label, reporting failures instead of failing. Left out on purpose: settings, filters, delegates, send-as, forwarding addresses, `watch`/`stop`.

### tests/coroutines.rs

| Test | Cat | Helper | Reason | Target |
|---|---|---|---|---|
| `gets_profile` | D | fake | the live suite reads the profile and checks its address and history id | delete; tests/gmail.rs `gmail` (step `profile`) |
| `lists_labels` | D | fake | the live suite lists labels | delete; tests/gmail.rs `gmail` (step `labels`) |
| `creates_label_with_visibilities` | D | fake | the live suite patches both visibilities and reads them back | delete; tests/gmail.rs `gmail` (step `labels`, patch) |
| `rejects_empty_label_name` | H | `refused` | the coroutine refuses before its first request | `gmail_label_create`, src/v1/rest/labels/create.rs if moved |
| `refuses_tokens_holding_control_characters` | H | `refused` | the coroutine refuses the token, its message holding no part of it; overlaps the U `token_holding_a_control_character_is_refused` | `gmail_profile_get`; merge with the U row if moved |
| `updates_label_with_patch` | D | fake | the live suite patches the label | delete; tests/gmail.rs `gmail` (step `labels`) |
| `deletes_label` | F | fake | the live suite deletes its label only in a cleanup that reports, never fails | integration: make the cleanup's label delete assert (gap 1), then delete; fallback by hand: `gmail_label_delete` answered a 204 |
| `surfaces_api_errors` | F | fake | a 403 answer reads as `Api` with its status and message | by hand: `gmail_send` (src/v1/send.rs) answered a 403 JSON response |
| `parses_error_envelope` | U | fake | pure parsing | `parse_api_error` in src/v1/send.rs |
| `falls_back_when_message_missing` | U | fake | pure parsing | `parse_api_error` |
| `handles_non_json_error_body` | U | fake | pure parsing | `parse_api_error` |
| `summarizes_non_json_error_bodies` | U | fake | pure parsing | `parse_api_error` (`summarize_body`) |
| `reads_label_values_it_does_not_know` | U | fake | serde of unknown enum values, the coroutine only carries them | `GmailLabel` deserialisation in src/v1/rest/labels.rs |
| `reads_setting_values_it_does_not_know` | U | none | pure serde | the settings types, split by file: src/v1/rest/settings.rs, settings/filters.rs, settings/send_as.rs, settings/forwarding_addresses.rs |
| `refuses_to_write_back_a_value_it_does_not_know` | H | `refused` | serialising an `Unknown` fails before the first request | `gmail_label_update`, src/v1/rest/labels/update.rs if moved |
| `keeps_the_delay_to_retry_after` | F | fake | `gmail_exchange` prefers the `Retry-After` header to the envelope's delay | by hand: `gmail_send` answered 429 responses with and without the header and `RetryInfo` |
| `round_trips_raw_messages` | U | none | pure codec | `encode_raw`, `decode_raw` in src/v1/rest/messages.rs |
| `decodes_padded_and_wrapped_raw_messages` | U | none | pure codec | `decode_raw` |
| `refuses_raw_messages_outside_base64url` | U | none | pure codec | `decode_raw` |
| `keeps_google_error_codes` | U | fake | envelope parsing and the throttle decision | `GmailApiError::parse`, `is_rate_limited`, `is_retryable` in src/v1/send.rs |
| `tells_rate_limits_from_daily_quota` | U | fake | the throttle and retry decisions over parsed envelopes | `GmailApiError::parse`, `is_rate_limited`, `is_retryable` (the 503 case with `method: "GET"` set) |
| `a_5xx_is_worth_sending_again_only_to_a_safe_method` | F | fake | `gmail_exchange` stamps the request's method on the error | by hand: `gmail_send` answered 503 to a GET and to a DELETE, 429 to a DELETE |
| `lists_account_messages` | F | fake | the query written (page token included, which the live suite never sends) and the page read | by hand: `gmail_message_list` (src/v1/rest/messages/list.rs), the URL of its `HttpSend`, then a 200 |
| `lists_messages_without_parameters_on_a_bare_query` | F | fake | the bare `?` of an empty listing | by hand: `gmail_message_list`, the URL of its `HttpSend` |
| `lists_account_history` | F | fake | the repeated `historyTypes` query and the four record kinds read | by hand: `gmail_history_list` (src/v1/rest/history/list.rs) |
| `tells_expired_history_cursor` | U | fake | a 404 envelope reads as an expired cursor | `GmailSendError::is_history_expired` over `GmailSendError::Api(GmailApiError::parse(404, ..))` |
| `http_send_error_is_none_for_a_refusal` | U | fake | the refusal is io-http's (its tests/layer.rs `invalid_request_opens_no_connection`); io-gmail only maps it | `GmailSendError::http_send_error` over the `HttpSendError` built as the layer builds it |
| `empty_and_dot_segments_are_refused` | U | none | pure | `gmail_api_url` in src/v1/send.rs |
| `segments_the_url_would_alter_are_refused` | U | none | pure | `gmail_api_url` |
| `each_segment_stays_one_path_segment` | U | none | pure | `gmail_api_url` |
| `request_is_asked_as_built` | H | `script` | the request yielded is the one built, with its headers | `gmail_send` |
| `empty_success_body_reads_as_an_empty_object` | H | `script` | 204 and empty 200 read as `{}` | `gmail_send` |
| `redirect_returns_unexpected_redirect` | H | `script` | a 302 is a value, its URL redacted in `Display` and `Debug` | `gmail_send` |
| `redirect_without_location_returns_api_error` | H | `script` | a 3xx without location reads as its status | `gmail_send` |
| `host_failure_returns_send_error` | H | `script` | a host failure surfaces as `Send` | `gmail_send` |
| `token_holding_a_control_character_is_refused` | U | none | pure | `gmail_request` / `gmail_authorization` in src/v1/send.rs |
| `smtp_msa_keeps_its_password_out_of_its_debug_output` | U | none | pure `Debug` | `GmailSmtpMsa` in src/v1/rest/settings/send_as.rs |

### tests/batch.rs

`run_batch` (tests/batch.rs:100) runs `gmail_batch` through the fake's `run`; the U rows reading through it pin the request built and the multipart parsed, both pure.

| Test | Cat | Helper | Reason | Target |
|---|---|---|---|---|
| `writes_one_http_part_per_call` | U | fake | the outer request is built before any exchange | `gmail_batch_request` in src/v1/batch.rs |
| `reads_every_answer` | U | fake | pure multipart parsing | `parse_responses` in src/v1/batch.rs |
| `matches_answers_out_of_order` | U | fake | pure | `parse_responses` |
| `keeps_each_call_error` | U | fake | pure, with the per-call error decisions | `parse_responses`, `GmailBatchResponseError::is_retryable`, `is_rate_limited`, `is_not_found` |
| `a_5xx_part_is_worth_sending_again_only_to_a_safe_method` | U | fake | the method of each call stamped on its error | `parse_responses` with GET, DELETE and POST calls |
| `reads_bare_lf_answers` | U | fake | pure | `parse_responses` |
| `reads_quoted_boundary_and_preamble` | U | fake | pure | `multipart_boundary`, `parse_responses` |
| `reads_any_get_call` | U | fake | the GET line written and its answer read | `GmailBatchRequest::get`, `gmail_batch_request`, `parse_responses` |
| `drops_the_fragment_of_a_get_call` | U | none | pure | `GmailBatchRequest::get` |
| `stops_reading_parts_past_twice_the_calls` | U | fake | pure | `parse_responses` (`MAX_PARTS_PER_REQUEST`) |
| `keeps_each_call_retry_delay` | U | fake | pure | `parse_responses` (a part's `Retry-After`) |
| `surfaces_outer_errors` | F | fake | the outer 401 reads through the exchange | by hand: `gmail_batch_with_url` answered a 401 JSON response |
| `refuses_non_multipart_answers` | F | fake | a 200 that is no multipart fails the batch | by hand: `gmail_batch_with_url` answered a JSON 200 |
| `refuses_invalid_batches` | H | `refused` | checked before any request; `validate` is pure, a U rewrite is possible | `gmail_batch` |
| `refuses_fragment_in_request_path` | H | `refused` | as above | `gmail_batch` |
| `refuses_tokens_holding_control_characters` | H | `refused` | as above | `gmail_batch` |
| `writes_message_writes` | U | fake | the write parts written | `gmail_batch_request` over the five write builders |
| `reads_an_answer_per_write` | U | fake | pure | `parse_responses` (a 204 part reads as `{}`) |
| `refuses_invalid_write_calls` | H | `refused`, once the fake | ambiguous: hand driven, except one fake run to learn the boundary, which the private `BOUNDARY` gives in src/ | `gmail_batch`, `validate`, `GmailBatchRequest::message_modify`; drop the fake run |
| `a_batch_call_keeps_its_body_out_of_its_debug_output` | U | none | pure `Debug` | `GmailBatchRequest` |

### tests/client.rs

| Test | Cat | Helper | Reason | Target |
|---|---|---|---|---|
| `a_command_addresses_the_mailbox_owner_with_the_credential` | D | fake catalogue | every live command authenticates with the session credential against its `user_id` | delete; tests/gmail.rs `gmail`, see question 3 |
| `commands_lent_one_session_share_its_connection` | D | fake catalogue | connection reuse is io-http's layer | delete; io-http tests/layer.rs `send_reuses_the_connection_of_its_origin` |
| `a_command_connects_with_the_session_profile` | F | fake catalogue | the session stamps its profile on every request | by hand: `GmailSession::run` (src/v1/client.rs) over io-net's vocabulary, its first yield a `NetConnect` carrying `NetProfile(3)` |
| `a_refused_argument_opens_nothing` | F | fake catalogue | a refused argument completes the run before any network request | by hand: `GmailSession::run` around `gmail_label_list` with user id `..`, complete at its first resume |
| `a_history_poll_round_surfaces_a_stream_failure` | D | fake catalogue | the mapping of a lost read is io-http's, its surfacing by the poll is `http_send_error_tells_the_network_from_a_refusal` | delete; io-http tests/layer.rs and the H row below |
| `generic_coroutines_run_through_the_session` | F | fake catalogue | `gmail_send` on a caller's request and `gmail_batch` through `GmailSession::run` never run live | integration: a live step in tests/gmail.rs (gap 2), then delete |
| `a_command_runs_on_an_async_catalogue` | D | fake catalogue | the async command is generated by io-free's `run_traits!` | delete; io-free tests/run_traits.rs `a_library_command_runs_on_an_async_catalogue` |
| `async_commands_are_send` | F | fake async catalogue | a compile-time property; names its futures on the fake `futures::App` | a generic `assert_send` over any runner implementing `GmailRunAsync`, or delete and rely on `run_traits!`, see question 4 |
| `session_debug_hides_its_credential` | U | none | pure `Debug` | `GmailSession` |
| `http_send_error_tells_the_network_from_a_refusal` | H | `script` | each coroutine surfaces the host's failure unchanged, and a Gmail 403 as none | `gmail_label_list`, `gmail_history_poll`, `gmail_batch` |
| `no_error_message_repeats_its_source` | U | none | pure `Display` and `source` | `GmailSendError`, `GmailBatchResponseError`, `GmailHistoryPollError`, one test per file |

### tests/history_poll.rs

Every row but the last goes through `round` (tests/history_poll.rs:25), a wrapper over `script`, or through `refused`.

| Test | Cat | Helper | Reason | Target |
|---|---|---|---|---|
| `starts_from_the_profile` | H | `script` | spec scenario "A watch from scratch" | `gmail_history_poll` (src/v1/history_poll.rs) |
| `reports_an_expired_cursor` | H | `script` | a 404 listing re-baselines | `gmail_history_poll` |
| `skips_a_message_gone_since_it_was_listed` | H | `script` | failure path | `gmail_history_poll` |
| `stops_on_a_failed_message_fetch` | H | `script` | failure path | `gmail_history_poll` |
| `stops_on_a_profile_without_history_id` | H | `script` | failure path | `gmail_history_poll` |
| `stops_on_a_repeated_page_token` | H | `script` | loop guard | `gmail_history_poll` |
| `stops_past_the_page_limit` | H | `script` | loop guard | `gmail_history_poll` |
| `resumes_from_a_stored_cursor` | H | `script` | spec scenario "A cursor stored from the last diff" | `gmail_history_poll` |
| `keeps_the_cursor_when_the_listing_names_none` | H | `script` | edge of the answer | `gmail_history_poll` |
| `refuses_to_resume_from_an_empty_cursor` | H | `refused` | refused before any request | `gmail_history_poll` |
| `takes_a_new_token_between_ticks` | H | `script` | the live suite keeps one token for the run | `gmail_history_poll` |
| `a_response_never_asked_fails_the_script` | D | `script` | pins the hand driver itself, no crate behaviour | delete |

### tests/logs.rs and tests/memory.rs (ruling 9)

| Test | Cat | Helper | Today | Target |
|---|---|---|---|---|
| tests/logs.rs `no_request_body_is_logged` | G | fake `run` | a capturing `log::set_logger`; the 18 write coroutines run through the fake | stays alone in tests/logs.rs; rewritten by hand: each coroutine resumed once, up to its first `HttpSend`, the log lines read then |
| tests/memory.rs `reads_a_raw_message_within_twice_its_size` | G | fake `layered`, then `script` | a counting `#[global_allocator]`; first half reads 16 KiB chunks through io-http's layer on the fake, second half hands the response whole by hand | stays alone in tests/memory.rs; the first half goes (io-http tests/alloc.rs `layer_body_held_once` covers the layer), the hand-driven half stays, see question 2 |

### tests/gmail.rs

| Test | Cat | Real thing | Target |
|---|---|---|---|
| `gmail` | I | Google pimalaya.org Workspace account | keep; extend per the gaps |

### Test-only code

In production files:

| Where | Lines | What | Removing it needs |
|---|---|---|---|
| src/v1/batch.rs | 372-373 (2) | the doc of `gmail_batch_with_url` names "a test server" as a purpose | rewording the doc (another host only), or making `gmail_batch_with_url` private (no family crate calls it; its only outside callers are tests/coroutines.rs `http_send_error_is_none_for_a_refusal` and tests/batch.rs F rows), see question 5 |

No `#[cfg(test)]` item, test-only constructor, constant or in-memory backend exists in src/.

In tests/, fakes:

| Where | Lines | What |
|---|---|---|
| tests/scripted/net.rs | 1-98 (98) | `NetCanned`, a canned net module served inside an `app!` catalogue |
| tests/scripted/mod.rs | 33-74 (42) | `blocking` and `futures` catalogues over `NetCanned`; `run` and `layered`, io-http's layer over them |
| tests/scripted/mod.rs | 216-281 (66) | wire byte builders feeding `NetCanned` (`json_response`, `empty_response`, `http_response`, `batch_response`, `batch_part`) |

In tests/, hand driver (not a fake, place per Q6): tests/scripted/mod.rs 30-31, 76-214, 283-302 (161 lines), plus the module header 1-28.

### Integration gaps (ruling 8)

All on the Google pimalaya.org Workspace account the live suite already uses.

1. `gmail_label_delete` is only exercised by a cleanup that reports its failures: assert the label delete (and the draft and message deletes the suite already does as steps stay as they are).
2. `gmail_batch` (the multipart endpoint) and `gmail_send` on a caller's request through `GmailSession::run`: a live step running a GET through `gmail_send` and a `gmail_batch` (metadata get, then delete, of a tagged message).
3. Error answers from the real API: a get of a message id that does not exist (404, `is_not_found`), a label create with a name already taken (409), a batch with one missing id among good ones (per-part 404). None is tested against Google today.
4. Read-only settings: `gmail_settings_*` gets, filters list, send-as list, forwarding addresses list, delegates list (read only on the test mailbox; writes stay out on purpose).
5. The async commands at run time: the live suite on an `app_async!` catalogue for at least the profile get and a label round trip. Blocked today: io-net-std serves no `ServeAsync`, so no live async catalogue exists; until it does, io-free tests/run_traits.rs is the only cover.
6. `GmailSession` connection reuse: two commands on one session against Google, checking one connect (io-net-std's module has no counter; needs a check on what the session exposes, otherwise left to io-http).
7. `user_id` addressing: run the suite with `GMAIL_USER_ID` set to the account's address (domain-wide delegation), see question 3.

Left uncovered on purpose: `watch`/`stop` (needs a Pub/Sub topic), an expired history cursor (Google expires them after about a week; the H rows cover it).

### Spec

cairn/spec/testing.md is rewritten: unit tests in src/ driving the coroutines by hand (or in tests/ per Q6), the global-instrument tests alone in their binaries, the live suite as the integration level, no canned net module. Its current text also holds a stale second paragraph contradicting the first. cairn/spec/client.md: the scenario "Two commands, one connection" points at io-http's layer test, "A connection lost under a history poll round" is restated on `HttpSendError::Net` answered to the poll by hand.

## Questions for the owner

1. Q6 (family): the 24 H rows already drive their coroutine by hand through tests/scripted/mod.rs `script` and `refused`. Move them to src/ (driver copied per test module or kept once in the crate), or leave them in tests/ with the hand driver as their only helper? The fake part of tests/scripted/ goes either way.
2. tests/memory.rs: keep only the hand-driven half (a 4 MiB raw message handed whole adds only the parsed message), or drop the test, relying on io-http tests/alloc.rs for the layer? `gmail_send` parses from `&response.body` without a copy today; the test pins that no second copy appears.
3. `a_command_addresses_the_mailbox_owner_with_the_credential`: the command glue passing `session.user_id` is covered live only for `me` unless CI sets `GMAIL_USER_ID` to an address. Set it in CI (gap 7), or keep a by-hand test of `GmailSession::run`?
4. `async_commands_are_send` needs a runner type to call `GmailRunAsync` on; if a generic bound cannot name the futures, the only runner left is a catalogue with a net module, which is a fake. Drop it and rely on io-free's `run_traits!`, or keep the compile-time check with a net module that is never served (only its type is named)?
5. `gmail_batch_with_url`: reword its doc and keep it public, or make it private?
6. The 3 batch refusal H rows (`refuses_invalid_batches`, `refuses_fragment_in_request_path`, `refuses_tokens_holding_control_characters`) could instead be pure U tests of `validate`; the plan keeps them H (they pin that the coroutine asks nothing), say if U is preferred.
