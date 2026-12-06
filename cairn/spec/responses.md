---
cairn: spec
capability: responses
status: current
---

# Responses

How the coroutines read what the server answers: the 2xx bodies and the errors.

### Requirement: A value the crate does not know does not fail the response
Every enum read from a response (`GmailLabelType`, `GmailLabelListVisibility`, `GmailMessageListVisibility`, `GmailDisposition`, `GmailExpungeBehavior`, `GmailPopAccessWindow`, `GmailVerificationStatus`, `GmailSecurityMode`, `GmailFilterSizeComparison`) SHALL read a value outside its known ones as its `Unknown` variant. `Unknown` SHALL NOT be written back: serializing it fails, so a coroutine given a resource holding it fails with `GmailSendError::SerializeRequest` before any request is asked. An enum only written (a query parameter, a request field) stays closed.

#### Scenario: A label of a new type
- GIVEN a `users.labels.list` answer holding a label whose `type` is `shared`
- WHEN `gmail_label_list` reads it
- THEN the listing succeeds and the label's type is `Unknown`

#### Scenario: An unknown visibility sent back
- GIVEN a label whose list visibility is `Unknown`
- WHEN `gmail_label_update` runs with it
- THEN it fails with `SerializeRequest` and no request is asked

### Requirement: An API error carries the delay the server asked for
`GmailApiError::retry_after` SHALL hold the `Retry-After` header of the answer when it is a number of seconds, else the `retryDelay` of a `google.rpc.RetryInfo` item of `error.details[]`, else nothing. The date form of the header is not read. In a batch, each call's error SHALL read the header of its own inner answer.

#### Scenario: A header beside a RetryInfo
- GIVEN a 429 answer with `Retry-After: 7` and a `retryDelay` of `1.5s`
- WHEN a coroutine completes with it
- THEN `retry_after` is 7 seconds

### Requirement: A body that is not the error envelope is summarised
When a non-2xx body is not the JSON error envelope, the error message SHALL be made from its first 4096 bytes only: the text of the `title` element when there is one, else the text without markup and with whitespace collapsed, cut at 200 characters and followed by an ellipsis when longer.

#### Scenario: An HTML error page
- GIVEN a 502 answer whose body is an HTML page titled `502 Bad Gateway`
- WHEN the error is built
- THEN its message is `502 Bad Gateway`

### Requirement: The response is held as its body alone while it is parsed
The read buffer is the host's. `gmail_send` SHALL keep nothing of the response but its body while it parses it, so that reading a response holds no more than its body beside the value parsed from it, plus what the host buffers; io-http's layer reserves a body answered with its length once, and moves it out of the read buffer as it reads it.

#### Scenario: A raw message of 4 MiB
- GIVEN a `users.messages.get` answer whose `raw` field holds 4 MiB, read through io-http's layer by 16 KiB, or handed whole by a host answering `HttpSend`
- WHEN `gmail_message_get` completes
- THEN the peak of live bytes allocated meanwhile stays under 8 MiB and 64 KiB read by the layer, and, handed whole, under 4 MiB and 64 KiB over the response already held, so that a second copy of the body fails it

### Requirement: A redirect is never followed
A 301, 302, 303, 307 or 308 carrying a location (`HttpRedirect::from_response`) SHALL fail with `GmailSendError::UnexpectedRedirect` carrying the URL it names, whose message and whose `Debug` show it through io-http's `HttpUrlLog`: the userinfo marked `[REDACTED]@`, the query values redacted behind their keys, no fragment. Any other non-2xx status, a 3xx without a usable location included, SHALL fail with `GmailSendError::Api`: a 300, 304, 305 or 306 reads as its status, none of them being a redirect under io-http's `HttpRedirect` rules.

#### Scenario: A redirect carrying a token
- GIVEN a server answering 302 to `https://alice:hunter2@other.example.com/gmail/?token=s3cr3t`
- WHEN `gmail_send` reads it
- THEN it fails with `UnexpectedRedirect` holding that URL, its message ends with `https://[REDACTED]@other.example.com/gmail/?token=[REDACTED]`, and neither its message nor its `Debug` holds `hunter2` or `s3cr3t`

### Requirement: An error message says its own level once
Every error SHALL be written by hand, with its own `Display` and `Error`, and no derive crate. A `Display` SHALL never print the error it wraps, which `source()` alone returns, so that a chain walked through `source()` says each level once; a variant holding only a cause opaque to the caller (the reason of `GmailSendError::InvalidRequest`) MAY print it. A transparent variant (`GmailSendError::Api`, `GmailBatchResponseError::Api`, `GmailHistoryPollError::Send`, every variant of `GmailClientError`) SHALL show its inner error's message and hand on its inner error's source.

#### Scenario: A connection that could not open
- GIVEN `GmailSendError::Send` holding io-http's `HttpSendError::Connect`
- WHEN its chain is walked through `source()`
- THEN it reads "Gmail HTTP request failed", then io-http's "HTTP send failed: cannot connect", then the network error, no message repeating another

### Requirement: Only a safe method is worth sending again on a 5xx
`GmailApiError` SHALL carry the method of the refused request in `method`, which the exchange fills in, and the batch for each call from that call's own method, and `GmailApiError::parse` leaves empty. `GmailApiError::is_retryable`, and `GmailSendError::is_retryable` and `GmailBatchResponseError::is_retryable` over it, SHALL be true for a rate limit (`is_rate_limited`) whatever the method, Google having taken none of it, and for a 500, 502, 503 or 504 only when the method is safe (GET, HEAD, OPTIONS, TRACE): a write answered by a 5xx may have landed, and sent again could apply twice or read as a 404. An empty method SHALL read as a write. A batch call left unanswered stays worth sending again (`GmailBatchResponseError::Missing`).

#### Scenario: A deletion answered 503
- GIVEN `gmail_label_delete` answered 503
- WHEN the caller asks `is_retryable`
- THEN it is false, while a `labels.list` answered 503 and a deletion answered 429 are worth sending again

#### Scenario: A batch answered 503 call by call
- GIVEN a batch of a `messages.get`, a `message_delete` and a `message_modify`, each answered 503
- WHEN the caller asks each answer `is_retryable`
- THEN only the `messages.get` is worth sending again
