---
cairn: spec
capability: client
status: current
---

# Client

How a host runs the coroutines: the `GmailClient` and `GmailClientAsync` trait pair over io-http's `Http` vocabulary, and the std client implementing it.

### Requirement: The client trait pair runs coroutines over Http
`GmailClient` and `GmailClientAsync`, `GmailClientError` and `IO` SHALL build under the `client` feature with no std, `GmailClientStd` and `GmailClientOptions` under `std`. The pair SHALL each require `run`, running a coroutine over io-http's `Http` vocabulary, `http_auth` (the whole `Authorization` header value, a `SecretString`, which the coroutines take as it is) and `user_id`, and SHALL give every REST method, `batch`, `history_poll` and the passthrough `raw` as a default over them, the REST methods from one list expanded twice, list methods naming a singular target (`message_list`); the async twin's futures SHALL be `Send`. `GmailClientError::http_send_error` SHALL give the `HttpSendError` an exchange failed with (`Connect`, `Net`, or a `Send` reading the response), walking the source chain with io-http's `http_send_error`, `None` for a failure of Gmail's own and `None` for a request refused before any byte of it was sent (`HttpSendError::is_refused`: an unsupported scheme, a URL with no host, a head that cannot be serialised).

#### Scenario: A connection lost under a history poll round
- GIVEN a client whose host fails the listing with `Net(Eof)`
- WHEN `history_poll` runs
- THEN it fails with `HistoryPoll(Send(..))` and `http_send_error` gives `Net(Eof)`

#### Scenario: A request refused before it was sent
- GIVEN a request whose method is `GE T`, or a batch sent to an `ftp://` URL
- WHEN io-http's layer refuses it before opening any connection
- THEN the error converted to `GmailClientError` gives `None` from `http_send_error`

### Requirement: The std client keeps one connection per origin
`GmailClientStd` SHALL answer the requests of `Http` with io-http's `HttpClientStd`, its `HttpLayer` keeping one connection per origin over pimalaya-stream's `NetHost` (the API and the batch endpoint each keep their own), a read waiting `read_timeout`, 60 s by default (io-http's `HTTP_READ_TIMEOUT`), the family's deadline, which bounds the connect, the TLS handshake and each write too. `GmailClientStd::new(http_auth, opts)` SHALL take the header value as a `SecretString` and `GmailClientOptions`, and SHALL send nothing. The crate SHALL pick no TLS provider.

### Requirement: A host never follows a redirect
A host answering the requests of `Http` SHALL hand a 3xx response back unchanged and SHALL NOT follow it itself: every request carries the `Authorization` of `http_auth`, which following would send to an origin the coroutine never chose. A coroutine for which a redirect belongs to the protocol asks io-http's `HttpRedirectDecide` first, which the host answers to decide; no Gmail coroutine does. The docs of `GmailClient` and `GmailClientAsync` SHALL say so, with the profile the host stamps (`HttpYield::set_profile`) and the read deadline `run` owes the coroutines, which read with none of their own.

### Requirement: The std client offers HTTP/1.1
`GmailClientStd` SHALL offer `http/1.1` through ALPN, as io-http's `HttpClientStd` does, unless `tls.rustls.alpn` names protocols, which then replace it.

### Requirement: The passthrough sends a request as it is
`GmailClient::raw` and `GmailClientAsync::raw` SHALL send a request the caller built (with `gmail_request` and `http_auth`) through `gmail_send` and parse the 2xx body into the type asked.

### Requirement: A write is never sent again
io-http's layer, which `GmailClientStd` runs, SHALL send a request lost with a reused connection, before any byte of its response, once more only when its method is safe (GET for this crate). A write (POST, PUT, PATCH, DELETE), every `gmail_batch` included, lost that way SHALL fail with the network error that lost it, written once, which `GmailClientError::http_send_error` finds: its first attempt may have landed, so the caller reads the resource again before sending it again, a landed `messages.send` sending the mail twice, a landed delete reading as a 404. The docs of `GmailClient`, `GmailClientAsync` and `GmailClientStd` SHALL say so.

#### Scenario: A send lost on a reused connection
- GIVEN a host whose reused connection is lost before any byte of the response to `gmail_message_send`
- WHEN the method completes
- THEN it fails with that network error, the request written once, and `GmailClientError::http_send_error` finds it

### Requirement: The client module splits by concern
`v1::client` SHALL hold the `GmailClient` and `GmailClientAsync` traits, the macro writing them and `IO`; `v1::client::error` SHALL hold `GmailClientError`, `v1::client::std` `GmailClientStd` and `v1::client::connect` `GmailClientOptions`, with no re-export. `GmailClientOptions` SHALL hold no runtime, so that a future async client takes it as it is; it builds under `std` until io-http gives its read timeout without pimalaya-stream's `net`.
