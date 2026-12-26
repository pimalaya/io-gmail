---
cairn: delta
change: family-alignment
---

## ADDED Requirements

### Requirement: A host never follows a redirect (client)
A host answering the requests of `Http` SHALL hand a 3xx response back unchanged and SHALL NOT follow it itself: every request carries the `Authorization` of `http_auth`, which following would send to an origin the coroutine never chose. A coroutine for which a redirect belongs to the protocol asks io-http's `HttpRedirectDecide` first, which the host answers to decide; no Gmail coroutine does. The docs of `GmailClient` and `GmailClientAsync` SHALL say so, with the profile the host stamps (`HttpYield::set_profile`) and the read deadline `run` owes the coroutines, which read with none of their own.

### Requirement: The std client offers HTTP/1.1 (client)
`GmailClientStd` SHALL offer `http/1.1` through ALPN, as io-http's `HttpClientStd` does, unless `tls.rustls.alpn` names protocols, which then replace it.

### Requirement: The passthrough sends a request as it is (client)
`GmailClient::raw` and `GmailClientAsync::raw` SHALL send a request the caller built (with `gmail_request` and `http_auth`) through `gmail_send` and parse the 2xx body into the type asked.

## MODIFIED Requirements

### Requirement: The client trait pair runs coroutines over Http (client)
The pair, `GmailClientError` and `IO` SHALL build under the `client` feature with no std. They SHALL require `run`, `http_auth` (the whole `Authorization` header value, a `SecretString`) and `user_id`. List methods SHALL name a singular target (`message_list`). `GmailClientError::http_send_error` SHALL walk the source chain with io-http's `http_send_error`.

### Requirement: The std client keeps one connection per origin (client)
A read SHALL wait `read_timeout`, 60 s by default (`GMAIL_READ_TIMEOUT`). `GmailClientStd::new` SHALL take the header value as a `SecretString` and `GmailClientStdOptions`.

### Requirement: A redirect is never followed (responses)
The target SHALL show through io-http's `HttpUrlLog`: the scenario's message ends with `https://[REDACTED]@other.example.com/gmail/?token=[REDACTED]`.

### Requirement: The token can be replaced between rounds (history-poll)
Every request of a round SHALL carry the `http_auth` the round was given.

## REMOVED Requirements

None.
