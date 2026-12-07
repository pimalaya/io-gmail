---
cairn: log
change: shared-query-serializer
landed: 2026-12-07
---

# The query serializer moves to io-http

The crate's own serde serializer (src/v1/query.rs, one of the five copies the coroutine-v2 audit of 2026-12-06 found) is gone for io-http's `rfc3986::query`, at io-http 08724f7 behind its `serde` feature, which `client` turns on. `to_query_pairs`, `to_field_pairs`, `is_false` and `GmailQueryError` are `http_query_serialize`, `http_query_field_serialize`, `http_query_is_false` and `HttpQuerySerializeError`; the nine call sites, the three `skip_serializing_if` attributes and the conversion into `GmailSendError::InvalidRequest` follow. io-gmail's copy already returned a `Result`, so no call behaves otherwise: only the refusal's message changes, now io-http's ("HTTP serialize query failed: parameters must be a flat struct of scalars and sequences").

Nothing changes on the wire. The four listings keep `url.query_pairs_mut().extend_pairs(..)`, a bare `?` when no parameter is set, where io-http's `http_query_append` would drop it: `lists_messages_without_parameters_on_a_bare_query` pins `GET /gmail/v1/users/me/messages? HTTP/1.1`, and passes on the code before too.

Both locks moved to io-http 08724f7 and io-free 840cad1 (fuzz/Cargo.lock included: the fuzz crate builds io-gmail with `client`, which now names a feature the older io-http lacks). The pumps over the `Http` vocabulary, which never reads, take io-free's `ReadBufferNone` in place of a one-byte `ReadBuffer`: the doc example of src/lib.rs, src/script.rs, tests/common.rs and the fuzz target. `NetError` is non-exhaustive from io-free 840cad1 on: the crate matches over it nowhere, it only builds its variants in tests.

Capabilities moved: requests ("Query parameters are written whole or the request is refused" names io-http's serializer and the bare `?`; its scenario on a nested struct left with the serializer).

Verified by tests: `serializes_params_into_query_pairs` and `refuses_params_it_cannot_flatten` removed from tests/coroutines.rs, tests/query.rs of io-http holding both; `lists_messages_without_parameters_on_a_bare_query` added; every other test passes unchanged.
