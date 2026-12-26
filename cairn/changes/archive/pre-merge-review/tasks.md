---
cairn: tasks
change: pre-merge-review
---

# Tasks

- [x] Errors written by hand in src/v1/send.rs (`GmailSendError`, `GmailApiError`), src/v1/batch.rs (`GmailBatchResponseError`), src/v1/history_poll.rs (`GmailHistoryPollError`), src/v1/client.rs (`GmailClientError`) and src/v1/rest/messages.rs (`GmailRawDecodeError`); thiserror removed from Cargo.toml and both locks
- [x] Test `no_error_message_repeats_its_source` (src/v1/client.rs), seen failing on the code before ("Gmail HTTP request failed: HTTP send failed: connect: Stream ended before the read completed" repeats "HTTP send failed: connect: Stream ended before the read completed")
- [x] `GmailApiError::method` filled by `gmail_send` and by the batch from each call; `is_retryable` true on a 5xx for a safe method only; `GmailSendError::Api` boxed; tests `a_5xx_is_worth_sending_again_only_to_a_safe_method` (tests/coroutines.rs) and `a_5xx_part_is_worth_sending_again_only_to_a_safe_method` (tests/batch.rs), new (their DELETE and POST cases read true under the old `is_retryable`, which knew no method)
- [x] `GMAIL_READ_TIMEOUT` removed, `GmailClientStdOptions::default` on io-http's `HTTP_READ_TIMEOUT`
- [x] Resend paragraph in the docs of `GmailClient`, `GmailClientAsync` and `GmailClientStd`
- [x] Body traces of `gmail_message_modify`, `gmail_thread_modify`, `gmail_message_batch_modify` and `gmail_message_batch_delete` dropped; tests/logs.rs `no_request_body_is_logged` extended to them, seen failing on the code before (five lines leaked: the added and removed label ids, the ids of the batch modify and of the batch delete)
- [x] `GmailBatchRequest` hand-written `Debug` (body length); test `a_batch_call_keeps_its_body_out_of_its_debug_output` (tests/batch.rs), seen failing on the code before
- [x] `GmailSmtpMsa` hand-written `Debug` (password `[REDACTED]`); test `smtp_msa_keeps_its_password_out_of_its_debug_output` (src/v1/rest/settings/send_as.rs), seen failing on the code before (`password: Some("hunter2")`)
- [x] AGENTS.md and README.md: the trait pair under `client`
- [x] io-proxy pinned on `coroutine-v2` (deny.toml allows the pimalaya org already); Cargo.lock re-locked (io-free 45a7cce, io-http 8e83850, io-oauth 12395f0, io-proxy c30ace1, pimalaya-stream f204308); fuzz/Cargo.lock re-locked (io-free 45a7cce, io-http 8e83850; it pulls neither pimalaya-stream nor io-proxy, so no pin)
- [x] `rust-version` raised to 1.92 in Cargo.toml (no other file names the MSRV)
- [x] CHANGELOG `[Unreleased]`: the redirect entry corrected, the read timeout entries folded, the ALPN fix folded into the options entry, the nonexistent `send_error` and `api` dropped; entries for the errors, `is_retryable`, the body logs, the `Debug` redaction and the MSRV; every item opening with a past-tense summary
- [x] Spec folded, log written, change archived
- [x] `gmail_watch`/`gmail_stop` (the review's low naming finding) kept: they name the Gmail API's `users.watch` and `users.stop`, and renaming them moves Himalaya for no behaviour
