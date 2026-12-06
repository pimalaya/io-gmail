---
cairn: change
id: family-alignment
status: landed
created: 2026-12-06
---

# One API shape across the io-free family

## Why

The cross-crate review of 2026-12-06 found the io-free ports drifting in shape, each drift costing an application host that implements several trait pairs one more rule to learn. The owner ruled on every item the same day: io-free's change family-alignment (~/code/pimalaya/io-free/cairn/changes/family-alignment/proposal.md, section "Owner rulings, 2026-12-06") holds the items and the rulings. io-http landed its part first (its change family-alignment, `coroutine-v2` head 910c308); io-gmail builds on it, and on io-oauth's renames for its live test.

## What

The rulings applied here, by number:

- 3: every coroutine keeps asking the default profile; the trait docs say the host stamps it (`HttpYield::set_profile`).
- 3a: `GMAIL_READ_TIMEOUT` goes from 30 s to 60 s, the family's deadline; `GmailClientStd` relies on `HttpClientStd`'s deadlines, and the trait docs say the coroutines read with no deadline of their own.
- 5: the credential is the whole `Authorization` header value as a `SecretString`, as in io-jmap: `http_auth()` in the trait pair (was `auth() -> &HttpAuthBearer`), the `http_auth` field of `GmailClientStd` (was `auth`), `GmailClientStd::new(http_auth: SecretString, opts)` (was `token: impl ToString`), and every coroutine and request builder taking `http_auth: &SecretString`, so that the trait hands its accessor to the coroutines as it is. `GmailClientStdConnectOptions` becomes `GmailClientStdOptions`, the client having no `connect`.
- 6: `GmailClientError::http_send_error` becomes the two-arm call of io-http's `http_send_error`. `GmailClientError::send_error` and `GmailClientError::api` go: Himalaya, the one consumer, calls `GmailSendError::api` (src/gmail/backend.rs, src/gmail/client.rs), which stays, and never the client error's.
- 7: the trait docs carry the redirect paragraph adapted from io-oauth's, and the client spec the requirement that a host hands a 3xx back unchanged and never follows it. Gmail has no discovery, so 7b does not apply.
- 8: `GmailUrlLog` goes; every URL prints through io-http's `HttpUrlLog` (query keys kept, values redacted, userinfo marked).
- 9: `GmailClientStd` no longer overwrites the layer's ALPN with the empty `tls.rustls.alpn` of the default options: it offers `http/1.1`, a non-empty list replacing it.
- 10: the `v1::client` module (the trait pair, `GmailClientError`, `IO`) builds under `client` with no std; `GmailClientStd` and its options stay under `std`. The integration tests declare their features, so `--no-default-features --all-targets` builds.
- 11: list names take a singular target (`gmail_message_list`, `message_list`, `GmailMessageListParams` and the other eight), the module paths keeping the REST resource names; `gmail_send_as_list` stays (a send-as alias is one thing). The passthrough `raw` is added: io-jmap and io-msgraph have one, and Himalaya builds Gmail passthrough calls with `gmail_request` and `gmail_send` on its own host (src/gmail/request.rs), so the trait gives it.
- 13: the scripted hosts (src/script.rs, tests/common.rs) take the family's shape: replies of every kind, the `RedirectDecide` arm, a `Run` with `asked` and `requests()`.

Rulings 4 and 12 do not concern io-gmail.
