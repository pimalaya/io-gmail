---
cairn: delta
change: two-level-tests
---

## ADDED Requirements

None.

## MODIFIED Requirements

### testing
Rewritten: unit tests in src/, coroutines of the public API driven by hand in tests/ on the one hand driver of tests/scripted/mod.rs, the process-global instruments alone in their binaries, the live suite as the integration level; no module stands in for the network.

### client
The scenarios "A command addresses the mailbox owner", "An argument refused" and "The session's profile" drive `GmailSession::run` by hand over io-net's vocabulary; "A connection lost under a history poll round" answers the poll `HttpSendError::Net(Eof)` by hand; "Two commands, one connection" points at io-http's layer test.

## REMOVED Requirements

None.
