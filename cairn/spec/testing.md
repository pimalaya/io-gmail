---
cairn: spec
capability: testing
status: current
---

# Testing

Where the tests live and what hosts they run on.

### Requirement: Public-API tests live in tests/
src/ SHALL hold only unit tests of private items; a test going through the public API SHALL live in tests/. The scripted host, answering each `HttpSend` with the next canned reply, and io-http's layer over canned bytes SHALL live in tests/scripted/mod.rs, shared by the test binaries.
