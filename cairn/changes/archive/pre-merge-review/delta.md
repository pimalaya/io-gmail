---
cairn: delta
change: pre-merge-review
---

## ADDED Requirements

### Requirement: An error message says its own level once (responses)
Every error SHALL be written by hand, with its own `Display` and `Error`, and no derive crate. A `Display` SHALL never print the error it wraps, which `source()` alone returns, so that a chain walked through `source()` says each level once; a variant holding only a cause opaque to the caller (the reason of `GmailSendError::InvalidRequest`) MAY print it. A transparent variant (`GmailSendError::Api`, `GmailBatchResponseError::Api`, `GmailHistoryPollError::Send`, every variant of `GmailClientError`) SHALL show its inner error's message and hand on its inner error's source.

#### Scenario: A connection that could not open
- GIVEN `GmailSendError::Send` holding io-http's `HttpSendError::Connect`
- WHEN its chain is walked through `source()`
- THEN it reads "Gmail HTTP request failed", then io-http's "HTTP send failed: cannot connect", then the network error, no message repeating another

### Requirement: Only a safe method is worth sending again on a 5xx (responses)
`GmailApiError` SHALL carry the method of the refused request in `method`, which the exchange fills in, and the batch for each call from that call's own method, and `GmailApiError::parse` leaves empty. `GmailApiError::is_retryable`, and `GmailSendError::is_retryable` and `GmailBatchResponseError::is_retryable` over it, SHALL be true for a rate limit (`is_rate_limited`) whatever the method, Google having taken none of it, and for a 500, 502, 503 or 504 only when the method is safe (GET, HEAD, OPTIONS, TRACE): a write answered by a 5xx may have landed, and sent again could apply twice or read as a 404. An empty method SHALL read as a write. A batch call left unanswered stays worth sending again (`GmailBatchResponseError::Missing`).

#### Scenario: A deletion answered 503
- GIVEN `gmail_label_delete` answered 503
- WHEN the caller asks `is_retryable`
- THEN it is false, while a `labels.list` answered 503 and a deletion answered 429 are worth sending again

#### Scenario: A batch answered 503 call by call
- GIVEN a batch of a `messages.get`, a `message_delete` and a `message_modify`, each answered 503
- WHEN the caller asks each answer `is_retryable`
- THEN only the `messages.get` is worth sending again

### Requirement: A write is never sent again (client)
io-http's layer, which `GmailClientStd` runs, SHALL send a request lost with a reused connection, before any byte of its response, once more only when its method is safe (GET for this crate). A write (POST, PUT, PATCH, DELETE), every `gmail_batch` included, lost that way SHALL fail with the network error that lost it, written once, which `GmailClientError::http_send_error` finds: its first attempt may have landed, so the caller reads the resource again before sending it again, a landed `messages.send` sending the mail twice, a landed delete reading as a 404. The docs of `GmailClient`, `GmailClientAsync` and `GmailClientStd` SHALL say so.

#### Scenario: A send lost on a reused connection
- GIVEN a host whose reused connection is lost before any byte of the response to `gmail_message_send`
- WHEN the method completes
- THEN it fails with that network error, the request written once, and `GmailClientError::http_send_error` finds it

### Requirement: An SMTP relay password never shows in a Debug (requests)
The `Debug` of `GmailSmtpMsa` SHALL show its `password` as `[REDACTED]` when it holds one, and every other field as it is.

#### Scenario: A send-as alias relayed through SMTP
- GIVEN a `GmailSmtpMsa` whose password is `hunter2`
- WHEN it is formatted with `{:?}`
- THEN the output holds `[REDACTED]` and not `hunter2`

## MODIFIED Requirements

### Requirement: The std client keeps one connection per origin (client)
`GmailClientStd` SHALL answer the requests of `Http` with io-http's `HttpClientStd`, its `HttpLayer` keeping one connection per origin over pimalaya-stream's `NetHost` (the API and the batch endpoint each keep their own), a read waiting `read_timeout`, 60 s by default (io-http's `HTTP_READ_TIMEOUT`), the family's deadline, which bounds the connect, the TLS handshake and each write too. `GmailClientStd::new(http_auth, opts)` SHALL take the header value as a `SecretString` and `GmailClientStdOptions`, and SHALL send nothing. The crate SHALL pick no TLS provider.

### Requirement: A request body is never logged (requests)
No coroutine SHALL log the body of a request it sends, whatever the level: not a message (`gmail_message_send`, `gmail_message_insert`, `gmail_message_import`), not a draft (`gmail_draft_create`, `gmail_draft_update`, `gmail_draft_send`), not a batch call (`gmail_batch`), not a label, a filter, a send-as alias, a delegate, a forwarding address, a watch request or a settings update. A coroutine SHALL trace what identifies its request instead, if anything (the draft id, the label id, the message or thread id of a modify, the number of ids of a batch modify or a batch delete, the send-as address, the delegate address, the forwarding address, the watch topic, the id, method and body length of each batch call), never the label ids a modify adds or removes nor the ids a batch modify or a batch delete carries in its body, and `gmail_request_with` SHALL trace the length of the body it carries. The `Debug` of `GmailBatchRequest` SHALL show the length of its body, never the body. A response body MAY be traced (`out: ...`).

#### Scenario: A message sent at trace level
- GIVEN a logger enabled at trace level
- WHEN `gmail_message_send` sends a message whose raw content holds private text
- THEN no line logged holds that text, and the request logs its body's length

#### Scenario: A modify at trace level
- GIVEN a logger enabled at trace level
- WHEN `gmail_message_modify` adds a label whose id holds private text, and `gmail_message_batch_delete` deletes a message whose id does
- THEN no line logged holds that text: the modify traces the message id of its URL, the batch delete the number of its ids

## REMOVED Requirements
