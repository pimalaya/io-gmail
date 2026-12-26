---
cairn: delta
change: coroutine-v2
---

# Delta

## ADDED Requirements

### Requirement: Every method is an async fn asking HttpSend
Every coroutine SHALL be a plain `async fn` on io-free, named after master's struct in snake case (`GmailLabelGet` gives `gmail_label_get`), taking `Io<V>` then the arguments of master's `new`, and SHALL bound its vocabulary by `Yields<HttpSend>` only, so that a host answers it with io-http's layer or with an HTTP stack of its own. Every call SHALL go through one exchange, `gmail_send` (the batch through `gmail_exchange`, which `gmail_send` runs), asking one `HttpSend` with the default `NetProfile` and body bound; a coroutine failing before its request (an id refused, a body that does not serialise, a token refused, an invalid batch) SHALL ask nothing. No output SHALL carry `keep_alive`: connections are the host's.

#### Scenario: A platform HTTP stack
- GIVEN a host answering `HttpSend` with its own stack
- WHEN `gmail_profile_get` runs
- THEN the host receives one `GET /gmail/v1/users/me/profile` and the coroutine completes with the profile it answered, no network request asked

### Requirement: A redirect is never followed
A 301, 302, 303, 307 or 308 carrying a location (`HttpRedirect::from_response`) SHALL fail with `GmailSendError::UnexpectedRedirect` carrying the URL it names, whose message and whose `Debug` show it without userinfo, query or fragment. Any other non-2xx status, a 3xx without a usable location included, SHALL fail with `GmailSendError::Api`. Master failed any 3xx carrying a location with `UnexpectedRedirect`; a 300, 304, 305 or 306 now reads as its status, as io-http's `HttpRedirect` rules (none of them redirects).

#### Scenario: A redirect carrying a token
- GIVEN a server answering 302 to `https://alice:hunter2@other.example.com/gmail/?token=s3cr3t`
- WHEN `gmail_send` reads it
- THEN it fails with `UnexpectedRedirect` holding that URL, its message ends with `https://other.example.com/gmail/`, and neither its message nor its `Debug` holds `hunter2` or `s3cr3t`

### Requirement: A history poll round asks nothing but HTTP
`gmail_history_poll(io, auth, user_id, mailbox, history_id)` SHALL run one round and give a `GmailHistoryPollEvent` carrying the cursor of the next round (`history_id()`): without `history_id`, `Started` with the cursor of `users.getProfile`; with one, `Diff` with the changes since it, or `Expired` with the cursor of `users.getProfile` when the listing answers 404. It SHALL ask no clock and no sleep: the caller runs the next round `GMAIL_HISTORY_POLL_INTERVAL` (30 s) later. A listing naming no cursor SHALL leave the one given.

#### Scenario: A watch from scratch
- GIVEN a profile whose history id is `100`
- WHEN a round runs without a cursor
- THEN it gives `Started("100")` after one `users.getProfile` request

### Requirement: The client trait pair runs coroutines over Http
`GmailClient` and `GmailClientAsync` SHALL each require `run`, running a coroutine over io-http's `Http` vocabulary, `auth` and `user_id`, and SHALL give every REST method, `batch` and `history_poll` as a default over them, from one list expanded twice; the async twin's futures SHALL be `Send`. `GmailClientError::http_send_error` SHALL give the `HttpSendError` an exchange failed with (`Connect`, `Net`, or a `Send` reading the response), walking the source chain, `None` for a failure of Gmail's own and `None` for a request refused before any byte of it was sent (`HttpSendError::is_refused`: an unsupported scheme, a URL with no host, a head that cannot be serialised), as io-jmap and io-msgraph give it.

#### Scenario: A connection lost under a history poll round
- GIVEN a client whose host fails the listing with `Net(Eof)`
- WHEN `history_poll` runs
- THEN it fails with `HistoryPoll(Send(..))` and `http_send_error` gives `Net(Eof)`

#### Scenario: A request refused before it was sent
- GIVEN a request whose method is `GE T`, or a batch sent to an `ftp://` URL
- WHEN io-http's layer refuses it before opening any connection
- THEN the error converted to `GmailClientError` gives `None` from `http_send_error`

### Requirement: The std client keeps one connection per origin
`GmailClientStd` SHALL answer the requests of `Http` with io-http's `HttpClientStd`, its `HttpLayer` keeping one connection per origin over pimalaya-stream's `NetHost` (the API and the batch endpoint each keep their own), a read waiting `read_timeout`, 30 s by default (`GMAIL_READ_TIMEOUT`, master's stream read timeout), which bounds the connect, the TLS handshake and each write too. `GmailClientStd::new` SHALL send nothing. The crate SHALL pick no TLS provider.

### Requirement: The response is held as its body alone while it is parsed
The read buffer is the host's. `gmail_send` SHALL keep nothing of the response but its body while it parses it, so that reading a response holds no more than its body beside the value parsed from it, plus what the host buffers; io-http's layer reserves a body answered with its length once, and moves it out of the read buffer as it reads it.

#### Scenario: A raw message of 4 MiB
- GIVEN a `users.messages.get` answer whose `raw` field holds 4 MiB, read through io-http's layer by 16 KiB, or handed whole by a host answering `HttpSend`
- WHEN `gmail_message_get` completes
- THEN the peak of live bytes allocated meanwhile stays under 8 MiB and 64 KiB read by the layer, and, handed whole, under 4 MiB and 64 KiB over the response already held, so that a second copy of the body fails it

### Requirement: The token can be replaced between rounds
Every request of a round SHALL carry the `auth` the round was given, so that a caller replaces an expiring token between two rounds.

#### Scenario: A token replaced between rounds
- GIVEN a round that gave the cursor `200`
- WHEN the next round runs with another token
- THEN its listing carries `startHistoryId=200` and the new token

### Requirement: A round is reported whole or not at all
A message added in a round and gone when fetched (404) SHALL be left out of the diff. Any other error on a message fetch, a listing or a profile SHALL fail the round with that error, without a diff, so that the cursor given still covers what was not reported.

#### Scenario: A throttled message fetch
- GIVEN a round listing two added messages, the fetch of the first answering 429
- WHEN the round runs
- THEN it fails with the rate limit error, gives no diff and does not fetch the second

### Requirement: The listing of a round is bounded
A round SHALL read at most `GMAIL_HISTORY_POLL_MAX_PAGES` pages, failing with `GmailHistoryPollError::TooManyPages` when the last of them names a next page, and SHALL fail with `GmailHistoryPollError::RepeatedPageToken` when a page names as next the token it was asked with.

## MODIFIED Requirements

Every requirement of the current spec naming a coroutine struct (`GmailSend`, `GmailLabelGet`, `GmailProfileGet`, `GmailLabelsList`, `GmailLabelUpdate`, `GmailMessageGet`, `GmailMessageModify::new`, `GmailBatch`) names its function after this change (`gmail_send` and the request builders `gmail_request`, `gmail_request_json` and `gmail_request_with`, `gmail_label_get`, `gmail_profile_get`, `gmail_labels_list`, `gmail_label_update`, `gmail_message_get`, `gmail_message_modify`, `gmail_batch`), its behaviour unchanged unless a block below says otherwise. "When it is built" reads "before any request is asked".

### Requirement: The token is one header value
Every request builder (`gmail_request`, `gmail_request_json`, `gmail_request_with`, and the batch's) SHALL refuse a bearer token holding a control character (CR, LF, tab and DEL included) with `GmailSendError::InvalidRequest`, so that every coroutine fails before any request is asked. The error message SHALL NOT quote the token. No request SHALL set `Host` by hand: the host's serialiser writes it from the URL.

#### Scenario: A token read with its trailing line feed
- GIVEN a token ending with a line feed
- WHEN `gmail_profile_get` runs with it
- THEN it fails with `InvalidRequest` and no request is asked

### Requirement: Reading the answer is bounded by the calls
`gmail_batch` SHALL read the parts of the answer one at a time, in a single pass over the lines of the body, and SHALL stop once every call has its answer or after twice as many parts as calls. A call whose part lies beyond that bound SHALL be answered `GmailBatchResponseError::Missing`, like a call the answer left out. The batch SHALL stay one `HttpSend`, the `multipart/mixed` body up and the `multipart/mixed` answer back.

### Requirement: The watch starts from the profile or from a stored cursor
A round without a cursor SHALL take it from `users.getProfile` and give `Started`, nothing listed (master's `new`, whose sleep before the first tick is the caller's now). A round with the cursor the caller stored SHALL list from it at once, without a profile request (master's `resume_from`). Both SHALL fail with `GmailHistoryPollError::MissingHistoryId` when the cursor is missing or empty, the empty one before any request, and no `users.history.list` request SHALL carry an empty `startHistoryId`.

#### Scenario: A cursor stored from the last diff
- GIVEN the cursor `100`
- WHEN a round runs from it
- THEN its first request is `users.history.list` with `startHistoryId=100`, and it gives a diff

#### Scenario: A profile without history id
- GIVEN a profile answer carrying no `historyId`
- WHEN a round runs without a cursor
- THEN it fails with `MissingHistoryId` and sends no listing

### Requirement: An expired cursor is reported
When `users.history.list` answers 404, the round SHALL take the current cursor from `users.getProfile`, then give `GmailHistoryPollEvent::Expired` carrying it. It SHALL NOT start over without that event. The new cursor is taken before the event so that a full resync run by the caller on receiving it overlaps the next diffs, leaving no gap.

#### Scenario: A cursor out of the retained window
- GIVEN a round whose listing answers 404, then a profile whose history id is `300`
- WHEN the round runs
- THEN it gives `Expired("300")` after two requests

## REMOVED Requirements

### Requirement: The receive buffer is released before the body is parsed
Replaced by "The response is held as its body alone while it is parsed" (ADDED): the read buffer is the host's now, the coroutine holding no `remaining` to drop.

### Requirement: The token can be replaced between ticks
Replaced by "The token can be replaced between rounds" (ADDED): the history poll runs one round per call.

### Requirement: A tick is reported whole or not at all
Replaced by "A round is reported whole or not at all" (ADDED): the history poll runs one round per call.

### Requirement: The listing of a tick is bounded
Replaced by "The listing of a round is bounded" (ADDED): the history poll runs one round per call.

### Requirement: A completed watch stays completed
A round keeps no state between two calls: there is no watch left to resume after an error, so `GmailHistoryPollError::Completed` goes. The caller runs the next round from the cursor of the last event it got.
