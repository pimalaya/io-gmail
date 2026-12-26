---
cairn: tasks
change: family-alignment
---

# Tasks

- [x] Re-lock io-http on its pushed `coroutine-v2` head (910c308), in the crate and in fuzz/
- [x] Ruling 5: `SecretString` credential through the trait, the std client and every coroutine; tests and the fuzz target build `SecretString::from("Bearer ...")`; the control-character refusals kept
- [x] Ruling 8: `GmailUrlLog` removed; `redirect_returns_unexpected_redirect` asserts the new shown form, its secret assertions unchanged
- [x] Ruling 6: two-arm `http_send_error`; `send_error` and `api` removed from `GmailClientError` (Himalaya grepped); `http_send_error_tells_the_network_from_a_refusal` reads the 403 through `GmailSendError::api`, its assertion unchanged in meaning
- [x] Ruling 9: ALPN kept unless given; `std_client_offers_http11_unless_the_options_name_protocols`, seen failing on the old copy (`left: []`)
- [x] Ruling 10: `client` gating, `[[test]]` targets with `required-features`
- [x] Ruling 11: singular list names (coroutines, methods, types), `raw` with `raw_sends_the_request_as_it_is`
- [x] Rulings 3, 3a, 7: trait docs, 60 s
- [x] Ruling 13: both scripted hosts
- [x] tests/gmail.rs on io-oauth's renamed methods (`jwt_bearer_assertion_sign`, `jwt_bearer_grant_request`), built with io-oauth by path override
- [x] CHANGELOG, README, lib.rs docs
- [x] Checks: fmt, test, clippy (all features, `--no-default-features`, `--no-default-features --features client`), doc, `--no-default-features --all-targets`, the fuzz target's build
- [x] Spec folded, log written, change archived
