---
cairn: delta
change: family-rulings-2026-12-07
---

## ADDED Requirements

### Requirement: The client module splits by concern (client)
`v1::client` SHALL hold the `GmailClient` and `GmailClientAsync` traits, the macro writing them and `IO`; `v1::client::error` SHALL hold `GmailClientError`, `v1::client::std` `GmailClientStd` and `v1::client::connect` `GmailClientOptions`, with no re-export. `GmailClientOptions` SHALL hold no runtime, so that a future async client takes it as it is; it builds under `std` until io-http gives its read timeout without pimalaya-stream's `net`.

### Requirement: Public-API tests live in tests/ (testing)
src/ SHALL hold only unit tests of private items; a test going through the public API SHALL live in tests/. The scripted host, answering each `HttpSend` with the next canned reply, and io-http's layer over canned bytes SHALL live in tests/scripted/mod.rs, shared by the test binaries.

## MODIFIED Requirements

### Requirement: The client trait pair runs coroutines over Http (client)
`GmailClient` and `GmailClientAsync`, `GmailClientError` and `IO` SHALL build under the `client` feature with no std, `GmailClientStd` and `GmailClientOptions` under `std`. The rest of the requirement is unchanged.

### Requirement: The std client keeps one connection per origin (client)
`GmailClientStd::new(http_auth, opts)` SHALL take the header value as a `SecretString` and `GmailClientOptions` (was `GmailClientStdOptions`). The rest of the requirement is unchanged.

## REMOVED Requirements

None.
