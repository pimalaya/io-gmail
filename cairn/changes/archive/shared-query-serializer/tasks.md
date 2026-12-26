---
cairn: tasks
change: shared-query-serializer
---

# Tasks

- [x] Cargo.lock re-locked: io-free 45a7cce to 840cad1, io-http 8e83850 to 08724f7, `serde` added to io-http's dependencies; nothing else moved
- [x] fuzz/Cargo.lock re-locked the same way (the fuzz crate builds io-gmail with `client`)
- [x] `client` turns on `io-http/serde` in Cargo.toml
- [x] src/v1/query.rs deleted, `pub mod query` dropped from src/v1/mod.rs
- [x] Call sites moved: `http_query_field_serialize` in src/v1/rest/drafts/get.rs, messages/get.rs, messages/import.rs, messages/insert.rs and threads/get.rs; `http_query_serialize` in drafts/list.rs, history/list.rs, messages/list.rs and threads/list.rs; `skip_serializing_if = "http_query_is_false"` in drafts/list.rs, messages/list.rs and threads/list.rs
- [x] `From<HttpQuerySerializeError> for GmailSendError` in src/v1/send.rs
- [x] tests/coroutines.rs: `serializes_params_into_query_pairs` and `refuses_params_it_cannot_flatten` removed (io-http's tests/query.rs holds them)
- [x] Test `lists_messages_without_parameters_on_a_bare_query` (tests/coroutines.rs), pinning `GET /gmail/v1/users/me/messages? HTTP/1.1`
- [x] `ReadBufferNone::default()` in the doc example of src/lib.rs, src/script.rs, tests/common.rs and fuzz/fuzz_targets/batch.rs
- [x] src/lib.rs header names io-http's `http_query_serialize`
- [x] Spec folded (requests), CHANGELOG, log written, change archived
