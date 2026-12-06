---
cairn: spec
capability: client
status: current
---

# Client

How a host runs the coroutines: the `GmailClient` and `GmailClientAsync` trait pair over io-http's `Http` vocabulary, and the std client implementing it.

### Requirement: The client trait pair runs coroutines over Http
`GmailClient` and `GmailClientAsync` SHALL each require `run`, running a coroutine over io-http's `Http` vocabulary, `auth` and `user_id`, and SHALL give every REST method, `batch` and `history_poll` as a default over them, from one list expanded twice; the async twin's futures SHALL be `Send`. `GmailClientError::http_send_error` SHALL give the `HttpSendError` an exchange failed with (`Connect`, `Net`, or a `Send` reading the response), walking the source chain, `None` for a failure of Gmail's own and `None` for a request refused before any byte of it was sent (`HttpSendError::is_refused`: an unsupported scheme, a URL with no host, a head that cannot be serialised).

#### Scenario: A connection lost under a history poll round
- GIVEN a client whose host fails the listing with `Net(Eof)`
- WHEN `history_poll` runs
- THEN it fails with `HistoryPoll(Send(..))` and `http_send_error` gives `Net(Eof)`

#### Scenario: A request refused before it was sent
- GIVEN a request whose method is `GE T`, or a batch sent to an `ftp://` URL
- WHEN io-http's layer refuses it before opening any connection
- THEN the error converted to `GmailClientError` gives `None` from `http_send_error`

### Requirement: The std client keeps one connection per origin
`GmailClientStd` SHALL answer the requests of `Http` with io-http's `HttpClientStd`, its `HttpLayer` keeping one connection per origin over pimalaya-stream's `NetHost` (the API and the batch endpoint each keep their own), a read waiting `read_timeout`, 30 s by default (`GMAIL_READ_TIMEOUT`), which bounds the connect, the TLS handshake and each write too. `GmailClientStd::new` SHALL send nothing. The crate SHALL pick no TLS provider.
