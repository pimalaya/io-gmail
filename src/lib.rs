#![no_std]
#![deny(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]

//! # io-gmail
//!
//! I/O-free coroutines for the [Gmail REST API] on [io-free](io_free):
//! every method is a plain `async fn` asking [io-http]'s `HttpSend` of
//! its host instead of performing I/O itself (the request and the network
//! profile it connects with go up, an owned response comes back). Who
//! answers it is the application's choice: io-http's layer over io-free's
//! network requests, one connection per origin, or an HTTP stack of its
//! own. The `std` feature ships a ready-made blocking client for callers
//! who just want a working one.
//!
//! [Gmail REST API]: https://developers.google.com/gmail/api/reference/rest
//! [io-http]: https://docs.rs/io-http
//!
//! io-gmail is the Gmail sibling of [io-imap] and [io-jmap]: same shape,
//! different wire protocol (JSON over HTTP rather than IMAP or JMAP). It
//! is consumed directly by himalaya (the protocol-specific gmail
//! commands).
//!
//! [io-imap]: https://docs.rs/io-imap
//! [io-jmap]: https://docs.rs/io-jmap
//!
//! ## Layers and features
//!
//! 1. **I/O-free coroutines** (`client` feature, on by default, `no_std`):
//!    the whole Gmail REST logic, bound by `Yields<HttpSend>` only.
//!    Without it the crate keeps the `no_std` resource types alone.
//! 2. **Client surfaces** ([`v1::client`], `client` feature): the
//!    [`GmailClient`](v1::client::GmailClient) and
//!    [`GmailClientAsync`](v1::client::GmailClientAsync) trait pair,
//!    every method a default over `run`, with no std; and, under the
//!    `std` feature (implying `client`),
//!    [`GmailClientStd`](v1::client::std::GmailClientStd), io-http's
//!    blocking client over pimalaya-stream's `NetHost`, built with
//!    [`GmailClientOptions`](v1::client::connect::GmailClientOptions).
//!    The crate picks no TLS provider: the application enables one on
//!    pimalaya-stream.
//!
//! ## Everything lives under v1
//!
//! The Gmail REST API is versioned (`/gmail/v1/`), so the crate is too:
//! everything lives under [`v1`]. The day Gmail ships a v2, a sibling
//! module slots in without breaking `v1` consumers.
//!
//! ## The exchange
//!
//! A Gmail call is a single HTTP request/response, so every REST
//! coroutine is a thin wrapper around one shared exchange,
//! [`v1::send::gmail_send`]: it sends the authorized request built by
//! [`v1::send::gmail_request`] or [`v1::send::gmail_request_json`]
//! (the `Authorization` header value, JSON in and out) and parses either
//! the 2xx body or Gmail's error envelope into
//! [`v1::send::GmailSendError`]. The envelope is kept whole in
//! [`v1::send::GmailApiError`] (status,
//! `errors[].reason`, `status` and `details[].reason`), so callers match
//! rate limits, quota answers and gone resources on Google's codes rather
//! than on the message text. Redirects are never followed: a 3xx fails
//! with [`v1::send::GmailSendError::UnexpectedRedirect`]. Connections are
//! the host's: no output carries a keep-alive flag.
//!
//! Every request carries the default `NetProfile` and body bound: a host
//! serving several backends sets the profile of the backend whose
//! coroutine it runs.
//!
//! ## Naming
//!
//! Public items follow `<Domain><Target><Verb><Ext>`: the domain is
//! `Gmail`, the target-verb pair mirrors the REST method
//! (`gmail_label_get` for `users.labels.get`,
//! `gmail_message_batch_delete` for `users.messages.batchDelete`) and the
//! extension distinguishes companions (`Params`, `Response`, `Error`).
//! Pure data resources omit the verb (`GmailLabel`, `GmailMessage`); the
//! target is omitted when the verb applies to the whole exchange
//! ([`v1::send::gmail_send`], `gmail_watch`, `gmail_stop`).
//!
//! ## Module layout
//!
//! [`v1::rest`] mirrors the Gmail REST reference one-to-one. The whole
//! API hangs off the `users` resource, so that level is flattened away:
//! each sub-resource is a directory and each method a file named after
//! the API method in snake_case (`getProfile` becomes get_profile.rs).
//! A reader who knows the reference knows where to look.
//!
//! Request bodies take the whole resource by reference (`&GmailLabel`,
//! `&GmailMessage`), so a `Default` resource with a few fields set
//! serializes cleanly. Enum-valued wire strings are typed enums. List
//! methods take borrowed `*Params` structs flattened into query pairs
//! by io-http's `http_query_serialize`, a `no_std` serde serializer
//! that emits the repeated-key sequences Gmail expects.
//!
//! ## Batching
//!
//! [`v1::batch::gmail_batch`] sends up to 100 calls in one
//! `multipart/mixed` request to Google's batch endpoint, one `HttpSend`,
//! and matches each inner answer back to its call by `Content-ID`. Each
//! call keeps its own result: a parsed body, or its own error, so a
//! caller retries the throttled calls alone and drops the gone ones. A
//! batch saves round trips, not quota: Google bills each inner call.
//!
//! ## Watching a mailbox
//!
//! [`v1::history_poll::gmail_history_poll`] runs one round of a polling
//! watch: it takes the history cursor of `users.getProfile`, or lists
//! `users.history.list` from a stored one and gives one Gmail-native
//! diff. On an expired cursor it gives the current one and says so, for
//! the caller to resync in full; on an error it fails, the cursor given
//! still covering what was not reported. The coroutine never waits: the
//! caller runs the next round from the cursor it gave,
//! [`v1::history_poll::GMAIL_HISTORY_POLL_INTERVAL`] later. It is the
//! polling alternative to `users.watch` and `users.stop` (Pub/Sub push),
//! which exist as plain coroutines for API completeness but are not
//! wired into a watcher.
//!
//! ## Authentication
//!
//! io-gmail does no OAuth itself: the API only accepts OAuth 2.0 bearer
//! tokens, so the credential is the `Authorization` header value
//! `Bearer <token>`, held as a `SecretString`, and minting or refreshing
//! the token is the caller's responsibility.
//!
//! ## Logging
//!
//! Coroutines pair a `debug!` lifecycle line with one `trace!` per input
//! variable when they start, and a `debug!` plus `trace!("out: ...")`
//! when they complete; the crate never logs above `debug!`. A request
//! body is never logged, a message, a draft and a batch call included: a
//! coroutine traces what identifies the request (an id, an address), and
//! the request builder the body's length. A URL is
//! logged through io-http's `HttpUrlLog`: its userinfo marked
//! `[REDACTED]@`, its query values redacted behind their keys.
//!
//! ## Example
//!
//! A host answering `HttpSend` itself, with an HTTP stack of its own,
//! matches it in its own loop:
//!
//! ```rust
//! use std::pin::pin;
//!
//! use io_free::{
//!     buffer::ReadBufferNone,
//!     io::Io,
//!     pump::{Pump, PumpState},
//! };
//! use io_gmail::v1::rest::users::get_profile::gmail_profile_get;
//! use io_http::{
//!     coroutine::{Http, HttpOutput, HttpSendError, HttpSendParams, HttpYield},
//!     rfc9110::{response::HttpResponse, status::HttpStatusCode},
//! };
//! use secrecy::SecretString;
//!
//! /// The platform's own HTTP stack.
//! fn platform_send(
//!     params: HttpSendParams,
//! ) -> Result<HttpResponse, HttpSendError> {
//!     assert_eq!(params.request.url.path(), "/gmail/v1/users/me/profile");
//!
//!     Ok(HttpResponse {
//!         status: HttpStatusCode(200),
//!         version: "HTTP/1.1".into(),
//!         headers: Vec::new(),
//!         body: br#"{"emailAddress":"me@example.com"}"#.to_vec(),
//!     })
//! }
//!
//! let auth = SecretString::from("Bearer token");
//! let coroutine = pin!(gmail_profile_get(Io::<Http>::new(), &auth, "me"));
//! let mut pump = Pump::<Http, _, _>::new(coroutine, ReadBufferNone::default());
//!
//! let profile = loop {
//!     match pump.resume() {
//!         PumpState::Yielded {
//!             request: HttpYield::Send(params),
//!             answer,
//!         } => answer.reply(HttpOutput::Send(platform_send(params))),
//!         PumpState::Yielded { .. } => unreachable!("no stream asked"),
//!         PumpState::Complete(profile) => break profile.unwrap(),
//!     }
//! };
//!
//! assert_eq!(profile.email_address, "me@example.com");
//! ```

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod v1;
