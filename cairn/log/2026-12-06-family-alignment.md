---
cairn: log
change: family-alignment
landed: 2026-12-06
---

# The family's API shape

io-gmail applied the owner's rulings of 2026-12-06 on the family's API shape (io-free cairn/changes/family-alignment), on io-http's `coroutine-v2` head 910c308.

- The credential is the whole `Authorization` header value as a `SecretString`: `http_auth()` in the trait pair, the `http_auth` field and `new(http_auth, opts)` of `GmailClientStd`, `http_auth: &SecretString` in every coroutine and request builder. `GmailClientStdConnectOptions` is `GmailClientStdOptions`.
- `GMAIL_READ_TIMEOUT` is 60 s; `GmailClientStd` offers `http/1.1` through ALPN by default instead of nothing.
- `GmailUrlLog` is gone: URLs print through io-http's `HttpUrlLog`, query keys kept with their values redacted.
- `GmailClientError::http_send_error` calls io-http's walk; `GmailClientError::send_error` and `GmailClientError::api` are gone, no consumer calling them (`GmailSendError::api` stays, Himalaya's).
- List names take a singular target (`gmail_message_list`, `message_list`, `GmailMessageListParams` and the others); the trait pair gains the passthrough `raw`.
- The `v1::client` module builds under `client` with no std; the integration tests declare their features.
- The trait docs say the host stamps the profile, bounds the reads and never follows a redirect; both scripted hosts take the family's shape.

Capabilities moved: client (the trait pair, the std client; added: a host never follows a redirect, the std client offers HTTP/1.1, the passthrough), responses (a redirect is never followed, shown form), history-poll (the credential's name).

Verified by `v1::client::tests::std_client_offers_http11_unless_the_options_name_protocols`, which failed on the old ALPN copy, and `v1::client::tests::raw_sends_the_request_as_it_is`, beside every earlier test kept under its name.
