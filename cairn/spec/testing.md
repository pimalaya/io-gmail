---
cairn: spec
capability: testing
status: current
---

# Testing

Where the tests live and what they run against (GUIDELINES tests-002).

### Requirement: Two levels
Unit tests SHALL live in src/, in the `#[cfg(test)] mod tests` closing the file of the items they test, and SHALL need no network: the pure items (error envelopes and the retry decisions, URLs and requests built, the batch body and the reading of its parts, the raw codec, the serde of unknown values, the `Debug` and `Display` of the types) are called directly. Integration tests SHALL run production code only, through the public API, against the Google test account: the live suite (tests/gmail.rs, ignored by default, run by CI on the pimalaya.org Workspace account) runs the commands on an `app!` catalogue over io-net-std's net module, io-env-std's env module and io-time-std's time module, minting its token through io-oauth's `Oauth20Run`. No test SHALL stand a module in for the network inside a catalogue, nor put a peer on a socket.

### Requirement: Coroutines driven by hand
A test of the public API that drives a coroutine by hand SHALL live in tests/, sharing the one hand driver of tests/scripted/mod.rs: `script` answers each request the coroutine asks in process with the next canned reply of its kind and keeps the requests asked, `refused` gives the output of a coroutine completing before it asks anything. The failure paths (a host failure, a 3xx, an error envelope, a refused argument) are covered this way. `GmailSession::run` is driven by hand over io-net's vocabulary in tests/client.rs, up to its first read.

### Requirement: Process-global instruments
A test installing a process-global instrument SHALL live in tests/, alone in its binary, and SHALL drive its coroutines by hand: tests/logs.rs installs a capturing `log::set_logger`, tests/memory.rs a counting `#[global_allocator]`.
