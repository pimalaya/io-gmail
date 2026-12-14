---
cairn: tasks
change: two-level-tests
---

Carried out on 2026-12-14 (log cairn/log/2026-12-14-two-level-tests.md). Ruling 10 settled Q6: the H rows stay in tests/ on the one hand driver.

- [ ] Owner rulings on the questions of proposal.md still open: Q2 (memory test: the hand-driven half kept, the `layered` half gone either way), Q3 (`a_command_addresses_the_mailbox_owner_with_the_credential` rewritten by hand on `GmailSession::run` meanwhile, set `GMAIL_USER_ID` in CI or keep it), Q5 (`gmail_batch_with_url` doc untouched), Q6 local (the 3 batch refusals kept H). Q4 needed no ruling: the check compiles over any runner implementing `GmailRunAsync`, no module named.
- [x] Record the test counts per binary before the change (83 in tests/: coroutines 37, batch 20, client 11, history_poll 12, logs 1, memory 1, gmail 1 ignored; 0 in src/; doc tests 1 run and 5 ignored)
- [x] Delete the D rows (tests/coroutines.rs 4, tests/client.rs 3, tests/history_poll.rs 1); `a_command_addresses_the_mailbox_owner_with_the_credential` rewritten by hand instead, pending Q3
- [x] Rewrite the 34 U rows as pure unit tests in the file of the function they pin (39 tests in src/: `reads_setting_values_it_does_not_know` split over 4 files, `no_error_message_repeats_its_source` over 3)
- [x] Rewrite the by-hand F rows on the hand driver: tests/coroutines.rs 7 (`deletes_label` kept by hand beside its live assertion), tests/batch.rs 2, tests/client.rs 2 over io-net's vocabulary
- [x] `async_commands_are_send`: a generic check over any runner implementing `GmailRunAsync`, each future coerced to `dyn Send`
- [x] H rows left in tests/ with tests/scripted/mod.rs reduced to the hand driver; `refuses_invalid_write_calls` reads the boundary from a hand-driven request instead of its fake run
- [x] tests/logs.rs (G): the 18 write coroutines driven by hand, alone in its binary
- [x] tests/memory.rs (G): the `layered` half dropped, the hand-driven half kept, alone in its binary
- [x] Delete tests/scripted/net.rs and the fake part of tests/scripted/mod.rs (catalogues, `run`, `layered`, wire byte builders)
- [x] tests/gmail.rs (I): label delete asserted then read back as gone (gap 1), `gmail_send` and `gmail_batch` through `GmailSession::run` with a per-part 404 (gap 2), a missing message (404) and a taken label name (409) (gap 3), the read-only settings (gap 4, delegates left out: listing them needs domain-wide delegation, which a hand-minted token lacks). Written, not run locally: CI runs them after the push
- [ ] Gap 5 (async live run): blocked, io-net-std serves no `ServeAsync`
- [ ] Gaps 6 and 7: left (no connect counter on io-net-std's module; `GMAIL_USER_ID` in CI waits on Q3)
- [ ] src/v1/batch.rs: reword or narrow `gmail_batch_with_url` as ruled (Q5)
- [x] Gate: fmt, clippy (all features, defaults, none), tests (all features, defaults), deny, cairn/verify.sh
- [x] AGENTS.md and CONTRIBUTING.md name the two levels; no public change, no CHANGELOG entry
- [x] Fold into cairn/spec/testing.md (rewritten) and cairn/spec/client.md (scenarios re-pointed), log cairn/log/2026-12-14-two-level-tests.md
- [ ] Archive once the open questions are ruled

## D covers

| Row | Covering repository and test |
|---|---|
| tests/coroutines.rs `gets_profile` | io-gmail tests/gmail.rs `gmail` (step `profile`) |
| tests/coroutines.rs `lists_labels` | io-gmail tests/gmail.rs `gmail` (step `labels`) |
| tests/coroutines.rs `creates_label_with_visibilities` | io-gmail tests/gmail.rs `gmail` (step `labels`, patch) |
| tests/coroutines.rs `updates_label_with_patch` | io-gmail tests/gmail.rs `gmail` (step `labels`) |
| tests/client.rs `commands_lent_one_session_share_its_connection` | io-http tests/layer.rs `reuse_probe_asks_a_zero_timeout` |
| tests/client.rs `a_history_poll_round_surfaces_a_stream_failure` | io-http tests/layer.rs (lost read mapped to `HttpSendError::Net`), io-gmail tests/client.rs `http_send_error_tells_the_network_from_a_refusal` |
| tests/client.rs `a_command_runs_on_an_async_catalogue` | io-random-std tests/random.rs `a_library_command_runs_on_an_async_catalogue`, io-free tests/app_async.rs `an_async_catalogue_runs_a_fronted_connect` (also io-random-std tests/random.rs, same name) |
| tests/client.rs `generic_coroutines_run_through_the_session` (F, integration) | io-gmail tests/gmail.rs `gmail` (step `caller_coroutines`) |
| tests/history_poll.rs `a_response_never_asked_fails_the_script` | none needed: it pinned the hand driver itself |
| tests/memory.rs, `layered` half | io-http tests/alloc.rs `layer_body_held_once` |
