---
cairn: delta
change: shared-query-serializer
---

## ADDED Requirements

None.

## MODIFIED Requirements

### Requirement: Query parameters are written whole or the request is refused (requests)
Query parameters SHALL be flattened by io-http's `http_query_serialize` and `http_query_field_serialize` (`io_http::rfc3986::query`, the family's one serializer, which `client` turns on through `io-http/serde`): the crate SHALL hold no serializer of its own. They fail with `HttpQuerySerializeError` on a value they cannot flatten (anything but a flat struct of scalars, options and sequences), returning none of the pairs gathered before the failure. A coroutine SHALL return that failure as `GmailSendError::InvalidRequest`, whose message holds the cause once, and SHALL NOT ask the request without its parameters. A listing with no parameter set SHALL keep the bare `?` its URL has always carried.

#### Scenario: A message listing with no parameter
- GIVEN `GmailMessageListParams::default()`
- WHEN `gmail_message_list` runs for the user `me`
- THEN its request line is `GET /gmail/v1/users/me/messages? HTTP/1.1`

## REMOVED Requirements

None. The scenario "A params struct holding a nested struct" leaves with the serializer: tests/query.rs of io-http holds it.
