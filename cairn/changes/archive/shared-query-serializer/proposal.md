---
cairn: change
id: shared-query-serializer
status: landed
created: 2026-12-07
---

# The query serializer moves to io-http

## Why

The coroutine-v2 audit of 2026-12-06 found five copies of one serde serializer flattening a params struct into URL query pairs, src/v1/query.rs here among them. Owner ruling of 2026-12-06: one copy, in io-http, behind its `serde` feature (io-http 08724f7, `io_http::rfc3986::query`; its cairn change `query-serializer` compares the five copies). io-gmail's copy was the one returning a `Result`, so nothing changes in what a call does: only the names move.

io-free 840cad1 also brings `ReadBufferNone`, the host buffer of a pump whose vocabulary never reads, and marks `NetError` non-exhaustive.

## What

- Cargo.lock and fuzz/Cargo.lock re-locked on io-http 08724f7 and io-free 840cad1; `client` turns on `io-http/serde`. The fuzz crate builds io-gmail with `client`, so its lock follows or it stops resolving.
- src/v1/query.rs is deleted. The nine call sites and the three `skip_serializing_if` attributes name io-http's functions; `From<GmailQueryError> for GmailSendError` takes `HttpQuerySerializeError` and still gives `InvalidRequest` holding the cause's message.
- The two tests of the serializer in tests/coroutines.rs go: tests/query.rs of io-http holds them.
- Nothing changes on the wire. The four listings keep `url.query_pairs_mut().extend_pairs(..)`, which leaves a bare `?` when no parameter is set; io-http's `http_query_append` would drop it, so it is not used. A test pins that URL.
- The pumps over the `Http` vocabulary (the doc example of src/lib.rs, src/script.rs, tests/common.rs, the fuzz target) take `ReadBufferNone::default()` in place of `ReadBuffer::new(1, 1)`. No code of the crate matches over `NetError`.

## Breaking

| Was | Is |
|-----|----|
| `io_gmail::v1::query::to_query_pairs` | `io_http::rfc3986::query::http_query_serialize` |
| `io_gmail::v1::query::to_field_pairs` | `io_http::rfc3986::query::http_query_field_serialize` |
| `io_gmail::v1::query::is_false` | `io_http::rfc3986::query::http_query_is_false` |
| `io_gmail::v1::query::GmailQueryError` | `io_http::rfc3986::query::HttpQuerySerializeError` |
| `impl From<GmailQueryError> for GmailSendError` | `impl From<HttpQuerySerializeError> for GmailSendError` |

The message of the refusal changes with its owner: `Invalid Gmail request: HTTP serialize query failed: parameters must be a flat struct of scalars and sequences`, where it read `Invalid Gmail request: Query parameters must be a flat struct of scalars and sequences`.
