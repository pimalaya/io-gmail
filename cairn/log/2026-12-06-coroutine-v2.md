---
cairn: log
change: coroutine-v2
landed: 2026-12-06
---

# io-gmail on io-free, over io-http's exchange request

The owner ruled on 2026-12-05 (io-free cairn/changes/family-migration, "Owner rulings, 2026-12-05 evening") that every Pimalaya protocol crate moves to io-free, one coroutine model per crate. io-gmail drove its own state machines (`GmailCoroutine::resume`, `GmailYield::WantsRead/WantsWrite`, `gmail_try!`) over io-http 0.9's `Http11Send`: 63 method coroutines wrapping one `GmailSend`, a batch driving `Http11Send` itself, and a history poll that was an infinite coroutine yielding `WantsSleep` between ticks. Its std client wrapped one boxed stream to `gmail.googleapis.com`, so the batch endpoint (`www.googleapis.com`) needed a stream of the caller's own.

## What landed

- Every method coroutine is a plain `async fn` named after its old struct in snake case (`GmailLabelGet` gives `gmail_label_get`), taking `Io<V>` then the arguments of the old `new`, bounded by `Yields<HttpSend>` only; `GmailFooBar::url` became `gmail_foo_bar_url`. The 63 were converted by one script from the old structs, same arguments and same logs. `gmail_message_import` takes `GmailMessageImportParams`, having reached 8 arguments with `io`. A constructor's refusal is now the coroutine failing before any request is asked.
- One exchange, `gmail_send`, sends a request built by `gmail_request`, `gmail_request_json` or `gmail_request_with` as one `HttpSend` with the default `NetProfile`, and parses its 2xx body or Gmail's error envelope; the batch shares its status, redirect and `Retry-After` handling (`gmail_exchange`). Outputs lost `keep_alive` and `GmailSendOutput`: connections are the host's. No request sets `Host` by hand any more.
- A redirect comes back as a value (`HttpRedirect::from_response`) and fails with `UnexpectedRedirect(url)`, shown without userinfo, query or fragment in its message and in a hand-written `Debug`. The old code failed any 3xx carrying a location with `UnexpectedRedirect`; a 300, 304, 305 or 306 now reads as `Api(status)`, none of them being a redirect under io-http's rules.
- The receive buffer is the host's: the old requirement that `GmailSend` drop the bytes buffered past the response before parsing has no object left, and gave way to one bounding what `gmail_send` holds while it parses (its body alone).
- `gmail_batch` and `gmail_batch_with_url` stay one `HttpSend` each, the multipart writer and reader unchanged.
- The history poll is one round per call, `gmail_history_poll(io, auth, user_id, mailbox, history_id)`, giving `GmailHistoryPollEvent` (`Started`, `Diff`, `Expired`) with the cursor of the next round. The old `new` (profile, then a sleep before the first tick) is a round without a cursor, whose sleep is now the caller's; the old `resume_from` and each tick are a round with one. The caller waits `GMAIL_HISTORY_POLL_INTERVAL` (30 s) between rounds, a coroutine asking no clock. A round keeping no state, `GmailHistoryPollError::Completed` went, and the tick requirements became round requirements.
- `GmailClient` and `GmailClientAsync`, written once by `gmail_client_methods!` (every REST method, `batch`, `history_poll`), each require `run`; `GmailClientStd` implements them over io-http's `HttpClientStd`, its layer keeping one connection per origin over pimalaya-stream's `NetHost`, reads bounded by `GMAIL_READ_TIMEOUT` (30 s, the old stream read timeout). `GmailClientError::http_send_error` gives the network failure, `None` for Gmail's own errors and for a request refused before any byte was sent, as io-jmap and io-msgraph give it.
- The TLS features (`rustls-ring`, `rustls-aws`, `native-tls`, `vendored`) and `anyhow` went: the application enables a provider on pimalaya-stream. `default` is `client` and `std`. io-free, io-http, io-oauth (dev) and pimalaya-stream come by `[patch.crates-io]` git pins on their `coroutine-v2` branches; the live CI job runs without `--features rustls-ring`.
- lib.rs header, README, AGENTS.md and CHANGELOG follow; the fuzz target drives `gmail_batch` through a host answering its one `HttpSend`.

A fresh review on 2026-12-06 brought four fixes, each test first and seen failing on the code before: `http_send_error` giving `None` for a refusal (`http_send_error_is_none_for_a_refusal`), the redacted `Debug` of `GmailSendError` (`redirect_returns_unexpected_redirect`), tests/common.rs's `script` checking every canned response was asked (`a_response_never_asked_fails_the_script`), and a memory test whose second half takes its baseline with the response already live. The history poll docs stopped naming a `GmailClientStd::history_watch` that does not exist.

## Tests

58 of master's 59 tests kept under their names, every assertion on written bytes kept through io-http's real layer; `run_batch` lost its `keep_alive` assertion. `completes_again_once_stopped` was removed with the requirement "A completed watch stays completed". The history poll tests run rounds (`takes_a_new_token_between_ticks` keeps its name). The live test (`gmail`, ignored) compiles against the client trait and io-oauth's `coroutine-v2` client and was not run. Tests were added for the new risks: the history poll's start and kept cursor, the exchange (request as built, empty body, redirects, host failure, control character in the token), the client (a method over the implementor, `Send` futures, the network told from a refusal).

## How it was verified

The test suite through scripted hosts (src/script.rs, tests/common.rs: io-http's real layer over canned bytes, and hosts answering `HttpSend`); the memory test proved by mutation (a `body.clone()` kept by `gmail_send` fails the second half at 8389590 bytes against a bound of 4259840, where the old half passed); 60 s of cargo-fuzz on `gmail_batch` (783785 runs) clean; the review fixes each seen failing first. No live test was run.

## Left open

These tasks of the change stay unticked, for the owner or for other repositories:

- A per-coroutine `NetProfile`: the coroutines ask with the default profile, as io-jmap left it.
- No std-client test against a loopback server: `GMAIL_API_BASE` and `GMAIL_BATCH_URL` are fixed `https` URLs and the client has no URL option.
- The no_std check of `--no-default-features --features client` was built for the host target only, no bare-metal target.
- One `// NOTE:` comment of master left in src/v1/rest/messages.rs, a file the port did not rewrite.
- Cargo.lock and fuzz/Cargo.lock were resolved against local checkouts of io-http, io-free, io-oauth and pimalaya-stream: re-lock against the git pins once those `coroutine-v2` branches are pushed.
- Review findings: request bodies logged at trace (`trace!("message: {message:?}")` in src/v1/rest/messages/send.rs, insert.rs and import.rs, and the batch's `trace!("requests: {requests:?}")`), while the live CI job runs with `RUST_LOG=trace`; `cargo build --no-default-features --all-targets` fails, the targets of tests/ not requiring the `client` feature.

Capabilities moved: requests ("Every method is an async fn asking HttpSend" added, "The token is one header value" replaced), responses ("A redirect is never followed" and "The response is held as its body alone while it is parsed" added, "The receive buffer is released before the body is parsed" removed), batch ("Reading the answer is bounded by the calls" replaced), history-poll (rewritten round by round: "A history poll round asks nothing but HTTP", "The token can be replaced between rounds", "A round is reported whole or not at all" and "The listing of a round is bounded" added, "The watch starts from the profile or from a stored cursor" and "An expired cursor is reported" replaced, the three tick requirements and "A completed watch stays completed" removed), client (new: "The client trait pair runs coroutines over Http", "The std client keeps one connection per origin"). Every other requirement naming a coroutine struct now names its function.
