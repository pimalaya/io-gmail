---
cairn: tasks
change: coroutine-v2
---

# Tasks

## A. Read and snapshot

- [x] Read the briefs, io-free's core, io-http's exchange, layer and client, io-jmap's port (proposal, delta, tasks, send.rs, script.rs, client.rs), io-gmail's cairn/spec and src/
- [x] Snapshot master: 61 tests listed (59 unit and integration, the live `gmail` among them, ignored; 2 doc tests), clippy clean; CI runs pimalaya/nix's tests workflow plus the live Google job

## B. Core

- [x] `gmail_send`, the one exchange, `gmail_exchange` (status, redirect, `Retry-After`), the request builders `gmail_request`, `gmail_request_json`, `gmail_request_with`; `GmailUrlLog` for every logged or displayed URL
- [x] The 63 method coroutines as `async fn`s, converted by one script from master's structs (same arguments, same logs, `Builds the` docs read `Sends the`), `GmailFooBar::url` as `gmail_foo_bar_url`
- [x] `gmail_batch` and `gmail_batch_with_url`, one `HttpSend` each, the multipart writer and reader unchanged
- [x] `gmail_history_poll`, one round, `GmailHistoryPollEvent` (`Started`, `Diff`, `Expired`) carrying the next cursor, `GMAIL_HISTORY_POLL_INTERVAL`
- [x] `GmailMessageImportParams`: with `io`, `gmail_message_import` reached 8 arguments (clippy `too_many_arguments`)

## C. Client, tests, docs

- [x] `GmailClient`/`GmailClientAsync` written once by `gmail_client_methods!` (every REST method, `batch`, `history_poll`), `GmailClientStd` over io-http's `HttpClientStd`; `GmailClientError` with `http_send_error`, `send_error`, `api`
- [x] TLS features, `vendored` and `anyhow` removed; io-free, io-http, io-oauth (dev) and pimalaya-stream by git pins on `coroutine-v2`; the live CI job runs without `--features rustls-ring`
- [x] Scripted hosts: src/script.rs (unit tests) and tests/common.rs (`run` and `layered` through io-http's real layer over canned bytes, `script` answering `HttpSend`, `refused`)
- [x] Fuzz target on `gmail_batch`, a host answering its one `HttpSend`; 60 s of cargo-fuzz (783785 runs) clean
- [x] lib.rs header, README, AGENTS.md, CHANGELOG

## D. Fresh review fixes (2026-12-06)

- [x] `GmailClientError::http_send_error` gives `None` for a request refused before any byte of it was sent (io-http's new `HttpSendError::is_refused`), as io-jmap and io-msgraph do: the review saw `Some(Send(InvalidRequest(InvalidMethod)))` for a `GE T` method and `Some(UrlUnsupportedScheme)` for a batch to `ftp://`. Test first: `http_send_error_is_none_for_a_refusal` (tests/coroutines.rs), seen failing on the code before
- [x] `GmailSendError` has a hand-written `Debug` showing `UnexpectedRedirect`'s URL through `GmailUrlLog`, as io-msgraph's: the derived one printed `password: Some(..)` and the query. Test first: `redirect_returns_unexpected_redirect` (send.rs) now also checks the `Debug`, seen failing on the code before
- [x] tests/memory.rs: the second half takes its baseline with the response already live and bounds the peak by the raw size plus 64 KiB (`MAX_PEAK_HANDED`). Proved by mutation: with a `body.clone()` kept by `gmail_send`, and the first half's assertion turned off, the new second half fails (8389590 bytes against 4259840) where the old one passed
- [x] tests/common.rs `script` checks every canned response was asked, as src/script.rs does. Test first: `a_response_never_asked_fails_the_script` (tests/history_poll.rs, `should_panic`), seen failing on the code before
- [x] src/v1/history_poll.rs docs no longer name `GmailClientStd::history_watch`, which does not exist: the caller runs the next round, through the coroutine or the trait pair's `history_poll`, `GMAIL_HISTORY_POLL_INTERVAL` later
- [x] CHANGELOG: a 300, 304, 305 or 306 carrying a location now fails as `Api(status)`, no longer `UnexpectedRedirect`; `http_send_error` and the redacted `Debug`

## Notes on master's tests

- Kept: 58 of 59 under their names, every assertion on written bytes kept through io-http's real layer (`run`), a constructor's `Err` read as the coroutine failing with no request asked (`refused`). `run_batch` lost its `keep_alive` assertion, outputs carrying none. The memory test reads the 4 MiB message through io-http's layer by 16 KiB, and handed whole by a host answering `HttpSend` (it was read in one piece by master's coroutine).
- Removed: `completes_again_once_stopped`: a round keeps no state, so there is no completed watch to resume (delta, REMOVED "A completed watch stays completed").
- History poll tests run rounds: `reports_an_expired_cursor` runs a starting round then the expiring one, `takes_a_new_token_between_ticks` two rounds with two tokens (name kept).
- The live test (`gmail`, ignored, never run here) compiles against the client trait and io-oauth's `coroutine-v2` client; its `history_poll` scenario runs rounds with a 2 s sleep between them.
- Added: `starts_from_the_profile`, `keeps_the_cursor_when_the_listing_names_none` (tests/history_poll.rs); `request_is_asked_as_built`, `empty_success_body_reads_as_an_empty_object`, `redirect_returns_unexpected_redirect`, `redirect_without_location_returns_api_error`, `host_failure_returns_send_error`, `token_holding_a_control_character_is_refused` (send.rs); `a_method_runs_over_the_implementor`, `async_methods_are_send`, `http_send_error_tells_the_network_from_a_refusal` (client.rs); the lib.rs, client.rs and send.rs doc examples.

## Left for the controller and the owner

- [x] Fresh review (core and batch, history poll, client): its fixes are D above
- [ ] A per-coroutine `NetProfile`, as io-jmap left it: the coroutines ask with the default profile, a host serving several backends setting the profile of the one it runs.
- [ ] No std-client test against a loopback server: `GMAIL_API_BASE` and `GMAIL_BATCH_URL` are fixed `https` URLs, so `GmailClientStd` cannot reach a plain loopback server without a URL option the client does not have.
- [ ] The no_std check of `--no-default-features --features client` built for the host target only; no bare-metal target was built.
- [ ] Master's `// NOTE:` comment left in a file the port did not rewrite: src/v1/rest/messages.rs (one).
- [ ] Cargo.lock and fuzz/Cargo.lock were resolved against the local io-http, io-free, io-oauth and pimalaya-stream (the `--config` path overrides): re-lock against the git pins once the branches are pushed.
- [x] Fold the delta into the spec, log, archive

## Review findings left for the owner

- [x] Request bodies logged at trace by the crate itself: `trace!("message: {message:?}")` in src/v1/rest/messages/send.rs, insert.rs and import.rs prints the raw email, as `trace!("draft: {draft:?}")` in src/v1/rest/drafts/create.rs, update.rs and send.rs prints the draft with its raw message (found by the coherence review of 2026-12-06, missing from the log of this change), and src/v1/batch.rs's `trace!("requests: {requests:?}")` prints the inner requests with their bodies. Private content though not credentials, and the live CI job runs with `RUST_LOG=trace` (.github/workflows/tests.yml). Done 2026-12-06 (owner ruling: the trace rule stays, request bodies are never logged): the three message traces and the three draft traces removed or replaced by the draft id, the batch traced as id, method and body length per call, and the other body traces (labels, filters, send-as, delegates, forwarding addresses, watch, settings updates) removed or replaced by their id; tests/logs.rs pins it (cairn/log/2026-12-06-no-request-bodies.md)
- [ ] `cargo build --no-default-features --all-targets` fails: the targets of tests/ use io-http and the coroutines without requiring the `client` feature. The plain `--no-default-features` and `--features client` builds pass.
