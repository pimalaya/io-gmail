//! # Gmail client surfaces
//!
//! Two traits and one implementation of them. [`GmailClient`] and
//! [`GmailClientAsync`] carry the method surface (`client` feature, no
//! std): implement `run`, which pumps a coroutine over io-http's [`Http`]
//! vocabulary against a transport, and the accessors to the credential
//! and the mailbox owner, and inherit every method. [`GmailClientStd`]
//! (`std` feature) is the opinionated blocking implementation: io-http's
//! [`HttpClientStd`], an [`HttpLayer`] keeping one connection per origin
//! over pimalaya-stream's [`NetHost`], so that the API
//! (`gmail.googleapis.com`) and the batch endpoint (`www.googleapis.com`)
//! each keep their own.
//!
//! The crate picks no TLS provider: the application enables one on
//! pimalaya-stream (`rustls-ring`, `rustls-aws` or `native-tls`), and
//! feature unification hands it to the host. Without one, an `https`
//! request fails at its connection.
//!
//! # Example
//!
//! ```rust,no_run
//! use io_gmail::v1::client::{GmailClient, GmailClientStd};
//! use secrecy::SecretString;
//!
//! let http_auth = SecretString::from("Bearer token");
//! let mut client = GmailClientStd::new(http_auth, Default::default());
//! let profile = client.profile_get().unwrap();
//!
//! println!("email address: {}", profile.email_address);
//! ```
//!
//! [`NetHost`]: pimalaya_stream::net::NetHost
//! [`HttpLayer`]: io_http::layer::HttpLayer
//! [`HttpClientStd`]: io_http::client::HttpClientStd

#[cfg(feature = "std")]
use core::time::Duration;
use core::{fmt, future::Future};

use alloc::{borrow::ToOwned, boxed::Box, string::String, vec::Vec};

use io_free::io::Io;
#[cfg(feature = "std")]
use io_http::client::{HTTP_READ_TIMEOUT, HttpClient, HttpClientError, HttpClientStd};
use io_http::{
    coroutine::{Http, HttpSendError, http_send_error},
    rfc9110::request::HttpRequest,
};
#[cfg(feature = "std")]
use pimalaya_stream::{net::NetHost, proxy::Proxy, tls::Tls};
use secrecy::SecretString;
use serde::de::DeserializeOwned;

use crate::v1::{
    batch::{GmailBatchRequest, GmailBatchResponse, gmail_batch},
    history_poll::{GmailHistoryPollError, GmailHistoryPollEvent, gmail_history_poll},
    rest::{
        drafts::{
            GmailDraft, create::*, delete::*, get::*, list::*, send::gmail_draft_send, update::*,
        },
        history::list::*,
        labels::{GmailLabel, create::*, delete::*, get::*, list::*, patch::*, update::*},
        messages::{
            GmailInternalDateSource, GmailMessage, GmailMessageFormat, GmailMessageId,
            GmailMessagePartBody, attachments::get::*, batch_delete::*, batch_modify::*, delete::*,
            get::*, import::*, insert::*, list::*, modify::*, send::gmail_message_send, trash::*,
            untrash::*,
        },
        settings::{
            GmailAutoForwarding, GmailImapSettings, GmailLanguageSettings, GmailPopSettings,
            GmailVacationSettings,
            delegates::{GmailDelegate, create::*, delete::gmail_delegate_delete, get::*, list::*},
            filters::{GmailFilter, create::*, delete::gmail_filter_delete, get::*, list::*},
            forwarding_addresses::{
                GmailForwardingAddress, create::*, delete::gmail_forwarding_address_delete, get::*,
                list::*,
            },
            get_auto_forwarding::*,
            get_imap::*,
            get_language::*,
            get_pop::*,
            get_vacation::*,
            send_as::{
                GmailSendAs, create::*, delete::gmail_send_as_delete, get::*, list::*, patch::*,
                update::*, verify::*,
            },
            update_auto_forwarding::*,
            update_imap::*,
            update_language::*,
            update_pop::*,
            update_vacation::*,
        },
        threads::{
            GmailThread, delete::gmail_thread_delete, get::*, list::*, modify::*, trash::*,
            untrash::*,
        },
        users::{get_profile::*, stop::*, watch::*},
    },
    send::{GmailNoResponse, GmailSendError, gmail_send},
};

/// The vocabulary token every client method runs with.
pub const IO: Io<Http> = Io::new();

/// Errors returned by the client surfaces.
#[derive(Debug)]
pub enum GmailClientError {
    /// A Gmail exchange failed.
    Send(GmailSendError),
    /// A history poll round failed.
    HistoryPoll(GmailHistoryPollError),
    /// The implementor's own transport failed.
    ///
    /// [`GmailClientStd`] answers its network failures to the coroutine,
    /// so they come back in its error; this variant is for failures
    /// outside any coroutine, such as a JNI upcall or a runtime-specific
    /// socket error.
    Transport(Box<dyn core::error::Error + Send + Sync>),
}

impl fmt::Display for GmailClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send(err) => fmt::Display::fmt(err, f),
            Self::HistoryPoll(err) => fmt::Display::fmt(err, f),
            Self::Transport(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl core::error::Error for GmailClientError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Send(err) => err.source(),
            Self::HistoryPoll(err) => err.source(),
            Self::Transport(err) => err.source(),
        }
    }
}

impl From<GmailSendError> for GmailClientError {
    fn from(err: GmailSendError) -> Self {
        Self::Send(err)
    }
}

impl From<GmailHistoryPollError> for GmailClientError {
    fn from(err: GmailHistoryPollError) -> Self {
        Self::HistoryPoll(err)
    }
}

impl GmailClientError {
    /// The HTTP exchange failure this error comes from, if any, whatever
    /// the method: the connection could not be opened
    /// ([`HttpSendError::Connect`], no byte of the request written), was
    /// lost or interrupted once the exchange started
    /// ([`HttpSendError::Net`]), or the response could not be read
    /// ([`HttpSendError::Send`]).
    ///
    /// `None` for a failure of Gmail's own: a status, a redirect, a
    /// response that does not parse, an argument refused; and `None` for a
    /// request refused before any byte of it was sent
    /// ([`HttpSendError::is_refused`]: a URL scheme other than `http` and
    /// `https`, a URL with no host, a head that cannot be serialised),
    /// which fails the same way when sent again.
    ///
    /// It walks the source chain with io-http's [`http_send_error`], so
    /// that a caller tells a network failure from a refusal without
    /// matching every method's error.
    pub fn http_send_error(&self) -> Option<&HttpSendError> {
        match self {
            Self::Transport(err) => http_send_error(err.as_ref()),
            err => http_send_error(err),
        }
    }
}

/// Emits the [`GmailClient`] and [`GmailClientAsync`] method surfaces
/// from a single list of delegations.
///
/// Both traits carry the same one-line bodies, differing only in whether
/// they hand back a value or a future. Writing them twice is how two
/// implementations of one thing drift apart, so the list is written once
/// and expanded twice.
///
/// The invocation opens with `|auth, user_id|`, the names its coroutine
/// expressions give the credential and the mailbox owner: each generated
/// body clones them out of the client first (see
/// [`GmailClient::context`]), so that the coroutine borrows nothing of
/// the client `run` takes mutably.
macro_rules! gmail_client_methods {
    (
        |$a:ident, $u:ident|
        $(
            $(#[$meta:meta])*
            fn $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $out:ty {
                $coroutine:expr
            }
        )*
    ) => {
        /// Blocking Gmail method surface: implement [`run`], the
        /// credential and mailbox owner accessors, and inherit every
        /// method.
        ///
        /// [`GmailClientStd`] (`std` feature) implements it over io-http's
        /// `HttpClientStd`; a caller whose transport is its own (an
        /// application host, a platform HTTP stack, a JNI upcall bridge, an
        /// in-memory test double) implements the same few methods,
        /// answering [`HttpSend`], and gets the rest.
        ///
        /// [`run`] takes any future, as io-free pumps them: a coroutine of
        /// another vocabulary, or a future that is no coroutine at all,
        /// compiles and panics at its first resume. The methods below run
        /// over [`Http`].
        ///
        /// The host stamps the network profile: a method asks with the
        /// default [`NetProfile`], and a host serving several backends sets
        /// the profile of the one whose coroutine it runs on each request
        /// before answering it ([`HttpYield::set_profile`]).
        ///
        /// The coroutines read with no deadline of their own: [`run`]
        /// bounds each read, as [`GmailClientStd`] does with the
        /// `read_timeout` of its `HttpClientStd`, or a server gone silent
        /// blocks the run for ever.
        ///
        /// A host hands a 3xx response back unchanged and never follows it
        /// itself: every request carries the `Authorization` of
        /// [`Self::http_auth`], which following would send to an origin
        /// the coroutine never chose. A platform stack following redirects
        /// by default must have that turned off. No Gmail method follows a
        /// redirect: a 3xx fails it with
        /// [`GmailSendError::UnexpectedRedirect`]. A coroutine for which a
        /// redirect belongs to the protocol would ask io-http's
        /// [`HttpRedirectDecide`] first, which the host answers to decide;
        /// none here does.
        ///
        /// A host may resend a safe request: io-http's layer, which
        /// [`GmailClientStd`] runs, sends a GET once more on a new
        /// connection when a reused one fails before any byte of the
        /// response. It never sends a write again: a POST, a PUT, a PATCH
        /// or a DELETE lost that way, a [`batch`] included (a POST whatever
        /// its calls), is written once and fails with the network error
        /// that lost it, which [`GmailClientError::http_send_error`] finds.
        /// Its first attempt may have landed, so read the resource again
        /// before sending it again: sent again, a landed [`message_send`]
        /// sends the mail twice, a landed [`message_delete`] reads as a
        /// 404.
        ///
        /// The trait is not dyn-compatible, because [`run`] is generic.
        ///
        /// [`run`]: Self::run
        /// [`batch`]: Self::batch
        /// [`message_send`]: Self::message_send
        /// [`message_delete`]: Self::message_delete
        /// [`HttpSend`]: io_http::coroutine::HttpSend
        /// [`HttpRedirectDecide`]: io_http::coroutine::HttpRedirectDecide
        /// [`HttpYield::set_profile`]: io_http::coroutine::HttpYield::set_profile
        /// [`NetProfile`]: io_free::net::NetProfile
        pub trait GmailClient {
            /// Runs a coroutine over [`Http`] to completion, answering its
            /// requests against the transport.
            fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, GmailClientError>
            where
                F: Future<Output = Result<T, E>>,
                GmailClientError: From<E>;

            /// The `Authorization` header value every request carries
            /// (`Bearer <token>`).
            fn http_auth(&self) -> &SecretString;

            /// The owner of the mailbox the requests target (usually
            /// `me`).
            fn user_id(&self) -> &str;

            /// A copy of the credential and of the mailbox owner, for a
            /// coroutine to borrow while [`Self::run`] borrows the client.
            fn context(&self) -> (SecretString, String) {
                (self.http_auth().clone(), self.user_id().to_owned())
            }

            /// Sends `requests` in one batch ([`gmail_batch`]), each answer
            /// parsed into `T`.
            fn batch<T: DeserializeOwned>(
                &mut self,
                requests: &[GmailBatchRequest],
            ) -> Result<Vec<GmailBatchResponse<T>>, GmailClientError> {
                let auth = self.http_auth().clone();
                self.run(gmail_batch(IO, &auth, requests))
            }

            /// Sends `request` as it is ([`gmail_send`]) and parses the 2xx
            /// body into `T`: the passthrough, for a request the methods
            /// below do not cover. Build it with
            /// [`gmail_request`](crate::v1::send::gmail_request) and
            /// [`Self::http_auth`].
            fn raw<T: DeserializeOwned>(
                &mut self,
                request: HttpRequest,
            ) -> Result<T, GmailClientError> {
                self.run(gmail_send(IO, request))
            }

            /// Runs one history poll round over `mailbox`
            /// ([`gmail_history_poll`]): the current cursor without
            /// `history_id`, else the changes since it. The caller runs the
            /// next round from the cursor it gives,
            /// `GMAIL_HISTORY_POLL_INTERVAL` of [`history_poll`] later.
            ///
            /// [`history_poll`]: crate::v1::history_poll
            fn history_poll(
                &mut self,
                mailbox: &str,
                history_id: Option<&str>,
            ) -> Result<GmailHistoryPollEvent, GmailClientError> {
                let (auth, user_id) = self.context();
                self.run(gmail_history_poll(IO, &auth, &user_id, mailbox, history_id))
            }

            $(
                $(#[$meta])*
                fn $name(&mut self, $($arg: $ty),*) -> Result<$out, GmailClientError> {
                    let (auth, user_id) = self.context();
                    self.run(async move {
                        let $a = &auth;
                        let $u = user_id.as_str();
                        $coroutine.await
                    })
                }
            )*
        }

        /// Async Gmail method surface, the [`GmailClient`] twin for callers
        /// whose transport is a future.
        ///
        /// The coroutines know nothing of the runtime: [`run`] answers their
        /// requests with the transport's own futures between two resumes.
        /// The `Send` bounds keep every method spawnable: a plain `async fn`
        /// in a trait cannot promise that the future it returns is `Send`,
        /// so the return types are spelled out as `impl Future<..> + Send`,
        /// with `Send` as a supertrait so `&mut Self` carries through, as
        /// io-http's `HttpClientAsync`. [`GmailClient`] carries no such
        /// bound: a blocking call returns a value, and requiring `Send`
        /// there would exclude a client built on a thread-affine handle.
        ///
        /// What [`GmailClient`] says of the profile, of the read deadline,
        /// of redirects and of resends holds here: a host stamps the profile
        /// ([`HttpYield::set_profile`]), bounds each read, hands a 3xx
        /// response back unchanged, never following it, and may resend a
        /// GET once on a new connection, never a write, which fails with
        /// its network error, written once.
        ///
        /// [`run`]: Self::run
        /// [`HttpYield::set_profile`]: io_http::coroutine::HttpYield::set_profile
        pub trait GmailClientAsync: Send {
            /// Runs a coroutine over [`Http`] to completion, answering its
            /// requests against the transport.
            fn run<F, T, E>(
                &mut self,
                coroutine: F,
            ) -> impl Future<Output = Result<T, GmailClientError>> + Send
            where
                F: Future<Output = Result<T, E>> + Send,
                T: Send,
                E: Send,
                GmailClientError: From<E>;

            /// The `Authorization` header value every request carries
            /// (`Bearer <token>`).
            fn http_auth(&self) -> &SecretString;

            /// The owner of the mailbox the requests target (usually
            /// `me`).
            fn user_id(&self) -> &str;

            /// A copy of the credential and of the mailbox owner, for a
            /// coroutine to borrow while [`Self::run`] borrows the client.
            fn context(&self) -> (SecretString, String) {
                (self.http_auth().clone(), self.user_id().to_owned())
            }

            /// Sends `requests` in one batch ([`gmail_batch`]), each answer
            /// parsed into `T`.
            fn batch<T: DeserializeOwned + Send>(
                &mut self,
                requests: &[GmailBatchRequest],
            ) -> impl Future<Output = Result<Vec<GmailBatchResponse<T>>, GmailClientError>> + Send
            {
                let auth = self.http_auth().clone();

                async move {
                    let coroutine = async move { gmail_batch(IO, &auth, requests).await };
                    self.run(coroutine).await
                }
            }

            /// Sends `request` as it is ([`gmail_send`]) and parses the 2xx
            /// body into `T`: the passthrough.
            fn raw<T: DeserializeOwned + Send>(
                &mut self,
                request: HttpRequest,
            ) -> impl Future<Output = Result<T, GmailClientError>> + Send {
                async move { self.run(gmail_send(IO, request)).await }
            }

            /// Runs one history poll round over `mailbox`
            /// ([`gmail_history_poll`]).
            fn history_poll(
                &mut self,
                mailbox: &str,
                history_id: Option<&str>,
            ) -> impl Future<Output = Result<GmailHistoryPollEvent, GmailClientError>> + Send {
                let (auth, user_id) = self.context();

                async move {
                    let coroutine = async move {
                        gmail_history_poll(IO, &auth, &user_id, mailbox, history_id).await
                    };
                    self.run(coroutine).await
                }
            }

            $(
                $(#[$meta])*
                fn $name(
                    &mut self,
                    $($arg: $ty),*
                ) -> impl Future<Output = Result<$out, GmailClientError>> + Send {
                    let (auth, user_id) = self.context();

                    async move {
                        let coroutine = async move {
                            let $a = &auth;
                            let $u = user_id.as_str();
                            $coroutine.await
                        };

                        self.run(coroutine).await
                    }
                }
            )*
        }
    };
}

gmail_client_methods! {
    |auth, user_id|

    /// Gets the profile of the mailbox (`users.getProfile`,
    /// [`gmail_profile_get`]).
    fn profile_get() -> GmailProfile {
        gmail_profile_get(IO, auth, user_id)
    }

    /// Sets up Pub/Sub push notifications (`users.watch`,
    /// [`gmail_watch`]).
    fn watch(request: &GmailWatchRequest) -> GmailWatchResponse {
        gmail_watch(IO, auth, user_id, request)
    }

    /// Stops Pub/Sub push notifications (`users.stop`, [`gmail_stop`]).
    fn stop() -> GmailNoResponse {
        gmail_stop(IO, auth, user_id)
    }

    /// Lists the history records (`users.history.list`,
    /// [`gmail_history_list`]).
    fn history_list(params: &GmailHistoryListParams<'_>) -> GmailHistoryListResponse {
        gmail_history_list(IO, auth, user_id, params)
    }

    /// Lists the labels (`users.labels.list`, [`gmail_label_list`]).
    fn label_list() -> GmailLabelListResponse {
        gmail_label_list(IO, auth, user_id)
    }

    /// Gets a label (`users.labels.get`, [`gmail_label_get`]).
    fn label_get(id: &str) -> GmailLabel {
        gmail_label_get(IO, auth, user_id, id)
    }

    /// Creates a label (`users.labels.create`, [`gmail_label_create`]).
    fn label_create(label: &GmailLabel) -> GmailLabel {
        gmail_label_create(IO, auth, user_id, label)
    }

    /// Updates a label (`users.labels.update`, [`gmail_label_update`]).
    fn label_update(label: &GmailLabel) -> GmailLabel {
        gmail_label_update(IO, auth, user_id, label)
    }

    /// Patches a label (`users.labels.patch`, [`gmail_label_patch`]).
    fn label_patch(label: &GmailLabel) -> GmailLabel {
        gmail_label_patch(IO, auth, user_id, label)
    }

    /// Deletes a label (`users.labels.delete`, [`gmail_label_delete`]).
    fn label_delete(id: &str) -> GmailNoResponse {
        gmail_label_delete(IO, auth, user_id, id)
    }

    /// Lists message ids (`users.messages.list`,
    /// [`gmail_message_list`]).
    fn message_list(params: &GmailMessageListParams<'_>) -> GmailMessageListResponse {
        gmail_message_list(IO, auth, user_id, params)
    }

    /// Gets a message (`users.messages.get`, [`gmail_message_get`]).
    fn message_get(
        id: &str,
        format: GmailMessageFormat,
        metadata_headers: &[&str],
    ) -> GmailMessage {
        gmail_message_get(IO, auth, user_id, id, format, metadata_headers)
    }

    /// Sends a message (`users.messages.send`, [`gmail_message_send`]).
    fn message_send(message: &GmailMessage) -> GmailMessageId {
        gmail_message_send(IO, auth, user_id, message)
    }

    /// Inserts a message (`users.messages.insert`,
    /// [`gmail_message_insert`]).
    fn message_insert(
        message: &GmailMessage,
        internal_date_source: Option<GmailInternalDateSource>,
        deleted: bool,
    ) -> GmailMessage {
        gmail_message_insert(IO, auth, user_id, message, internal_date_source, deleted)
    }

    /// Imports a message (`users.messages.import`,
    /// [`gmail_message_import`]).
    fn message_import(message: &GmailMessage, params: GmailMessageImportParams) -> GmailMessage {
        gmail_message_import(IO, auth, user_id, message, params)
    }

    /// Adds and removes labels on a message (`users.messages.modify`,
    /// [`gmail_message_modify`]).
    fn message_modify(
        id: &str,
        add_label_ids: &[String],
        remove_label_ids: &[String],
    ) -> GmailMessage {
        gmail_message_modify(IO, auth, user_id, id, add_label_ids, remove_label_ids)
    }

    /// Moves a message to the trash (`users.messages.trash`,
    /// [`gmail_message_trash`]).
    fn message_trash(id: &str) -> GmailMessage {
        gmail_message_trash(IO, auth, user_id, id)
    }

    /// Restores a message from the trash (`users.messages.untrash`,
    /// [`gmail_message_untrash`]).
    fn message_untrash(id: &str) -> GmailMessage {
        gmail_message_untrash(IO, auth, user_id, id)
    }

    /// Permanently deletes a message (`users.messages.delete`,
    /// [`gmail_message_delete`]).
    fn message_delete(id: &str) -> GmailNoResponse {
        gmail_message_delete(IO, auth, user_id, id)
    }

    /// Permanently deletes messages (`users.messages.batchDelete`,
    /// [`gmail_message_batch_delete`]).
    fn message_batch_delete(ids: &[String]) -> GmailNoResponse {
        gmail_message_batch_delete(IO, auth, user_id, ids)
    }

    /// Adds and removes labels on messages (`users.messages.batchModify`,
    /// [`gmail_message_batch_modify`]).
    fn message_batch_modify(
        ids: &[String],
        add_label_ids: &[String],
        remove_label_ids: &[String],
    ) -> GmailNoResponse {
        gmail_message_batch_modify(IO, auth, user_id, ids, add_label_ids, remove_label_ids)
    }

    /// Gets an attachment (`users.messages.attachments.get`,
    /// [`gmail_attachment_get`]).
    fn attachment_get(message_id: &str, id: &str) -> GmailMessagePartBody {
        gmail_attachment_get(IO, auth, user_id, message_id, id)
    }

    /// Lists the threads (`users.threads.list`, [`gmail_thread_list`]).
    fn thread_list(params: &GmailThreadListParams<'_>) -> GmailThreadListResponse {
        gmail_thread_list(IO, auth, user_id, params)
    }

    /// Gets a thread (`users.threads.get`, [`gmail_thread_get`]).
    fn thread_get(
        id: &str,
        format: GmailMessageFormat,
        metadata_headers: &[&str],
    ) -> GmailThread {
        gmail_thread_get(IO, auth, user_id, id, format, metadata_headers)
    }

    /// Adds and removes labels on a thread (`users.threads.modify`,
    /// [`gmail_thread_modify`]).
    fn thread_modify(
        id: &str,
        add_label_ids: &[String],
        remove_label_ids: &[String],
    ) -> GmailThread {
        gmail_thread_modify(IO, auth, user_id, id, add_label_ids, remove_label_ids)
    }

    /// Moves a thread to the trash (`users.threads.trash`,
    /// [`gmail_thread_trash`]).
    fn thread_trash(id: &str) -> GmailThread {
        gmail_thread_trash(IO, auth, user_id, id)
    }

    /// Restores a thread from the trash (`users.threads.untrash`,
    /// [`gmail_thread_untrash`]).
    fn thread_untrash(id: &str) -> GmailThread {
        gmail_thread_untrash(IO, auth, user_id, id)
    }

    /// Permanently deletes a thread (`users.threads.delete`,
    /// [`gmail_thread_delete`]).
    fn thread_delete(id: &str) -> GmailNoResponse {
        gmail_thread_delete(IO, auth, user_id, id)
    }

    /// Lists the drafts (`users.drafts.list`, [`gmail_draft_list`]).
    fn draft_list(params: &GmailDraftListParams<'_>) -> GmailDraftListResponse {
        gmail_draft_list(IO, auth, user_id, params)
    }

    /// Gets a draft (`users.drafts.get`, [`gmail_draft_get`]).
    fn draft_get(id: &str, format: GmailMessageFormat) -> GmailDraft {
        gmail_draft_get(IO, auth, user_id, id, format)
    }

    /// Creates a draft (`users.drafts.create`, [`gmail_draft_create`]).
    fn draft_create(draft: &GmailDraft) -> GmailDraft {
        gmail_draft_create(IO, auth, user_id, draft)
    }

    /// Replaces a draft (`users.drafts.update`, [`gmail_draft_update`]).
    fn draft_update(draft: &GmailDraft) -> GmailDraft {
        gmail_draft_update(IO, auth, user_id, draft)
    }

    /// Sends a draft (`users.drafts.send`, [`gmail_draft_send`]).
    fn draft_send(draft: &GmailDraft) -> GmailMessageId {
        gmail_draft_send(IO, auth, user_id, draft)
    }

    /// Deletes a draft (`users.drafts.delete`, [`gmail_draft_delete`]).
    fn draft_delete(id: &str) -> GmailNoResponse {
        gmail_draft_delete(IO, auth, user_id, id)
    }

    /// Gets the IMAP settings (`users.settings.getImap`,
    /// [`gmail_imap_get`]).
    fn imap_get() -> GmailImapSettings {
        gmail_imap_get(IO, auth, user_id)
    }

    /// Updates the IMAP settings (`users.settings.updateImap`,
    /// [`gmail_imap_update`]).
    fn imap_update(settings: GmailImapSettings) -> GmailImapSettings {
        gmail_imap_update(IO, auth, user_id, settings)
    }

    /// Gets the POP settings (`users.settings.getPop`,
    /// [`gmail_pop_get`]).
    fn pop_get() -> GmailPopSettings {
        gmail_pop_get(IO, auth, user_id)
    }

    /// Updates the POP settings (`users.settings.updatePop`,
    /// [`gmail_pop_update`]).
    fn pop_update(settings: GmailPopSettings) -> GmailPopSettings {
        gmail_pop_update(IO, auth, user_id, settings)
    }

    /// Gets the language settings (`users.settings.getLanguage`,
    /// [`gmail_language_get`]).
    fn language_get() -> GmailLanguageSettings {
        gmail_language_get(IO, auth, user_id)
    }

    /// Updates the language settings (`users.settings.updateLanguage`,
    /// [`gmail_language_update`]).
    fn language_update(settings: GmailLanguageSettings) -> GmailLanguageSettings {
        gmail_language_update(IO, auth, user_id, settings)
    }

    /// Gets the vacation responder settings
    /// (`users.settings.getVacation`, [`gmail_vacation_get`]).
    fn vacation_get() -> GmailVacationSettings {
        gmail_vacation_get(IO, auth, user_id)
    }

    /// Updates the vacation responder settings
    /// (`users.settings.updateVacation`, [`gmail_vacation_update`]).
    fn vacation_update(settings: GmailVacationSettings) -> GmailVacationSettings {
        gmail_vacation_update(IO, auth, user_id, settings)
    }

    /// Gets the auto-forwarding settings
    /// (`users.settings.getAutoForwarding`, [`gmail_auto_forwarding_get`]).
    fn auto_forwarding_get() -> GmailAutoForwarding {
        gmail_auto_forwarding_get(IO, auth, user_id)
    }

    /// Updates the auto-forwarding settings
    /// (`users.settings.updateAutoForwarding`,
    /// [`gmail_auto_forwarding_update`]).
    fn auto_forwarding_update(settings: GmailAutoForwarding) -> GmailAutoForwarding {
        gmail_auto_forwarding_update(IO, auth, user_id, settings)
    }

    /// Lists the filters (`users.settings.filters.list`,
    /// [`gmail_filter_list`]).
    fn filter_list() -> GmailFilterListResponse {
        gmail_filter_list(IO, auth, user_id)
    }

    /// Gets a filter (`users.settings.filters.get`, [`gmail_filter_get`]).
    fn filter_get(id: &str) -> GmailFilter {
        gmail_filter_get(IO, auth, user_id, id)
    }

    /// Creates a filter (`users.settings.filters.create`,
    /// [`gmail_filter_create`]).
    fn filter_create(filter: &GmailFilter) -> GmailFilter {
        gmail_filter_create(IO, auth, user_id, filter)
    }

    /// Deletes a filter (`users.settings.filters.delete`,
    /// [`gmail_filter_delete`]).
    fn filter_delete(id: &str) -> GmailNoResponse {
        gmail_filter_delete(IO, auth, user_id, id)
    }

    /// Lists the delegates (`users.settings.delegates.list`,
    /// [`gmail_delegate_list`]).
    fn delegate_list() -> GmailDelegateListResponse {
        gmail_delegate_list(IO, auth, user_id)
    }

    /// Gets a delegate (`users.settings.delegates.get`,
    /// [`gmail_delegate_get`]).
    fn delegate_get(delegate_email: &str) -> GmailDelegate {
        gmail_delegate_get(IO, auth, user_id, delegate_email)
    }

    /// Adds a delegate (`users.settings.delegates.create`,
    /// [`gmail_delegate_create`]).
    fn delegate_create(delegate: &GmailDelegate) -> GmailDelegate {
        gmail_delegate_create(IO, auth, user_id, delegate)
    }

    /// Removes a delegate (`users.settings.delegates.delete`,
    /// [`gmail_delegate_delete`]).
    fn delegate_delete(delegate_email: &str) -> GmailNoResponse {
        gmail_delegate_delete(IO, auth, user_id, delegate_email)
    }

    /// Lists the forwarding addresses
    /// (`users.settings.forwardingAddresses.list`,
    /// [`gmail_forwarding_address_list`]).
    fn forwarding_address_list() -> GmailForwardingAddressListResponse {
        gmail_forwarding_address_list(IO, auth, user_id)
    }

    /// Gets a forwarding address
    /// (`users.settings.forwardingAddresses.get`,
    /// [`gmail_forwarding_address_get`]).
    fn forwarding_address_get(forwarding_email: &str) -> GmailForwardingAddress {
        gmail_forwarding_address_get(IO, auth, user_id, forwarding_email)
    }

    /// Creates a forwarding address
    /// (`users.settings.forwardingAddresses.create`,
    /// [`gmail_forwarding_address_create`]).
    fn forwarding_address_create(address: &GmailForwardingAddress) -> GmailForwardingAddress {
        gmail_forwarding_address_create(IO, auth, user_id, address)
    }

    /// Deletes a forwarding address
    /// (`users.settings.forwardingAddresses.delete`,
    /// [`gmail_forwarding_address_delete`]).
    fn forwarding_address_delete(forwarding_email: &str) -> GmailNoResponse {
        gmail_forwarding_address_delete(IO, auth, user_id, forwarding_email)
    }

    /// Lists the send-as aliases (`users.settings.sendAs.list`,
    /// [`gmail_send_as_list`]).
    fn send_as_list() -> GmailSendAsListResponse {
        gmail_send_as_list(IO, auth, user_id)
    }

    /// Gets a send-as alias (`users.settings.sendAs.get`,
    /// [`gmail_send_as_get`]).
    fn send_as_get(send_as_email: &str) -> GmailSendAs {
        gmail_send_as_get(IO, auth, user_id, send_as_email)
    }

    /// Creates a send-as alias (`users.settings.sendAs.create`,
    /// [`gmail_send_as_create`]).
    fn send_as_create(send_as: &GmailSendAs) -> GmailSendAs {
        gmail_send_as_create(IO, auth, user_id, send_as)
    }

    /// Updates a send-as alias (`users.settings.sendAs.update`,
    /// [`gmail_send_as_update`]).
    fn send_as_update(send_as_email: &str, send_as: &GmailSendAs) -> GmailSendAs {
        gmail_send_as_update(IO, auth, user_id, send_as_email, send_as)
    }

    /// Patches a send-as alias (`users.settings.sendAs.patch`,
    /// [`gmail_send_as_patch`]).
    fn send_as_patch(send_as_email: &str, send_as: &GmailSendAs) -> GmailSendAs {
        gmail_send_as_patch(IO, auth, user_id, send_as_email, send_as)
    }

    /// Deletes a send-as alias (`users.settings.sendAs.delete`,
    /// [`gmail_send_as_delete`]).
    fn send_as_delete(send_as_email: &str) -> GmailNoResponse {
        gmail_send_as_delete(IO, auth, user_id, send_as_email)
    }

    /// Sends a verification email for a send-as alias
    /// (`users.settings.sendAs.verify`, [`gmail_send_as_verify`]).
    fn send_as_verify(send_as_email: &str) -> GmailNoResponse {
        gmail_send_as_verify(IO, auth, user_id, send_as_email)
    }
}

#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
/// Optional settings for [`GmailClientStd`].
///
/// The default uses the TLS backend default, resolves the proxy from the
/// environment, targets the mailbox `me` and waits io-http's
/// [`HTTP_READ_TIMEOUT`], 60 s, for a read.
#[derive(Clone, Debug)]
pub struct GmailClientStdOptions {
    /// How `https` connections are secured. A non-empty `tls.rustls.alpn`
    /// replaces the ALPN protocols offered; empty, the default, offers
    /// [`GmailClientStd::default_alpn`] (`http/1.1`).
    pub tls: Tls,
    /// How the connections reach the API: [`Proxy::System`] resolves it
    /// from the environment, [`Proxy::None`] connects directly.
    pub proxy: Proxy,
    /// Owner of the mailbox the requests target (`me` by default).
    pub user_id: String,
    /// How long a read waits for the server, `None` waiting for ever. It
    /// bounds the connect, the TLS handshake and each write too.
    pub read_timeout: Option<Duration>,
}

#[cfg(feature = "std")]
impl Default for GmailClientStdOptions {
    fn default() -> Self {
        Self {
            tls: Tls::default(),
            proxy: Proxy::default(),
            user_id: String::from("me"),
            read_timeout: Some(HTTP_READ_TIMEOUT),
        }
    }
}

#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
/// Std-blocking Gmail client: io-http's [`HttpClientStd`], keeping one
/// connection per origin, plus the credential and the mailbox owner.
///
/// Nothing is sent until the first method runs: the connections open as
/// the requests need them.
///
/// The layer resends a request of a safe method (GET) once on a new
/// connection when a reused one fails before any byte of the response. A
/// write lost that way is written once and fails with the network error
/// that lost it ([`GmailClientError::http_send_error`]): its first attempt
/// may have landed, so read the resource again before sending it again,
/// since a landed send would go out twice and a landed delete fail with a
/// 404.
pub struct GmailClientStd {
    http: HttpClientStd,
    /// The `Authorization` header value added to every request
    /// (`Bearer <token>`), to replace before the token expires.
    pub http_auth: SecretString,
    /// Owner of the mailbox the requests target (usually `me`).
    pub user_id: String,
}

#[cfg(feature = "std")]
impl GmailClient for GmailClientStd {
    fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, GmailClientError>
    where
        F: Future<Output = Result<T, E>>,
        GmailClientError: From<E>,
    {
        let coroutine = async { Ok::<_, HttpClientError>(coroutine.await) };

        match self.http.run(coroutine) {
            Ok(output) => Ok(output?),
            Err(err) => Err(GmailClientError::Transport(Box::new(err))),
        }
    }

    fn http_auth(&self) -> &SecretString {
        &self.http_auth
    }

    fn user_id(&self) -> &str {
        &self.user_id
    }
}

#[cfg(feature = "std")]
impl GmailClientStd {
    /// Builds a client sending `http_auth`, the whole `Authorization`
    /// header value (`Bearer <token>`), with every request, its
    /// connections opened with the TLS and the proxy of `opts` as the
    /// requests need them.
    pub fn new(http_auth: SecretString, opts: GmailClientStdOptions) -> Self {
        let GmailClientStdOptions {
            tls,
            proxy,
            user_id,
            read_timeout,
        } = opts;

        let alpn = tls.rustls.alpn.clone();
        let mut http = HttpClientStd::new(NetHost::new(tls, proxy));
        http.read_timeout = read_timeout;

        if !alpn.is_empty() {
            http.layer().alpn = alpn;
        }

        Self {
            http,
            http_auth,
            user_id,
        }
    }

    /// Default ALPN list for Gmail TLS handshakes: `["http/1.1"]`.
    pub fn default_alpn() -> Vec<String> {
        HttpClientStd::default_alpn()
    }

    /// The HTTP client answering the requests: its layer (ALPN, head
    /// limit, probe) and its read timeout are the Gmail client's.
    pub fn http(&mut self) -> &mut HttpClientStd {
        &mut self.http
    }
}

#[cfg(feature = "std")]
impl fmt::Debug for GmailClientStd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GmailClientStd")
            .field("http_auth", &self.http_auth)
            .field("user_id", &self.user_id)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use core::{future::Future, mem};

    use alloc::{borrow::ToOwned, boxed::Box, string::String, vec, vec::Vec};

    use io_free::net::NetError;
    use io_http::{
        client::HttpClientError,
        coroutine::{HttpOutput, HttpSendError},
        rfc9112::send::Http11SendError,
    };

    use secrecy::SecretString;

    use crate::{
        script::*,
        v1::{
            batch::GmailBatchRequest,
            client::{GmailClient, GmailClientAsync, GmailClientError},
            history_poll::GmailHistoryPollError,
            rest::messages::GmailMessageFormat,
            send::GmailSendError,
        },
    };

    /// A client answering each request with the next canned reply, and
    /// keeping the request lines it was asked.
    struct Scripted {
        replies: Vec<HttpOutput<'static>>,
        lines: Vec<String>,
        http_auth: SecretString,
    }

    impl Scripted {
        fn new(replies: Vec<HttpOutput<'static>>) -> Self {
            Self {
                replies,
                lines: Vec::new(),
                http_auth: SecretString::from("Bearer fake-token"),
            }
        }
    }

    impl GmailClient for Scripted {
        fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, GmailClientError>
        where
            F: Future<Output = Result<T, E>>,
            GmailClientError: From<E>,
        {
            let run = script(coroutine, mem::take(&mut self.replies));

            for request in run.requests() {
                let wire = request.to_http_11_vec().unwrap();
                let wire = String::from_utf8(wire).unwrap();
                self.lines.extend(wire.lines().next().map(str::to_owned));
            }

            Ok(run.output?)
        }

        fn http_auth(&self) -> &SecretString {
            &self.http_auth
        }

        fn user_id(&self) -> &str {
            "me"
        }
    }

    /// A method addresses the mailbox owner of the client.
    #[test]
    fn a_method_runs_over_the_implementor() {
        let mut client = Scripted::new(vec![ok(br#"{"id":"m1"}"#)]);
        let message = client.message_get("m1", GmailMessageFormat::Minimal, &[]);

        assert_eq!(message.unwrap().id, "m1");
        assert_eq!(
            client.lines,
            ["GET /gmail/v1/users/me/messages/m1?format=MINIMAL HTTP/1.1"]
        );
    }

    /// An async client whose transport is never reached.
    struct Detached {
        http_auth: SecretString,
    }

    impl GmailClientAsync for Detached {
        async fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, GmailClientError>
        where
            F: Future<Output = Result<T, E>> + Send,
            T: Send,
            E: Send,
            GmailClientError: From<E>,
        {
            drop(coroutine);
            let err = GmailSendError::InvalidRequest("detached".into());
            Err(GmailClientError::Send(err))
        }

        fn http_auth(&self) -> &SecretString {
            &self.http_auth
        }

        fn user_id(&self) -> &str {
            "me"
        }
    }

    fn assert_send<T: Send>(_: T) {}

    /// The futures of the async twin move onto a spawned task.
    #[test]
    fn async_methods_are_send() {
        let mut client = Detached {
            http_auth: SecretString::from("Bearer fake-token"),
        };
        let requests: [GmailBatchRequest; 0] = [];

        assert_send(client.profile_get());
        assert_send(client.message_list(&Default::default()));
        assert_send(client.message_get("m1", GmailMessageFormat::Raw, &["Subject"]));
        assert_send(client.batch::<serde_json::Value>(&requests));
        assert_send(client.history_poll("INBOX", Some("100")));
    }

    /// The same network failure reads the same whatever the method, and a
    /// failure of Gmail's own reads as none.
    #[test]
    fn http_send_error_tells_the_network_from_a_refusal() {
        let connect = fail(HttpSendError::Connect(NetError::TimedOut));
        let mut client = Scripted::new(vec![connect]);
        let err = client.label_list().unwrap_err();
        assert!(
            matches!(err.http_send_error(), Some(HttpSendError::Connect(_))),
            "{err:?}"
        );

        let lost = fail(HttpSendError::Net(NetError::Eof));
        let mut client = Scripted::new(vec![lost]);
        let err = client.history_poll("INBOX", Some("100")).unwrap_err();
        assert!(
            matches!(
                &err,
                GmailClientError::HistoryPoll(GmailHistoryPollError::Send(_))
            ),
            "{err:?}"
        );
        assert!(
            matches!(err.http_send_error(), Some(HttpSendError::Net(_))),
            "{err:?}"
        );

        let cut = fail(HttpSendError::Send(Http11SendError::Eof));
        let mut client = Scripted::new(vec![cut]);
        let requests = [GmailBatchRequest::message_delete("d1", "me", "m1").unwrap()];
        let err = client.batch::<serde_json::Value>(&requests).unwrap_err();
        assert!(
            matches!(err.http_send_error(), Some(HttpSendError::Send(_))),
            "{err:?}"
        );

        let mut client = Scripted::new(vec![send(403, b"")]);
        let err = client.label_list().unwrap_err();
        assert!(err.http_send_error().is_none(), "{err:?}");
        assert!(
            matches!(&err, GmailClientError::Send(err) if err.api().map(|err| err.status) == Some(403)),
            "{err:?}"
        );

        let transport = HttpClientError::Send(HttpSendError::Net(NetError::Interrupted));
        let err = GmailClientError::Transport(Box::new(transport));
        assert!(matches!(
            err.http_send_error(),
            Some(HttpSendError::Net(NetError::Interrupted))
        ));
    }

    /// The passthrough sends the request as it is, its credential the one
    /// the caller put in it.
    #[test]
    fn raw_sends_the_request_as_it_is() {
        use crate::v1::send::{gmail_api_url, gmail_request};

        let mut client = Scripted::new(vec![ok(br#"{"labels":[]}"#)]);
        let url = gmail_api_url(&["users", "me", "labels"]).unwrap();
        let request = gmail_request(client.http_auth(), "GET", url).unwrap();
        let labels: serde_json::Value = client.raw(request).unwrap();

        assert_eq!(labels, serde_json::json!({ "labels": [] }));
        assert_eq!(client.lines, ["GET /gmail/v1/users/me/labels HTTP/1.1"]);
    }

    /// The std client offers `http/1.1` through ALPN unless the options
    /// name protocols of their own, which replace it.
    #[cfg(feature = "std")]
    #[test]
    fn std_client_offers_http11_unless_the_options_name_protocols() {
        use alloc::string::ToString;

        use crate::v1::client::{GmailClientStd, GmailClientStdOptions};

        let auth = SecretString::from("Bearer t");
        let mut client = GmailClientStd::new(auth.clone(), Default::default());
        assert_eq!(client.http().layer().alpn, ["http/1.1"]);

        let mut opts = GmailClientStdOptions::default();
        opts.tls.rustls.alpn = vec!["h2".to_string()];
        let mut client = GmailClientStd::new(auth, opts);
        assert_eq!(client.http().layer().alpn, ["h2"]);
    }

    /// Each message of an error's chain says its own level only: none
    /// repeats the message of a source below it, which a caller prints
    /// by walking `source()`.
    #[test]
    fn no_error_message_repeats_its_source() {
        use alloc::string::ToString;
        use core::error::Error;

        use crate::v1::batch::GmailBatchResponseError;

        let json = || serde_json::from_str::<u8>("x").unwrap_err();
        let lost = || HttpSendError::Connect(NetError::Eof);
        let url = || url::Url::parse("no scheme").unwrap_err();

        let errors: Vec<Box<dyn Error>> = vec![
            Box::new(GmailSendError::Send(lost())),
            Box::new(GmailSendError::SerializeRequest(json())),
            Box::new(GmailSendError::ParseResponse(json())),
            Box::new(GmailSendError::ParseUrl(url())),
            Box::new(GmailBatchResponseError::ParseResponse(json())),
            Box::new(GmailHistoryPollError::from(GmailSendError::Send(lost()))),
            Box::new(GmailClientError::from(GmailSendError::Send(lost()))),
            Box::new(GmailClientError::from(GmailHistoryPollError::from(
                GmailSendError::Send(lost()),
            ))),
            Box::new(GmailClientError::Transport(Box::new(
                HttpClientError::Send(lost()),
            ))),
        ];

        for err in errors {
            let top = err.to_string();
            let mut cur = err.source();

            while let Some(source) = cur {
                assert!(
                    !top.contains(&source.to_string()),
                    "{top:?} repeats {source}"
                );
                cur = source.source();
            }
        }
    }
}
