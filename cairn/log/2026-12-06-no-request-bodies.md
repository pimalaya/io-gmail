---
cairn: log
change: no-request-bodies
landed: 2026-12-06
---

# A request body is never logged

Owner ruling of 2026-12-06: the trace rule stays (one `trace!` per input when a coroutine starts, `out: ...` when it completes), but a request body is never logged. The coherence review of the coroutine-v2 change had found the crate printing private content at trace level, while the live CI job runs with `RUST_LOG=trace` (the open task of cairn/changes/archive/coroutine-v2/tasks.md, now ticked).

**What moved.**

- `trace!("message: {message:?}")` removed from `gmail_message_send`, `gmail_message_insert` and `gmail_message_import`: it printed the raw email.
- `trace!("draft: {draft:?}")` removed from `gmail_draft_create` and replaced by the draft id in `gmail_draft_update` and `gmail_draft_send`: it printed the draft with its raw message.
- `gmail_batch_with_url` traces the id, method and body length of each call in place of the calls with their bodies.
- The other traces of a whole request body: removed from `gmail_label_create`, `gmail_filter_create` and the five settings updates (auto-forwarding, IMAP, language, POP, vacation); replaced by the label id (`gmail_label_update`, `gmail_label_patch`), the send-as address (`gmail_send_as_create`, `gmail_send_as_update`, `gmail_send_as_patch`), the delegate address (`gmail_delegate_create`), the forwarding address (`gmail_forwarding_address_create`) and the watch topic (`gmail_watch`).
- `gmail_request_with` traces the length of the body it carries, beside the method and the URL.

A response body is still traced (`out: ...`), and the id-only bodies (the label and message ids of a modify, a batch modify or a batch delete) are still traced, being ids.

**Spec.** requests.md gains "A request body is never logged". The lib.rs header's Logging section says the same. CHANGELOG `[Unreleased]` gains the entry beside the URL redaction one.

**Test.** tests/logs.rs (`no_request_body_is_logged`, alone in its binary for its global logger) runs the message, draft, batch, label, filter, send-as and vacation writes with private content at trace level and finds it in no line; it fails on the code before this change (fourteen lines leaked).

The lock also moved to io-http a9cc39d (its safe-resend change: a PUT or a DELETE lost with a reused connection fails with its network error, written once); no doc of this crate named the old resend set.
