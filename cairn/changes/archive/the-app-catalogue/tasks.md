---
cairn: tasks
change: the-app-catalogue
---

- [x] `GmailRun` and `GmailRunAsync` through `run_traits!`, one command per former client REST method plus `gmail_history_poll`
- [x] `GmailSession` with its `run`, stamping its profile on every request
- [x] `GmailSendError::http_send_error` and `GmailHistoryPollError::http_send_error`
- [x] Remove the std client, its options, the client error, the trait pair, `IO`, the `std` feature and pimalaya-stream
- [x] Tests on `app!` catalogues over a canned net module, io-free's named request params; the live suite over io-free-hosts
- [x] README, src/lib.rs header, AGENTS.md, CHANGELOG
- [x] Fold into cairn/spec/client.md, cairn/spec/testing.md and cairn/spec/responses.md, log, archive
