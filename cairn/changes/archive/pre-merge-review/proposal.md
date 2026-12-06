---
cairn: change
id: pre-merge-review
status: landed
created: 2026-12-06
---

# Pre-merge review fixes

## Why

The coherence review of 2026-12-06, run before `coroutine-v2` is squashed into master, named io-gmail several times. Its errors derived thiserror (GUIDELINES crate-008), and `GmailSendError::Send`, `SerializeRequest`, `ParseResponse`, `ParseUrl` and `GmailBatchResponseError::ParseResponse` printed the cause they also returned as `source()` (crate-009), so a walked chain said "Gmail HTTP request failed: HTTP send failed: ..." above "HTTP send failed: ...". `GmailApiError::is_retryable` called any 5xx worth sending again, a write included, when a write answered by a 5xx may have landed (owner ruling of 2026-12-06: a 5xx only for a safe method, a 429 for any); Himalaya resends batch parts on it. The crate defined its own 60 s `GMAIL_READ_TIMEOUT` beside io-http's `HTTP_READ_TIMEOUT`. The trait docs never said which requests the layer sends again. requests.md said "A request body is never logged" while the modify, batch modify and batch delete coroutines traced the label and message ids of their body, and `GmailBatchRequest` derived a `Debug` printing its body. `GmailSmtpMsa` derived a `Debug` printing the password of the SMTP relay. AGENTS.md and README.md named `std` as the gate of the trait pair, which is `client`. The CHANGELOG said the redirect target shows "without its userinfo, query and fragment" (it shows through `HttpUrlLog`), kept two entries for one read timeout, a fixed bug of the branch's own making, a helper pair that does not exist (`send_error`, `api`), and opened items with noun phrases. The crate did not pin io-proxy, which pimalaya-stream's `net` needs from its branch.

## What

- Every error written by hand, thiserror removed; no `Display` prints the error it wraps, transparent variants forwarding as thiserror's `transparent` did.
- `GmailApiError::method`, filled by the exchange and, in a batch, from each call; `is_retryable` keys a 5xx on it. `GmailSendError::Api` boxes the error, as io-msgraph's does, keeping it small.
- `GMAIL_READ_TIMEOUT` removed (never released): the std client defaults to io-http's `HTTP_READ_TIMEOUT`, 60 s as before.
- The resend paragraph in the docs of `GmailClient`, `GmailClientAsync` and `GmailClientStd`.
- The modify, batch modify and batch delete coroutines trace the message or thread id of their URL, or the number of ids, never their body; `GmailBatchRequest` and `GmailSmtpMsa` get hand-written `Debug`s showing a body length and `[REDACTED]`.
- AGENTS.md and README.md name `client` as the gate of the trait pair.
- CHANGELOG items in the past tense, churn folded, false entries corrected.
- io-proxy pinned on `coroutine-v2`; Cargo.lock and fuzz/Cargo.lock re-locked on the family's pushed heads.
- The minimum supported Rust version rises from 1.89 to 1.92, one MSRV for the whole family (owner ruling of 2026-12-06).

Capabilities: responses, client, requests.
