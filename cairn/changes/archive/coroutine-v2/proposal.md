---
cairn: change
id: coroutine-v2
status: landed
created: 2026-12-06
---

# io-gmail on io-free, over io-http's exchange request

## Why

The owner ruled on 2026-12-05 (io-free cairn/changes/family-migration, "Owner rulings, 2026-12-05 evening") that every Pimalaya protocol crate moves to io-free, one coroutine model per crate, applications being io-free hosts. io-http now defines `HttpSend` (a request and its `NetProfile` up, an owned response back) and `HttpLayer`, which answers it over io-free's network requests with one connection per origin. io-jmap moved first and is the template of the HTTP API crates.

Master io-gmail drives its own state machines (`GmailCoroutine::resume`, `GmailYield::WantsRead/WantsWrite`, `gmail_try!`) over io-http 0.9's `Http11Send`; its 63 method coroutines wrap one `GmailSend`, the batch drives `Http11Send` itself, and the history poll is an infinite coroutine yielding `WantsSleep` between ticks. Its std client wraps one boxed stream to `gmail.googleapis.com`, so the batch endpoint (`www.googleapis.com`) needs a stream of the caller's own.

## What

- Every method coroutine becomes a plain `async fn` named after its struct (`GmailLabelGet` gives `gmail_label_get`), taking `Io<V>` and the arguments of master's `new`, bounded by `Yields<HttpSend>` only. One exchange, `gmail_send`, sends a request built by `gmail_request`, `gmail_request_json` or `gmail_request_with` and parses its 2xx body or Gmail's error envelope; the batch shares its status and redirect handling (`gmail_exchange`). Outputs lose `keep_alive` and `GmailSendOutput`: connections are the host's.
- A redirect comes back as a value (`HttpRedirect::from_response`) and fails with `UnexpectedRedirect(url)`, as master never followed one.
- The batch (`gmail_batch`, `gmail_batch_with_url`) stays one `HttpSend`: the `multipart/mixed` body up, the `multipart/mixed` answer parsed as master did.
- The history poll becomes one round, `gmail_history_poll(io, auth, user_id, mailbox, history_id)`: the current cursor without one (master's `new`), else the changes since it (master's `resume_from` and each tick), or the current cursor when it expired. Each round gives the cursor of the next; the caller waits `GMAIL_HISTORY_POLL_INTERVAL` between rounds, a coroutine asking no clock.
- `GmailClient`/`GmailClientAsync`, a trait pair written once by a macro, every REST method plus `batch` and `history_poll` a default over `run`, `auth` and `user_id`; `GmailClientStd` implements it over io-http's `HttpClientStd`, the layer keeping one connection per origin over pimalaya-stream's `NetHost`, reads bounded by 30 s as master's stream was.
- The TLS features go (`rustls-ring`, `rustls-aws`, `native-tls`, `vendored`), as in io-jmap: the application enables a provider on pimalaya-stream. `default` is `client` and `std`.
- io-free, io-http, io-oauth (a dev dependency, for the live test) and pimalaya-stream come by `[patch.crates-io]` git pins on their `coroutine-v2` branches (owner ruling P6); deny.toml already allows the pimalaya organisation.

Out of scope: an io-pim backend, a per-coroutine `NetProfile` parameter (as io-jmap), a blocking watch loop in the std client (the caller sleeps between rounds).
