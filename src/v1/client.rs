//! # Gmail client surfaces
//!
//! [`GmailClient`] and [`GmailClientAsync`] carry the method surface
//! (`client` feature, no std): implement `run`, which pumps a coroutine over
//! io-http's [`Http`] vocabulary against a transport, and the accessors to
//! the credential and the mailbox owner, and inherit every method.
//!
//! The submodules hold the rest: [`error`] the error of every surface,
//! [`connect`] the options a client opens its connections with, [`std`] the
//! blocking implementation (`std` feature).
//!
//! The crate picks no TLS provider: the application enables one on
//! pimalaya-stream (`rustls-ring`, `rustls-aws` or `native-tls`), and
//! feature unification hands it to the host. Without one, an `https`
//! request fails at its connection.
//!
//! # Example
//!
//! ```rust,no_run
//! use io_gmail::v1::client::{GmailClient, std::GmailClientStd};
//! use secrecy::SecretString;
//!
//! let http_auth = SecretString::from("Bearer token");
//! let mut client = GmailClientStd::new(http_auth, Default::default());
//! let profile = client.profile_get().unwrap();
//!
//! println!("email address: {}", profile.email_address);
//! ```

#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
pub mod connect;
pub mod error;
#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
pub mod std;

use core::future::Future;

use alloc::{borrow::ToOwned, string::String, vec::Vec};

use io_free::io::Io;
use io_http::{coroutine::Http, rfc9110::request::HttpRequest};
use secrecy::SecretString;
use serde::de::DeserializeOwned;

use crate::v1::{
    batch::{GmailBatchRequest, GmailBatchResponse, gmail_batch},
    client::error::GmailClientError,
    history_poll::{GmailHistoryPollEvent, gmail_history_poll},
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
    send::{GmailNoResponse, gmail_send},
};

/// The vocabulary token every client method runs with.
pub const IO: Io<Http> = Io::new();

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
        /// [`GmailClientStd`]: crate::v1::client::std::GmailClientStd
        /// [`GmailSendError::UnexpectedRedirect`]: crate::v1::send::GmailSendError::UnexpectedRedirect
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
