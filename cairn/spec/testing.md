---
cairn: spec
capability: testing
status: current
---

# Testing

Where the tests live and what hosts they run on.

src/ SHALL hold only unit tests of private items; a test going through the public API SHALL live in tests/. The scripted host, answering each `HttpSend` with the next canned reply, io-http's layer over canned bytes, and the test catalogues `blocking` (`app!`) and `futures` (`app_async!`) over the canned net module of tests/scripted/net.rs SHALL live in tests/scripted/, shared by the test binaries; io-http's layer runs on the blocking catalogue. The commands run on those catalogues; the live suite (tests/gmail.rs, ignored by default) runs them on an `app!` catalogue over io-net-std's net module, io-env-std's env module and io-time-std's time module, minting its token through io-oauth's `Oauth20Run`.
src/ SHALL hold only unit tests of private items; a test going through the public API SHALL live in tests/. The scripted host, answering each `HttpSend` with the next canned reply, and io-http's layer over canned bytes SHALL live in tests/scripted/mod.rs, shared by the test binaries.
