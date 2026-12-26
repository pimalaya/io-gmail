---
cairn: log
change: pre-merge-review
landed: 2026-12-06
---

# Pre-merge review fixes

The coherence review of 2026-12-06 found io-gmail deriving its errors with thiserror and five variants printing the cause they also returned as `source()`. Every error is now written by hand (GUIDELINES crate-008) and says its own level only (crate-009); `GmailSendError::Api`, `GmailBatchResponseError::Api`, `GmailHistoryPollError::Send` and every `GmailClientError` variant stay transparent, as `GmailClientError::http_send_error` relies on.

`GmailApiError` now carries the method of the refused request, which `gmail_send` fills in and the batch takes from each call (`GmailSendError::Api` boxing it from now on, to keep the error small), and `is_retryable` calls a 5xx worth sending again only for a safe method (owner ruling of 2026-12-06: a write answered by a 5xx may have landed); a rate limit stays worth it for any method. A batch part left unanswered (`GmailBatchResponseError::Missing`) stays worth sending again, as before. The crate's own `GMAIL_READ_TIMEOUT`, never released, is gone for io-http's `HTTP_READ_TIMEOUT`, 60 s as before. The trait and std client docs say that the layer sends a GET again and never a write.

Request bodies: the modify, batch modify and batch delete coroutines no longer trace the label and message ids of their body (they trace the message or thread id of their URL, or the number of ids), so requests.md's "A request body is never logged" holds without exception; `GmailBatchRequest` shows its body as a length in its `Debug`. `GmailSmtpMsa` shows its password as `[REDACTED]` in its `Debug`. This closes the body-logging finding the coroutine-v2 log left open.

AGENTS.md and README.md name `client` as the gate of the trait pair. The CHANGELOG `[Unreleased]` items open in the past tense; the false redirect entry, the two read timeout entries, the branch's own ALPN fix and a helper pair that does not exist were folded or corrected. io-proxy is pinned on `coroutine-v2`, both locks re-locked on the family's pushed heads (fuzz/ pulls neither pimalaya-stream nor io-proxy), and the MSRV rose to 1.92, the family's single one. `gmail_watch` and `gmail_stop` keep their names (the review's low naming finding): they name the API's `users.watch` and `users.stop`.

Capabilities moved: responses ("An error message says its own level once" and "Only a safe method is worth sending again on a 5xx" added), client ("A write is never sent again" added; the std client's read timeout is io-http's constant), requests ("An SMTP relay password never shows in a Debug" added; "A request body is never logged" names what a modify traces and the `Debug` of a batch call).

Verified by tests: `no_error_message_repeats_its_source`, `smtp_msa_keeps_its_password_out_of_its_debug_output`, `a_batch_call_keeps_its_body_out_of_its_debug_output` and the extended `no_request_body_is_logged`, each seen failing on the code before; `a_5xx_is_worth_sending_again_only_to_a_safe_method` and `a_5xx_part_is_worth_sending_again_only_to_a_safe_method`, new (they read a field the code before lacked; their write cases read true under the old `is_retryable`); every other test passes unchanged, none renamed or removed.
