---
cairn: spec
capability: requests
status: current
---

# Requests

How the coroutines build the Gmail REST requests they send.

### Requirement: An id is one path segment
Every request URL SHALL be built under `GMAIL_API_BASE` by `gmail_api_url`, which percent-encodes each user id, resource id, label id, attachment id and email address as a single path segment. A value holding `/`, `?`, `#` or `..` among other characters SHALL reach the resource it names verbatim, never another path, a query or a fragment. A value that is empty, `.` or `..` names no resource, and a value holding a tab or a line break would lose it in the URL: `gmail_api_url` SHALL refuse both with `GmailSendError::InvalidRequest`.

#### Scenario: A label id carrying a query
- GIVEN the label id `Label_1?x=1`
- WHEN `gmail_label_get` runs for it
- THEN the URL it asks ends with `/labels/Label_1%3Fx=1` and carries no query

#### Scenario: A label id of two dots
- GIVEN the label id `..`
- WHEN `gmail_api_url` is called with the segments `users`, `me`, `labels` and that id
- THEN it fails with `InvalidRequest`, rather than giving the URL of the label collection

#### Scenario: A label id of two dots around a tab
- GIVEN the label id made of `.`, a tab and `.`
- WHEN `gmail_api_url` is called with the segments `users`, `me`, `labels` and that id
- THEN it fails with `InvalidRequest`, rather than giving the URL of the user

### Requirement: The token is one header value
Every request builder (`gmail_request`, `gmail_request_json`, `gmail_request_with`, and the batch's) SHALL refuse a bearer token holding a control character (CR, LF, tab and DEL included) with `GmailSendError::InvalidRequest`, so that every coroutine fails before any request is asked. The error message SHALL NOT quote the token. No request SHALL set `Host` by hand: the host's serialiser writes it from the URL.

#### Scenario: A token read with its trailing line feed
- GIVEN a token ending with a line feed
- WHEN `gmail_profile_get` runs with it
- THEN it fails with `InvalidRequest` and no request is asked

### Requirement: Query parameters are written whole or the request is refused
Query parameters SHALL be flattened by io-http's `http_query_serialize` and `http_query_field_serialize` (`io_http::rfc3986::query`, the family's one serializer, which `client` turns on through `io-http/serde`): the crate SHALL hold no serializer of its own. They fail with `HttpQuerySerializeError` on a value they cannot flatten (anything but a flat struct of scalars, options and sequences), returning none of the pairs gathered before the failure. A coroutine SHALL return that failure as `GmailSendError::InvalidRequest`, whose message holds the cause once, and SHALL NOT ask the request without its parameters. A listing with no parameter set SHALL keep the bare `?` its URL has always carried.

#### Scenario: A message listing with no parameter
- GIVEN `GmailMessageListParams::default()`
- WHEN `gmail_message_list` runs for the user `me`
- THEN its request line is `GET /gmail/v1/users/me/messages? HTTP/1.1`

### Requirement: Every method is an async fn asking HttpSend
Every coroutine SHALL be a plain `async fn` on io-free, named `gmail_` then its resource and method in snake case (`gmail_label_get` for `users.labels.get`), taking `Io<V>` then its arguments, and SHALL bound its vocabulary by `Yields<HttpSend>` only, so that a host answers it with io-http's layer or with an HTTP stack of its own. Every call SHALL go through one exchange, `gmail_send` (the batch through `gmail_exchange`, which `gmail_send` runs), asking one `HttpSend` with the default `NetProfile` and body bound; a coroutine failing before its request (an id refused, a body that does not serialise, a token refused, an invalid batch) SHALL ask nothing. No output SHALL carry `keep_alive`: connections are the host's.

#### Scenario: A platform HTTP stack
- GIVEN a host answering `HttpSend` with its own stack
- WHEN `gmail_profile_get` runs
- THEN the host receives one `GET /gmail/v1/users/me/profile` and the coroutine completes with the profile it answered, no network request asked

### Requirement: A request body is never logged
No coroutine SHALL log the body of a request it sends, whatever the level: not a message (`gmail_message_send`, `gmail_message_insert`, `gmail_message_import`), not a draft (`gmail_draft_create`, `gmail_draft_update`, `gmail_draft_send`), not a batch call (`gmail_batch`), not a label, a filter, a send-as alias, a delegate, a forwarding address, a watch request or a settings update. A coroutine SHALL trace what identifies its request instead, if anything (the draft id, the label id, the message or thread id of a modify, the number of ids of a batch modify or a batch delete, the send-as address, the delegate address, the forwarding address, the watch topic, the id, method and body length of each batch call), never the label ids a modify adds or removes nor the ids a batch modify or a batch delete carries in its body, and `gmail_request_with` SHALL trace the length of the body it carries. The `Debug` of `GmailBatchRequest` SHALL show the length of its body, never the body. A response body MAY be traced (`out: ...`).

#### Scenario: A message sent at trace level
- GIVEN a logger enabled at trace level
- WHEN `gmail_message_send` sends a message whose raw content holds private text
- THEN no line logged holds that text, and the request logs its body's length

#### Scenario: A modify at trace level
- GIVEN a logger enabled at trace level
- WHEN `gmail_message_modify` adds a label whose id holds private text, and `gmail_message_batch_delete` deletes a message whose id does
- THEN no line logged holds that text: the modify traces the message id of its URL, the batch delete the number of its ids

### Requirement: An SMTP relay password never shows in a Debug
The `Debug` of `GmailSmtpMsa` SHALL show its `password` as `[REDACTED]` when it holds one, and every other field as it is.

#### Scenario: A send-as alias relayed through SMTP
- GIVEN a `GmailSmtpMsa` whose password is `hunter2`
- WHEN it is formatted with `{:?}`
- THEN the output holds `[REDACTED]` and not `hunter2`
