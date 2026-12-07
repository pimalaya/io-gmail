# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **BREAKING**: Ported the crate onto [io-free](https://github.com/pimalaya/io-free) and io-http's exchange request. Every coroutine is now an `async fn(io, ..)` asking io-http's `HttpSend` of its host, bound by `Yields<HttpSend>` only, in place of `GmailCoroutine::resume` with the `WantsRead` and `WantsWrite` yields. `GmailFooBar::new(..)` becomes `gmail_foo_bar(io, ..)`, its other arguments unchanged (`GmailLabelGet` is `gmail_label_get`, `GmailMessagesBatchDelete` is `gmail_messages_batch_delete`, `GmailProfileGet` is `gmail_profile_get`, `GmailStop` is `gmail_stop`, and so on); errors, params and resources keep their names. The `coroutine` module, `GmailCoroutine`, `GmailCoroutineState`, `GmailYield` and `gmail_try!` are gone. A host answers the requests with io-http's layer, or with an HTTP stack of its own; every request carries the default `NetProfile`.
- **BREAKING**: Dropped `keep_alive` from the outputs: connections are the host's. Every coroutine returns its parsed response, `GmailSendOutput` is gone.
- **BREAKING**: Replaced `GmailSend` with one exchange, `gmail_send(io, request)`, and the request builders `gmail_request(auth, method, url)`, `gmail_request_json(auth, method, url, body)` and `gmail_request_with(auth, method, url, content_type, body)` in place of `GmailSend::get`, `delete`, `post_json`, `put_json`, `patch_json` and `with_method`. The builders still refuse a token holding a control character with `InvalidRequest`; no request sets `Host` by hand any more, the host's serialiser writes it from the URL.
- **BREAKING**: Turned the URL helpers shared with the batch into free functions: `GmailMessageGet::url` is `gmail_message_get_url`, and likewise `gmail_message_modify_url`, `gmail_message_trash_url`, `gmail_message_untrash_url` and `gmail_message_delete_url`.
- **BREAKING**: Changed `GmailSendError::Send` to embed io-http's `HttpSendError` (`Connect` before any byte was written, `Net` once the exchange started, `Send` for what the exchange read, or a request refused before it was sent, which `HttpSendError::is_refused` tells) in place of `Http11SendError`, and `UnexpectedRedirect` to carry the URL the redirect names.
- **BREAKING**: Stopped reading a 300, 304, 305 or 306 carrying a location as a redirect: it fails as its status, `Api(status)`, in place of `UnexpectedRedirect`. Only a 301, 302, 303, 307 or 308 carrying a location redirects (io-http's `HttpRedirect::from_response`).
- **BREAKING**: Replaced `GmailBatch::new` and `with_url` with `gmail_batch(io, auth, requests)` and `gmail_batch_with_url(io, auth, url, requests)`, one `HttpSend` each, returning the `Vec<GmailBatchResponse<T>>`.
- **BREAKING**: Replaced `GmailHistoryPoll` with `gmail_history_poll(io, auth, user_id, mailbox, history_id)`, one round of the watch: without a cursor it gives `GmailHistoryPollEvent::Started` with the current one; with one it gives `Diff`, or `Expired` with the current cursor. Each event carries the cursor of the next round (`history_id()`). The coroutine never waits: the caller runs the next round `GMAIL_HISTORY_POLL_INTERVAL` (30 s) later. `GmailHistoryPollYield`, `resume_from`, the `auth` field and `GmailHistoryPollError::Completed` are gone.
- **BREAKING**: Changed `gmail_message_import` to take its flags as `GmailMessageImportParams` (`internal_date_source`, `deleted`, `never_mark_spam`, `process_for_calendar`).
- **BREAKING**: Replaced the blocking client with the `GmailClient` and `GmailClientAsync` trait pair, every method of the REST surface (plus `batch` and `history_poll`) a default over `run`, `auth` and `user_id` (`GmailClientAsync` requiring `Send` only, its futures `Send`), and `GmailClientStd` implements it over io-http's `HttpClientStd` on pimalaya-stream's `NetHost`, one connection kept per origin. `GmailClientStd::new(token, opts)` takes no stream; `connect`, `set_stream`, the `stream` field and the `GmailStream` trait are gone. Methods return the parsed response. `GmailClientStdError` is renamed `GmailClientError`, with `Send`, `HistoryPoll` and `Transport` (a failure of an implementor's own transport).
- **BREAKING**: Removed the `rustls-ring`, `rustls-aws`, `native-tls` and `vendored` features, and the `anyhow` dependency: an application picks its TLS provider on pimalaya-stream. `default` is now `["client", "std"]`; `client` pulls io-free, `std` io-http's `std` and pimalaya-stream with `net`.
- **BREAKING**: Renamed `GmailClientStdConnectOptions` to `GmailClientStdOptions`, the client having no `connect`, adding `read_timeout`, 60 s by default (io-http's `HTTP_READ_TIMEOUT`, the family's deadline; `connect` set 30 s on its stream before), bounding the connect, the TLS handshake and each write too, each socket operation having the whole timeout; a caller building the options as a struct literal adds the field or `..Default::default()`. The std client offers `http/1.1` through ALPN unless `tls.rustls.alpn` names protocols, which then replace it.
- Redacted the URLs the crate logs, and the target of `GmailSendError::UnexpectedRedirect` in its message and its `Debug`: they show through io-http's `HttpUrlLog`, the userinfo marked `[REDACTED]@`, the query values redacted behind their keys, no fragment.
- Stopped logging request bodies: the trace of a message (`gmail_message_send`, `gmail_message_insert`, `gmail_message_import`) printed the raw email, the trace of a draft (`gmail_draft_create`, `gmail_draft_update`, `gmail_draft_send`) the draft with its raw message, `gmail_batch` each call with its body, the label, filter, send-as, delegate, forwarding address, watch and settings writes their whole body, and the modify, batch modify and batch delete coroutines the label and message ids of their body. A coroutine now traces what identifies its request (the draft id, the label id, the message or thread id of a modify, the number of ids of a batch modify or delete, the send-as, delegate or forwarding address, the watch topic; the id, method and body length of each batch call), and `gmail_request_with` the length of the body. The `Debug` of `GmailBatchRequest` shows the length of its body in place of the body. A response body is still traced (`out: ...`).
- **BREAKING**: Changed the credential to the whole `Authorization` header value, held as a `SecretString`, as in io-jmap and io-msgraph: every coroutine and request builder taking `auth: &HttpAuthBearer` now takes `http_auth: &SecretString` (`gmail_request`, `gmail_request_json`, `gmail_request_with`, `gmail_batch`, `gmail_batch_with_url`, `gmail_history_poll` and every REST coroutine). Write `&SecretString::from(format!("Bearer {token}"))`. A value holding a control character is still refused with `InvalidRequest`.
- **BREAKING**: Changed `GmailClientStd::new(token: impl ToString, opts)` to `GmailClientStd::new(http_auth: SecretString, opts)`, and its `auth: HttpAuthBearer` field is `http_auth: SecretString`; the trait accessor `auth()` of `GmailClient` and `GmailClientAsync` is `http_auth() -> &SecretString`, and `context()` gives a `(SecretString, String)`.
- **BREAKING**: Renamed the lists with a singular target, as across the family: the coroutines `gmail_labels_list`, `gmail_messages_list`, `gmail_messages_batch_delete`, `gmail_messages_batch_modify`, `gmail_threads_list`, `gmail_drafts_list`, `gmail_delegates_list`, `gmail_filters_list` and `gmail_forwarding_addresses_list` are now `gmail_label_list`, `gmail_message_list`, `gmail_message_batch_delete`, `gmail_message_batch_modify`, `gmail_thread_list`, `gmail_draft_list`, `gmail_delegate_list`, `gmail_filter_list` and `gmail_forwarding_address_list`; the client methods drop the `gmail_` prefix the same way (`labels_list` is `label_list`, `messages_list` is `message_list`, and so on); the types `GmailLabelsListResponse`, `GmailMessagesListParams`, `GmailMessagesListResponse`, `GmailThreadsListParams`, `GmailThreadsListResponse`, `GmailDraftsListParams`, `GmailDraftsListResponse`, `GmailDelegatesListResponse`, `GmailFiltersListResponse` and `GmailForwardingAddressesListResponse` are now `GmailLabelListResponse`, `GmailMessageListParams`, `GmailMessageListResponse`, `GmailThreadListParams`, `GmailThreadListResponse`, `GmailDraftListParams`, `GmailDraftListResponse`, `GmailDelegateListResponse`, `GmailFilterListResponse` and `GmailForwardingAddressListResponse`. The module paths (`rest::messages::list`) keep the REST resource names.
- Moved the `v1::client` trait pair under the `client` feature with no std: the `GmailClient` and `GmailClientAsync` pair, `GmailClientError` and `IO` need neither pimalaya-stream nor std; `GmailClientStd` and `GmailClientStdOptions` stay under `std`. `client` now pulls secrecy.
- **BREAKING**: Wrote every error by hand: the crate no longer depends on thiserror, and no error message repeats the message of the error it wraps, which `source()` alone returns, so a caller prints the whole cause by walking the source chain. `GmailSendError::Send`, `SerializeRequest`, `ParseResponse` and `ParseUrl` and `GmailBatchResponseError::ParseResponse` no longer print their cause; `GmailSendError::Api`, `GmailBatchResponseError::Api`, `GmailHistoryPollError::Send` and every `GmailClientError` variant stay transparent.
- **BREAKING**: Changed `GmailApiError::is_retryable`, and `GmailSendError::is_retryable` and `GmailBatchResponseError::is_retryable` with it, to key a 5xx on the request's method, which the new `GmailApiError::method` holds, filled by the exchange and, in a batch, by each call's own method: a 5xx (500, 502, 503, 504) is worth sending again only to a safe method (GET, HEAD, OPTIONS, TRACE), since a write answered by one may have landed, while a rate limit stays worth it whatever the method. An error built by `GmailApiError::parse` carries no method and reads as a write. `GmailSendError::Api` now holds a `Box<GmailApiError>`, as io-msgraph's does, to keep the error small.
- **BREAKING**: Renamed `GmailClientStdOptions` to `GmailClientOptions`: it holds pimalaya-stream's `Tls` and `Proxy` and no blocking runtime, which a future async client would take too.
- **BREAKING**: Split `v1::client` by concern, with no re-export: `GmailClientError` is now `v1::client::error::GmailClientError`, `GmailClientStd` is `v1::client::std::GmailClientStd` and `GmailClientOptions` is `v1::client::connect::GmailClientOptions`; the traits and `IO` stay in `v1::client`.
- Raised the minimum supported Rust version from 1.89 to 1.92, the family's single MSRV, the threshold io-imap's and io-smtp's async clients need.

### Added

- Added `GmailClient::raw` and `GmailClientAsync::raw`, the passthrough, as in io-jmap and io-msgraph: it sends a request built with `gmail_request` as it is and parses the 2xx body into the type asked.
- Added `GmailClientStd::http`, the HTTP client underneath, and `GmailClientStd::default_alpn`, the ALPN list a Gmail TLS handshake offers (`["http/1.1"]`).
- Added `v1::client::IO`, the vocabulary token every client method runs with.
- Added `GmailClientError::http_send_error`, the `HttpSendError` an exchange failed with, found through the source chain, `None` for a request refused before any byte of it was sent (`HttpSendError::is_refused`).

### Removed

- **BREAKING**: Removed the `v1::query` module for io-http's `rfc3986::query`, the family's one query serializer: `to_query_pairs` is `http_query_serialize`, `to_field_pairs` is `http_query_field_serialize`, `is_false` is `http_query_is_false` and `GmailQueryError` is `HttpQuerySerializeError`, which still converts into `GmailSendError::InvalidRequest`. `client` enables `io-http/serde`. No request changes on the wire.

### Fixed

- Fixed `cargo build --no-default-features --all-targets`: each integration test declares the feature it needs.
- Stopped the `Debug` of `GmailSmtpMsa` printing the password of the SMTP relay: it shows `[REDACTED]` in its place.

## [0.10.0] - 2026-11-21

### Changed

- Moved to io-http 0.9; `client` enables `io-http/client`.
- **BREAKING**: Renamed the `client` feature, which gated the blocking client, to `std`.

  A consumer naming it moves to the new name:

  ```toml
  # before
  io-gmail = { version = "0.9", default-features = false, features = ["client"] }
  # after
  io-gmail = { version = "0.10", default-features = false, features = ["std"] }
  ```

- **BREAKING**: Changed the `client` feature to gate the coroutines (`coroutine`, `v1::send`, `v1::query`, `v1::batch`, `v1::history_poll` and every method submodule of `v1::rest`) and the io-http, log, serde_json and url dependencies.

  It is on by default and implied by `std` and the TLS features. A consumer turning default features off to drive the coroutines itself adds it:

  ```toml
  # before
  io-gmail = { version = "0.9", default-features = false }
  # after
  io-gmail = { version = "0.10", default-features = false, features = ["client"] }
  ```

  The resource types of `v1::rest` stay compiled without it.

## [0.9.0] - 2026-11-15

### Added

- Added the public fields `GmailBatchRequest::method` and `GmailBatchRequest::body`. **Breaking change.**

  A batch call is any `GET`, `POST`, `PUT`, `PATCH` or `DELETE`, with an optional JSON body refused on a `GET`. A `GmailBatchRequest` built as a struct literal needs the new fields, or `..Default::default()`, whose method is `GET`.

- Added `GmailBatchRequest::message_modify`, the batched form of `users.messages.modify`.

- Added `GmailBatchRequest::message_trash`, the batched form of `users.messages.trash`.

- Added `GmailBatchRequest::message_untrash`, the batched form of `users.messages.untrash`.

- Added `GmailBatchRequest::message_delete`, the batched form of `users.messages.delete`.

- Added `GmailMessageModify::url`, `GmailMessageTrash::url`, `GmailMessageUntrash::url` and `GmailMessageDelete::url`.

## [0.8.0] - 2026-11-13

### Changed

- **BREAKING**: Changed the pimalaya-stream dependency to 0.4.

  Its `tls::Tls` moved the trusted certificate from `cert` to `server`, and gained `client`, the certificate presented when the server asks for one (mutual TLS).

- **BREAKING**: Changed the io-http dependency to 0.8.

## [0.7.0] - 2026-11-13

### Added

- Added `gmail_api_url`, building a Gmail API URL from path segments.

- Added a `batch` fuzz target, run from the `fuzz` devShell.

- Added `GmailHistoryPoll::resume_from`, starting the watch from a stored history cursor.

  Its first tick runs at once, without sleeping.

- Added the public field `GmailHistoryPoll::auth`, the bearer of the requests the watch builds from then on.

  Replacing it between ticks lets a watch outlive its access token.

- Added `GmailHistoryPollYield::Expired`, yielded once the watch started over from the current history cursor because its own expired. **Breaking change.**

  It carries the new cursor; the changes before it are lost and the caller resyncs in full. The watch used to start over without a word.

- Added `GmailHistoryPollError::MissingHistoryId`, `TooManyPages`, `RepeatedPageToken` and `Completed`. **Breaking change.**

- Added `GMAIL_HISTORY_POLL_MAX_PAGES`, the number of `users.history.list` pages a tick reads at most.

- Added an `Unknown` variant to `GmailLabelType`, `GmailLabelListVisibility`, `GmailMessageListVisibility`, `GmailDisposition`, `GmailExpungeBehavior`, `GmailPopAccessWindow`, `GmailVerificationStatus`, `GmailSecurityMode` and `GmailFilterSizeComparison`. **Breaking change.**

  A value this crate does not know reads as `Unknown`, where it failed the whole response. Serializing `Unknown` fails, so it is never written back.

- Added `GmailApiError::retry_after`, the delay the server asked for: the `Retry-After` header in its seconds form, else the `retryDelay` of `google.rpc.RetryInfo`. **Breaking change.**

  A `GmailApiError` built as a struct literal needs the new field.

- Added `GmailSendError::retry_after` and `GmailBatchResponseError::retry_after`, the latter reading the header of the call's own answer.

### Changed

- **BREAKING**: Changed the io-http dependency to 0.7.

  `GmailSendError::Send` carries io-http 0.7's `Http11SendError`, which fails with `InvalidRequest`, `UnsupportedTransferCoding` and `TooManyInterimResponses`. The `HttpAuthBearer` the coroutines take has no `Display`.

- Changed `GmailSend::get`, `GmailSend::delete` and `GmailSend::with_method` to return a `Result`. **Breaking change.**

  They fail with `GmailSendError::InvalidRequest` on a bearer token holding a control character.

- Changed `GmailBatch` to read at most twice as many answered parts as calls. **Behaviour change.**

  A call answered beyond that bound reads as `GmailBatchResponseError::Missing`.

- Changed `GmailHistoryPoll` to complete with the error of a failed message fetch. **Behaviour change.**

  It used to report the diff without the message and move its cursor past it. Only a message gone since its listing (404) is still skipped.

- Changed `GmailHistoryPoll` to complete with `GmailHistoryPollError::Completed` when resumed after completion, where it panicked.

- Changed `to_query_pairs` and `to_field_pairs` to return a `Result`. **Breaking change.**

  A value that is not flat fails with `GmailQueryError`, which the coroutines return as `GmailSendError::InvalidRequest`. The request used to go out without its parameters.

- Changed the message of an error whose body is not Gmail's JSON envelope to a summary of at most 200 characters. **Behaviour change.**

  It is the `title` of an HTML page, else its text without markup; it used to be the whole body.

### Fixed

- Fixed ids, label ids, attachment ids, user ids and email addresses going into request paths unencoded: each is now one percent-encoded path segment, so a `?`, `#`, `/` or `..` in it no longer cuts the path or reaches another resource.

- Fixed an empty, `.` or `..` id reaching the parent collection: `gmail_api_url` now refuses it with `GmailSendError::InvalidRequest`.

- Fixed an id holding a tab or a line break reaching the resource named without it, or the parent collection for `.`, tab, `.`: `gmail_api_url` now refuses it with `GmailSendError::InvalidRequest`.

- Fixed a bearer token holding a line break or another control character reaching the `Authorization` header: every coroutine now refuses it with `GmailSendError::InvalidRequest`.

- Fixed `GmailBatchRequest::get` keeping the fragment of its URL in the inner request target.

  `GmailBatch` also refuses a request path holding `#`.

- Fixed the batch answer parser listing every delimiter and part of the body before matching any: it now reads one part at a time, in a single pass over the lines.

- Fixed `GmailHistoryPoll` listing from an empty cursor when the profile carries no history id: it now completes with `GmailHistoryPollError::MissingHistoryId`.

- Fixed `GmailHistoryPoll` following page tokens without end: a tick stops at `GMAIL_HISTORY_POLL_MAX_PAGES` pages or on a repeated token.

- Fixed the receive buffer staying allocated while a response body is parsed.

  A raw message answered with its length is held twice at peak while it is read, where it was held three times.

## [0.6.0] - 2026-11-04

### Added

- Added `GmailRawDecodeError`, returned by `decode_raw` for input outside base64url.

### Changed

- Replaced the base64 crate with [base64-codec](https://crates.io/crates/base64-codec) for `decode_raw` and `encode_raw`.

  It runs on the CPU token the application installs with `simd_cpu::SimdCpu::install_detected`, the portable baseline when none is.

- Changed `decode_raw` to fail with `GmailRawDecodeError` instead of `base64::DecodeError`. **Breaking change.**

- Bumped io-http to 0.6. **Breaking change.**

  The coroutines take its `HttpAuthBearer`, so consumers bump it in step.

- Raised the minimum supported Rust version from 1.88 to 1.89.

## [0.5.0] - 2026-10-07

### Added

- Added `v1::batch::GmailBatch`, sending up to 100 `GET` calls in one `multipart/mixed` request to `https://www.googleapis.com/batch/gmail/v1` (Google advises 50 or fewer for Gmail).

  Calls are `GmailBatchRequest::message_get` (`users.messages.get` with its format and metadata headers) or `GmailBatchRequest::get` on any Gmail API URL. The answer is one `GmailBatchResponse` per call, in the order of the calls whatever the order of the parts, carrying the inner status and either the parsed body or a `GmailBatchResponseError` (`Api` with the whole `GmailApiError`, `ParseResponse`, or `Missing` for a call the answer left out), so throttled calls are retried alone and 404s read as gone. `GmailBatch::with_url` targets another endpoint.

- Added `GmailMessageGet::url`, the `users.messages.get` URL shared with its batched form.

- Added `GmailApiError`, Google's error envelope kept whole: the status, the message, the reasons of `error.errors[]`, the canonical `error.status` and the reasons of `error.details[]`.

  Callers match codes instead of text through `has_reason`, `is_rate_limited` (429, `RESOURCE_EXHAUSTED`, or a 403 for `rateLimitExceeded`, `userRateLimitExceeded`, `quotaExceeded` or `RATE_LIMIT_EXCEEDED`; the daily quota is not a rate limit), `is_retryable` and `is_not_found`.

- Added `GmailSendError::api`, `is_rate_limited`, `is_not_found` and `is_history_expired`, the last one telling a `users.history.list` 404 (the `startHistoryId` is too old or unknown).

### Changed

- Changed `GmailSendError::Api` to carry a `GmailApiError`. **Breaking change.**

  `GmailSendError::Api { status, message }` becomes `GmailSendError::Api(err)`, with `err.status` and `err.message`.

- Changed `GmailSendError::is_retryable` to also hold for a 403 rate limit, beside 429 and 5xx. **Behaviour change.**

## [0.4.0] - 2026-09-29

### Added

- Added `GmailClientStdConnectOptions::proxy`, tunnelling the connection through a SOCKS5 or HTTP proxy.

## [0.3.1] - 2026-09-28

### Fixed

- Fixed `no_std` builds pulling in `std` ([#2]).

  The `serde_variant` dependency was dropped, enum query parameters now go through the in-crate query serializer.

## [0.3.0] - 2026-08-15

### Changed

- Bumped pimalaya-stream to 0.3. **Behaviour change.**

  Consumers must move with it, since the `Tls` type comes from that version. The transport now retries a spurious `EAGAIN` for a minute before failing with `TimedOut`, and arms a read deadline at connect time.

- Bumped io-http to 0.5.
- Raised the minimum supported Rust version from 1.87 to 1.88.

## [0.2.2] - 2026-07-25

### Added

- Added an optional `schemars` feature deriving `JsonSchema` on the REST output types.

  Off by default and still `no_std`. It covers the profile, label, message, draft, thread, history and settings types, with their list responses.

## [0.2.1] - 2026-07-25

### Fixed

- Fixed struct responses failing to parse on an empty 2xx body.

  An empty body is now read as `{}` instead of `null`, so `GmailNoResponse` and empty list responses parse.

## [0.2.0] - 2026-07-16

### Changed

- Moved each REST type into its resource module, dropping the internal `types` submodules.

  Entity types keep their path. Operation-specific types moved into their operation module, e.g. `rest::labels::list::GmailLabelsListResponse`, `rest::users::get_profile::GmailProfile` and `rest::users::watch::GmailWatchRequest`.

## [0.1.0] - 2026-07-15

### Added

- Added the I/O-free coroutine core for the Gmail REST API v1.
- Added the full `v1::rest` surface: users, labels, messages, drafts, threads, history and settings.
- Added `v1::history_poll::GmailHistoryPoll`, a poll-based mailbox watch.
- Added `GmailClientStd`, a std blocking client behind the `client` feature.

[unreleased]: https://github.com/pimalaya/io-gmail/compare/v0.10.0..HEAD
[0.10.0]: https://github.com/pimalaya/io-gmail/compare/v0.9.0..v0.10.0
[0.9.0]: https://github.com/pimalaya/io-gmail/compare/v0.8.0..v0.9.0
[0.8.0]: https://github.com/pimalaya/io-gmail/compare/v0.7.0..v0.8.0
[0.7.0]: https://github.com/pimalaya/io-gmail/compare/v0.6.0..v0.7.0
[0.6.0]: https://github.com/pimalaya/io-gmail/compare/v0.5.0..v0.6.0
[0.5.0]: https://github.com/pimalaya/io-gmail/compare/v0.4.0..v0.5.0
[0.4.0]: https://github.com/pimalaya/io-gmail/compare/v0.3.1..v0.4.0
[0.3.1]: https://github.com/pimalaya/io-gmail/compare/v0.3.0..v0.3.1
[0.3.0]: https://github.com/pimalaya/io-gmail/compare/v0.2.2..v0.3.0
[0.2.2]: https://github.com/pimalaya/io-gmail/compare/v0.2.1..v0.2.2
[0.2.1]: https://github.com/pimalaya/io-gmail/compare/v0.2.0..v0.2.1
[0.2.0]: https://github.com/pimalaya/io-gmail/compare/v0.1.0..v0.2.0
[0.1.0]: https://github.com/pimalaya/io-gmail/compare/root..v0.1.0

[#2]: https://github.com/pimalaya/io-gmail/issues/2
