---
cairn: change
id: family-rulings-2026-12-07
status: landed
created: 2026-12-07
---

# The family rulings of 2026-12-07

## Why

The owner reviewed io-smtp on 2026-12-07 and ruled for the whole family (io-free cairn/changes/family-migration, section "Owner rulings, 2026-12-07 (io-smtp review)"), io-smtp being the reference. Four of them reach io-gmail: the test layout (1), the options rename (2), the client split (3) and the layout guard (6, run by .github/scripts/check-rust-layout.sh). The libraries go to 1.0.0 at the merge, so the breaks need no version bump.

## What

1. Tests: src/script.rs and every test going through the public API leave src/. The scripted host merges with tests/common.rs into tests/scripted/mod.rs; the client tests of src/v1/client.rs go to a new tests/client.rs, those of src/v1/send.rs and src/v1/rest/settings/send_as.rs to tests/coroutines.rs. No test needed a private item, so src/ keeps none.
2. `GmailClientStdOptions` becomes `GmailClientOptions`: it holds pimalaya-stream's `Tls` and `Proxy`, which a future async client takes too.
3. src/v1/client.rs (1229 lines) held the trait macro, the error, the options and the std client. It keeps the macro, the traits and `IO`; `GmailClientError` moves to client/error.rs, `GmailClientStd` to client/std.rs, `GmailClientOptions` to client/connect.rs. No re-export.
4. The guard: titled module headers everywhere (tests included), crate-004 import order (`crate::scripted` in tests), crate-010 item order (errors first in batch.rs, send.rs and rest/messages.rs, inherent impls before trait impls, consts and statics first in tests/logs.rs and tests/memory.rs).

## Choices

- No `connect` feature yet, unlike io-smtp. The options' default reads io-http's `HTTP_READ_TIMEOUT`, which the pinned io-http (08724f7) gates on its `std` feature, the one pulling pimalaya-stream's `net`. A `connect` gate here would have to revive a crate-owned timeout, which the pre-merge review of 2026-12-06 removed for io-http's, or wait for io-http's own split. client/connect.rs is gated on `std` meanwhile: its public path is final, and widening the gate to a `connect` feature once io-http exposes its timeout without `net` breaks nobody.
- The module is named connect, as io-smtp's, though a Gmail client opens its connections lazily, request by request: it holds how they are opened (TLS, proxy, read timeout) and the same name across the family tells a reader where to look. No `prepare`: nothing between the options and the host is runtime-free work worth a function (the ALPN override is one assignment on io-http's layer).
