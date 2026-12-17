//! # PIM
//!
//! Gmail as a backend of io-pim's contract: [`GmailPimBackend`] lists the
//! labels as mailboxes and the envelopes of one, searches them, reads and
//! sends a message and adds one to a label, writes the flags of messages
//! as labels, copies and moves messages between labels and deletes them,
//! reads and changes the auto-reply, over the session it keeps between
//! calls, its token asked of the host when the session opens.
//!
//! It declares what it serves, each capability with its level and its
//! note (io-pim's `PimCapabilities`), and its session is built before a
//! command, no request sent (`PimSession`).

use core::{error::Error, iter, time::Duration};

use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use chrono::{DateTime, Days, NaiveDate, NaiveTime, Utc};
use io_free::{io::Io, vocab::Yields};
use io_net::NetIo;
use io_pim::{
    capability::{
        PimCapabilities, PimCapability as C, PimSearchOption as O,
        PimSupport::{self, Full, None as Not, Partial},
    },
    error::{PimError, PimErrorCode, Result, pim_text_sanitize},
    mail::{
        envelope::{PimAddress, PimEnvelope, PimEnvelopeList, PimEnvelopes},
        flag::{PimFlag, PimFlagIana, PimFlagOp, PimFlagWrite, PimFlagged, pim_flags},
        header::{pim_date, pim_message_id, pim_message_ids},
        mailbox::{
            PimMailbox, PimMailboxCreate, PimMailboxDelete, PimMailboxList, PimMailboxRename,
            PimMailboxRole, PimMailboxes, pim_mailbox_duplicate, pim_mailbox_level,
            pim_mailbox_resolve,
        },
        message::{
            PimDeletion, PimMessage, PimMessageAdd, PimMessageCopy, PimMessageGet, PimMessageMove,
            PimMessageTrash, PimMessagesDeleted, PimMessagesDone, PimSubmit, pim_message_missing,
        },
        search::{
            PimEnvelopeSearch, PimSearch, PimSearchFilter, PimSearchText, pim_envelopes_sort,
            pim_search_unsupported,
        },
        vacation::{
            PimVacation, PimVacationGet, PimVacationPatch, PimVacationSet, pim_vacation_date,
        },
    },
    secret::{PimSecretGet, PimSecretKey},
    session::PimSession,
};
use io_time::{TimeAsk, TimeIo};
use mime::{
    header::marker::IN_REPLY_TO,
    tree::{cst::MimeCst, field::address::parse_addresses, parse::MimeParseOptions},
};
use secrecy::{ExposeSecret, SecretString};
use serde::de::{DeserializeOwned, IgnoredAny};

use crate::v1::{
    batch::{GmailBatchRequest, GmailBatchResponseError, gmail_batch},
    client::GmailSession,
    rest::{
        labels::{
            GmailLabel, create::gmail_label_create, delete::gmail_label_delete,
            get::gmail_label_get, list::gmail_label_list, patch::gmail_label_patch,
        },
        messages::{
            GmailInternalDateSource, GmailMessage, GmailMessageFormat, decode_raw, encode_raw,
            get::gmail_message_get,
            insert::gmail_message_insert,
            list::{GmailMessageListParams, gmail_message_list},
            modify::gmail_message_modify,
            send::gmail_message_send,
        },
        settings::{
            GmailVacationSettings, get_vacation::gmail_vacation_get,
            update_vacation::gmail_vacation_update,
        },
    },
    send::{GmailApiError, GmailSendError},
};

/// The system label of an unread message, its absence meaning seen.
const UNREAD: &str = "UNREAD";
/// The system label of a flagged message.
const STARRED: &str = "STARRED";
/// The system label of an important message.
const IMPORTANT: &str = "IMPORTANT";
/// The system label of a draft.
const DRAFT: &str = "DRAFT";
/// The system label of junk.
const SPAM: &str = "SPAM";
/// The system label every sent message carries.
const SENT: &str = "SENT";
/// The calls one batch holds, as many as Google advises for Gmail.
const BATCH_SIZE: usize = 50;
/// How many times a throttled call is sent again.
const BATCH_RETRIES: usize = 3;
/// The wait before a retry when Gmail names none.
const BATCH_DEFAULT_WAIT: Duration = Duration::from_secs(1);
/// The longest `Retry-After` honoured between two tries.
const BATCH_MAX_WAIT: Duration = Duration::from_secs(10);
/// The largest page `messages.list` serves.
const LIST_MAX_RESULTS: u32 = 500;

/// Where the text clauses differ.
const TEXT: &str =
    "whole words and phrases; a prefix (a trailing `*`) refused, Gmail having no prefix search";

/// Where the date clauses differ.
const DATE: &str = "compared with the received date, in UTC days, rather than `Date:`";

/// What a page-local sort leaves out.
const PAGE_SORT: &str = "orders the fetched page only, the server answering in its own order";

/// The Gmail account: the OAuth 2.0 token, the owner of the mailbox and
/// the protocols an `https` connection offers through ALPN.
pub struct GmailPimConfig {
    /// The key of the bearer token.
    pub token: PimSecretKey,
    /// The owner of the mailbox, `me` or an address.
    pub user_id: String,
    /// The protocols an `https` connection offers through ALPN.
    pub alpn: Vec<String>,
}

/// The Gmail backend: its configuration, the session it keeps between
/// calls, and the id and bytes of the message it sent last, whose copy a
/// label files.
pub struct GmailPimBackend {
    /// The account.
    pub config: GmailPimConfig,
    /// The session kept between calls.
    pub session: Option<GmailSession>,
    /// The message sent last, by id, until a copy of it is added.
    pub sent: Option<(String, Vec<u8>)>,
}

impl GmailPimBackend {
    /// The kept session, else one built on the token asked of the host, no
    /// request sent. A refused token stays with the host.
    pub async fn session<V: Yields<PimSecretGet>>(
        &mut self,
        io: Io<V>,
    ) -> Result<&mut GmailSession> {
        if let Some(kept) = self.session.take() {
            return Ok(self.session.insert(kept));
        }

        let token = io.r#yield::<PimSecretGet, _, _>(self.config.token, |token| token);
        let token = token.await?;
        let auth = format!("Bearer {}", token.expose_secret());
        let mut session = GmailSession::new(SecretString::from(auth));
        session.user_id = self.config.user_id.clone();
        session.layer.alpn = self.config.alpn.clone();
        Ok(self.session.insert(session))
    }

    /// Every label (`labels.list`), in Gmail's order.
    async fn labels<V: NetIo + Yields<PimSecretGet>>(
        &mut self,
        io: Io<V>,
    ) -> Result<Vec<GmailLabel>> {
        let session = self.session(io).await?;
        let list = async |http, auth: &_, user: &_| gmail_label_list(http, auth, user).await;
        Ok(session.run(io, list).await.map_err(failed)?.labels)
    }

    /// The id of the label `mailbox` names by id, else by name, else by
    /// role; several names or roles are refused, and none is
    /// `mailbox-not-found`.
    async fn resolve<V: NetIo + Yields<PimSecretGet>>(
        &mut self,
        io: Io<V>,
        mailbox: &str,
    ) -> Result<String> {
        let labels = self.labels(io).await?;
        let listed = labels
            .iter()
            .map(|l| (l.id.as_str(), Some(l.name.as_str()), role(&l.id)));
        let text = format!("Gmail has no label `{mailbox}`, by id, name or role");
        let not_found = || PimError::new(PimErrorCode::MailboxNotFound, text);
        pim_mailbox_resolve(mailbox, listed)?.ok_or_else(not_found)
    }

    /// The thread of the first `In-Reply-To:` parent of `message` the
    /// account holds, found by `rfc822msgid:`: Gmail threads a message by
    /// its `threadId` alone. A parent a query cannot carry is skipped.
    async fn thread<V: NetIo + Yields<PimSecretGet>>(
        &mut self,
        io: Io<V>,
        message: &[u8],
    ) -> Result<Option<String>> {
        let opts = MimeParseOptions {
            structure_depth: Some(0),
            ..Default::default()
        };
        let parents = MimeCst::parse_with(message, opts)
            .root
            .header::<IN_REPLY_TO>();
        let parents = parents.unwrap_or_default().into_iter();
        let parents = parents.filter_map(|id| pim_message_id(&id)).filter(|id| {
            let quoted = |c| matches!(c, '"' | '{' | '}' | '(' | ')');
            id.chars().all(|c| c.is_ascii_graphic() && !quoted(c))
        });

        for parent in parents {
            let q = format!("rfc822msgid:{parent}");
            let params = GmailMessageListParams {
                q: Some(&q),
                max_results: Some(1),
                include_spam_trash: true,
                ..Default::default()
            };
            let session = self.session(io).await?;
            let list = async |http, auth: &_, user: &_| {
                gmail_message_list(http, auth, user, &params).await
            };
            let messages = session.run(io, list).await.map_err(failed)?.messages;
            if let Some(thread_id) = messages.into_iter().find_map(|m| m.thread_id) {
                return Ok(Some(thread_id));
            }
        }

        Ok(None)
    }

    /// The messages of `ids` in `format` by batched `messages.get`, one
    /// answer per id in order.
    async fn messages<V: NetIo + Yields<PimSecretGet> + TimeIo>(
        &mut self,
        io: Io<V>,
        ids: &[impl AsRef<str>],
        format: GmailMessageFormat,
    ) -> Result<Vec<core::result::Result<GmailMessage, GmailBatchResponseError>>> {
        let session = self.session(io).await?;
        let requests = ids.iter().enumerate().map(|(index, id)| {
            GmailBatchRequest::message_get(index, &session.user_id, id.as_ref(), format, &[])
        });
        let requests = requests.collect::<core::result::Result<Vec<_>, _>>();
        self.batch(io, &requests.map_err(failed)?).await
    }

    /// The answers to `requests`, one per request in order, at most
    /// [`BATCH_SIZE`] calls a batch; a throttled call, or a `GET` answered
    /// 5xx, is sent again after the round's longest `Retry-After`, up to
    /// [`BATCH_RETRIES`] times, a call left unanswered `Missing`.
    async fn batch<V: NetIo + Yields<PimSecretGet> + TimeIo, T: DeserializeOwned>(
        &mut self,
        io: Io<V>,
        requests: &[GmailBatchRequest],
    ) -> Result<Vec<core::result::Result<T, GmailBatchResponseError>>> {
        let session = self.session(io).await?;
        let mut answers = Vec::from_iter(requests.iter().map(|_| None));
        let mut pending = Vec::from_iter(0..requests.len());

        for attempt in 0..=BATCH_RETRIES {
            let (mut retry, mut wait) = (Vec::new(), Duration::ZERO);

            for chunk in pending.chunks(BATCH_SIZE) {
                let batch = Vec::from_iter(chunk.iter().filter_map(|i| requests.get(*i).cloned()));
                let send = async |http, auth: &_, _: &_| gmail_batch(http, auth, &batch).await;
                let responses = session.run(io, send).await.map_err(failed)?;

                for response in responses {
                    let Some(index) = response.id.parse().ok().filter(|i| chunk.contains(i)) else {
                        continue;
                    };
                    let safe = requests[index].method == "GET";
                    let worth = |api: &GmailApiError| {
                        api.is_rate_limited()
                            || (safe && matches!(api.status, 500 | 502 | 503 | 504))
                    };

                    match response.result {
                        Err(err) if attempt < BATCH_RETRIES && err.api().is_some_and(worth) => {
                            wait = wait.max(err.retry_after().unwrap_or(BATCH_DEFAULT_WAIT));
                            retry.push(index);
                        }
                        result => answers[index] = Some(result),
                    }
                }
            }

            if retry.is_empty() {
                break;
            }

            let _ = io.sleep(wait.min(BATCH_MAX_WAIT)).await;
            pending = retry;
        }

        let mut done = Vec::with_capacity(answers.len());
        for answer in answers {
            done.push(answer.unwrap_or(Err(GmailBatchResponseError::Missing)));
        }
        Ok(done)
    }

    /// The ids of `ids` whose message carries `label`, as a batched
    /// `messages.get` tells, Gmail ids naming messages account-wide; each
    /// other one, or one Gmail could not answer, an item error.
    async fn labelled<'a, V: NetIo + Yields<PimSecretGet> + TimeIo>(
        &mut self,
        io: Io<V>,
        label: &str,
        ids: &[&'a str],
    ) -> Result<(Vec<&'a str>, Vec<(Option<String>, PimError)>)> {
        let answers = self.messages(io, ids, GmailMessageFormat::Minimal).await?;
        let (mut found, mut errors) = (Vec::new(), Vec::new());

        for (id, answer) in ids.iter().zip(answers) {
            match answer {
                Ok(message) if message.label_ids.iter().any(|held| held == label) => {
                    found.push(*id)
                }
                Err(err) if !err.api().is_some_and(unknown) => {
                    errors.push((Some(id.to_string()), unanswered(err)))
                }
                _ => errors.push(pim_message_missing(id)),
            }
        }

        Ok((found, errors))
    }

    /// Adds `add` and removes `remove` on each message of `ids` by a
    /// batched `messages.modify`, as [`Self::write`] counts it.
    async fn modify<V: NetIo + Yields<PimSecretGet> + TimeIo>(
        &mut self,
        io: Io<V>,
        (ids, errors): (Vec<&str>, Vec<(Option<String>, PimError)>),
        add: &[String],
        remove: &[String],
    ) -> Result<PimMessagesDone> {
        let session = self.session(io).await?;
        let requests = ids.iter().enumerate().map(|(index, id)| {
            GmailBatchRequest::message_modify(index, &session.user_id, id, add, remove)
        });
        let requests = requests.collect::<core::result::Result<Vec<_>, _>>();
        let requests = requests.map_err(failed)?;
        self.write(io, (ids, errors), &requests).await
    }

    /// Sends `requests`, one write per message of `ids`, batched: how many
    /// Gmail wrote, each other one an item error after `errors`.
    async fn write<V: NetIo + Yields<PimSecretGet> + TimeIo>(
        &mut self,
        io: Io<V>,
        (ids, mut errors): (Vec<&str>, Vec<(Option<String>, PimError)>),
        requests: &[GmailBatchRequest],
    ) -> Result<PimMessagesDone> {
        let answers = self.batch::<_, IgnoredAny>(io, requests).await?;
        let mut count = 0;

        for (id, answer) in ids.iter().zip(answers) {
            match answer {
                Ok(_) => count += 1,
                Err(err) => errors.push((Some(id.to_string()), unanswered(err))),
            }
        }

        Ok(PimMessagesDone { count, errors })
    }
}

impl PimCapabilities for GmailPimBackend {
    const CAPABILITIES: &'static [(C, PimSupport)] = &[
        (C::MailboxList, Full),
        (C::EnvelopeList, Full),
        (C::MessageRead, Full),
        (C::AttachmentList, Full),
        (C::MessageMove, Full),
        (C::FlagsSeen, Full),
        (C::FlagsFlagged, Full),
        (C::Search(O::Text), Partial(TEXT)),
        (C::Search(O::Title), Partial(TEXT)),
        (
            C::Search(O::Body),
            Partial(
                "a word anywhere in the message, headers included; a prefix (a trailing `*`) refused, Gmail having no prefix search",
            ),
        ),
        (C::Search(O::From), Partial(TEXT)),
        (C::Search(O::To), Partial(TEXT)),
        (C::Search(O::Cc), Partial(TEXT)),
        (C::Search(O::Bcc), Partial(TEXT)),
        (C::Search(O::With), Partial(TEXT)),
        (C::Search(O::IsRead), Full),
        (C::Search(O::IsFlagged), Full),
        (C::Search(O::IsAnswered), Not("Gmail has no label for it")),
        (C::Search(O::IsDraft), Full),
        (
            C::Search(O::Tag),
            Partial("`$Important` and `$Junk` only, as labels"),
        ),
        (
            C::Search(O::HasAttachment),
            Partial("Gmail's `has:attachment`, which counts inline images too"),
        ),
        (C::Search(O::Date), Partial(DATE)),
        (C::Search(O::DateInstant), Partial(DATE)),
        (C::Search(O::Mid), Full),
        (C::Search(O::SortNewestFirst), Partial(PAGE_SORT)),
        (C::Search(O::SortOldestFirst), Partial(PAGE_SORT)),
        (C::Search(O::SortTitle), Partial(PAGE_SORT)),
        (C::Search(O::SortSender), Partial(PAGE_SORT)),
        (
            C::Search(O::SortRelevance),
            Not("no ranking without an index; a pimdir store's index ranks"),
        ),
        (C::MailboxCreate, Full),
        (C::MailboxRename, Full),
        (
            C::MailboxDelete,
            Partial(
                "the label goes, its messages staying under their other labels or in All Mail and its sublabels under their full names",
            ),
        ),
        (C::FlagsImportant, Full),
        (
            C::FlagsJunk,
            Partial("the `SPAM` label, which moves the message to Spam"),
        ),
        (C::Vacation, Full),
        (
            C::EnvelopeSearch,
            Partial("text matches by words, as the Gmail search box does"),
        ),
        (
            C::MessageAdd,
            Partial("inserted as `messages.insert` does: no filters, no spam scan"),
        ),
        (
            C::MessageCopy,
            Partial(
                "the message is added to the target mailbox rather than duplicated, so both share flags, and deleting one deletes both",
            ),
        ),
        (C::MessageRemove, Full),
        (C::MessageTrash, Full),
        (C::FlagsAnswered, Not("Gmail has no label for it")),
        (
            C::FlagsDraft,
            Not(
                "Gmail applies `DRAFT` itself and refuses it from a client; `gmail drafts` makes a draft",
            ),
        ),
        (C::Submit, Full),
        (C::SubmitCopy, Full),
    ];
}

impl<V: Yields<PimSecretGet>> PimSession<V> for GmailPimBackend {
    /// The kept session, else one built on the token ([`Self::session`]),
    /// no request sent.
    async fn session_open(&mut self, io: Io<V>) -> Result<()> {
        self.session(io).await.map(drop)
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimMailboxList<V> for GmailPimBackend {
    /// Every label, in Gmail's order, a system label carrying its role;
    /// with `counts`, each counted by its own `labels.get`, a refused one
    /// listed without counts beside its item error.
    async fn mailbox_list(&mut self, io: Io<V>, counts: bool) -> Result<PimMailboxes> {
        let labels = self.labels(io).await?;
        let (mut mailboxes, mut errors) = (Vec::new(), Vec::new());

        for label in labels {
            if !counts {
                mailboxes.push(mailbox(label));
                continue;
            }

            let session = self.session(io).await?;
            let id = label.id.as_str();
            let get = async |http, auth: &_, user: &_| gmail_label_get(http, auth, user, id).await;
            match session.run(io, get).await {
                Ok(full) => mailboxes.push(mailbox(full)),
                Err(err) if err.api().is_some() => {
                    let text = "Cannot count the messages of the label";
                    let item = failed(err).wrap(PimErrorCode::MailboxUnreadable, text);
                    errors.push((Some(label.id.clone()), item));
                    mailboxes.push(mailbox(label));
                }
                Err(err) => return Err(failed(err)),
            }
        }

        Ok(PimMailboxes { mailboxes, errors })
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimMailboxCreate<V> for GmailPimBackend {
    /// Creates the label `name` at the top, or under `parent`, resolved as
    /// listed, as `<parent>/<name>`, Gmail nesting labels by name; a name a
    /// label holds already (HTTP 409) is `mailbox-duplicate`.
    async fn mailbox_create(
        &mut self,
        io: Io<V>,
        name: &str,
        parent: Option<&str>,
    ) -> Result<(Option<String>, String)> {
        let parent = match parent {
            Some(parent) => Some(self.resolve(io, parent).await?),
            None => None,
        };
        pim_mailbox_level(name, '/')?;

        let session = self.session(io).await?;
        let full = match parent.as_deref() {
            Some(id) => {
                let get =
                    async |http, auth: &_, user: &_| gmail_label_get(http, auth, user, id).await;
                let parent = session.run(io, get).await.map_err(failed)?.name;
                format!("{parent}/{name}")
            }
            None => name.to_string(),
        };

        let label = GmailLabel {
            name: full,
            ..Default::default()
        };
        let create =
            async |http, auth: &_, user: &_| gmail_label_create(http, auth, user, &label).await;

        match session.run(io, create).await {
            Ok(created) => Ok((Some(created.id), name.to_string())),
            Err(err) if err.api().is_some_and(|api| api.status == 409) => {
                Err(pim_mailbox_duplicate(&label.name, Some(&err)))
            }
            Err(err) => Err(failed(err)),
        }
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimMailboxRename<V> for GmailPimBackend {
    /// Renames the last level of the label, resolved as listed, to `name`
    /// (`labels.patch`, its colour and visibility kept), and each of its
    /// sublabels too, Gmail nesting labels by name alone; its id kept.
    async fn mailbox_rename(
        &mut self,
        io: Io<V>,
        mailbox: &str,
        name: &str,
    ) -> Result<(Option<String>, String)> {
        let id = self.resolve(io, mailbox).await?;
        pim_mailbox_level(name, '/')?;

        let session = self.session(io).await?;
        let get = async |http, auth: &_, user: &_| gmail_label_get(http, auth, user, &id).await;
        let current = session.run(io, get).await.map_err(failed)?.name;
        let renamed = match current.rsplit_once('/') {
            Some((parent, _)) => format!("{parent}/{name}"),
            None => name.to_string(),
        };

        let prefix = format!("{current}/");
        let labels = self.labels(io).await?.into_iter();
        let sublabels = labels.filter_map(|label| {
            let rest = label.name.strip_prefix(&prefix)?;
            Some((label.id.clone(), format!("{renamed}/{rest}")))
        });
        let renames = Vec::from_iter(iter::once((id.clone(), renamed.clone())).chain(sublabels));

        let session = self.session(io).await?;
        for (id, name) in renames {
            let label = GmailLabel {
                id,
                name,
                ..Default::default()
            };
            let patch =
                async |http, auth: &_, user: &_| gmail_label_patch(http, auth, user, &label).await;
            session.run(io, patch).await.map_err(failed)?;
        }

        Ok((Some(id), name.to_string()))
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimMailboxDelete<V> for GmailPimBackend {
    /// Deletes the label, resolved as listed (`labels.delete`), its messages
    /// staying under their other labels or in All Mail.
    async fn mailbox_delete(&mut self, io: Io<V>, mailbox: &str) -> Result<String> {
        let id = self.resolve(io, mailbox).await?;
        let session = self.session(io).await?;
        let delete =
            async |http, auth: &_, user: &_| gmail_label_delete(http, auth, user, &id).await;
        session.run(io, delete).await.map_err(failed)?;
        Ok(id)
    }
}

impl<V: NetIo + Yields<PimSecretGet> + TimeIo> PimEnvelopeList<V> for GmailPimBackend {
    /// The ids of the page in the label, resolved as listed, read one past
    /// it (Gmail gives a next page token after an exactly full last page
    /// too), then their metadata batched. A message deleted since is left
    /// out; one Gmail could not answer is an item error. No total, Gmail's
    /// being an estimate; no attachment mark, metadata holding no MIME
    /// structure.
    async fn envelope_list(
        &mut self,
        io: Io<V>,
        mailbox: &str,
        page: u32,
        size: Option<u32>,
        _attachment: bool,
    ) -> Result<PimEnvelopes> {
        let label = self.resolve(io, mailbox).await?;
        self.envelopes(io, &label, None, page, size).await
    }
}

impl<V: NetIo + Yields<PimSecretGet> + TimeIo> PimEnvelopeSearch<V> for GmailPimBackend {
    /// The envelopes [`PimEnvelopeList`] reads, those of the messages the
    /// search's filter matches as one `q`, the Gmail search box syntax,
    /// then sorted in its order, the pages staying in Gmail's newest first.
    /// A date is sent as Unix seconds bounding its UTC day and compared
    /// with the internal date, when Gmail received the message.
    async fn envelope_search(
        &mut self,
        io: Io<V>,
        mailbox: &str,
        search: &PimSearch<'_>,
        page: u32,
        size: Option<u32>,
        _attachment: bool,
    ) -> Result<PimEnvelopes> {
        let label = self.resolve(io, mailbox).await?;
        let q = search.filter.map(gmail_q).transpose()?;
        let mut listed = self.envelopes(io, &label, q.as_deref(), page, size).await?;
        if let Some(sort) = search.sort {
            pim_envelopes_sort(&mut listed.envelopes, Some(sort));
        }
        Ok(listed)
    }
}

impl GmailPimBackend {
    /// The envelopes of page `page` of `size` of the messages of `label`
    /// matching `q`, as [`PimEnvelopeList`] reads them.
    async fn envelopes<V: NetIo + Yields<PimSecretGet> + TimeIo>(
        &mut self,
        io: Io<V>,
        label: &str,
        q: Option<&str>,
        page: u32,
        size: Option<u32>,
    ) -> Result<PimEnvelopes> {
        let label = label.to_string();
        let (start, end) = match size {
            Some(size) => {
                let start = (page.max(1) as usize - 1).saturating_mul(size as usize);
                (start, start.saturating_add(size as usize))
            }
            None => (0, usize::MAX),
        };
        let (wanted, labels) = (end.saturating_add(1), vec![label.clone()]);
        let (mut ids, mut token) = (Vec::new(), None::<String>);

        while ids.len() < wanted {
            let left = u32::try_from(wanted - ids.len()).unwrap_or(LIST_MAX_RESULTS);
            let params = GmailMessageListParams {
                q,
                label_ids: &labels,
                max_results: Some(left.min(LIST_MAX_RESULTS)),
                page_token: token.as_deref(),
                include_spam_trash: matches!(label.as_str(), SPAM | "TRASH"),
            };
            let session = self.session(io).await?;
            let list = async |http, auth: &_, user: &_| {
                gmail_message_list(http, auth, user, &params).await
            };
            let listed = session.run(io, list).await.map_err(failed)?;

            if listed.messages.is_empty() {
                break;
            }
            ids.extend(listed.messages.into_iter().map(|message| message.id));

            match listed.next_page_token {
                Some(next) => token = Some(next),
                None => break,
            }
        }

        let more = ids.len() > end;
        ids.truncate(end);
        let ids = ids.split_off(start.min(ids.len()));
        let answers = self
            .messages(io, &ids, GmailMessageFormat::Metadata)
            .await?;
        let (mut envelopes, mut errors) = (Vec::new(), Vec::new());

        for (id, answer) in ids.into_iter().zip(answers) {
            match answer {
                Ok(message) => envelopes.push(envelope(message)),
                Err(err) if err.is_not_found() => continue,
                Err(err) => errors.push((Some(id), unanswered(err))),
            }
        }

        Ok(PimEnvelopes {
            envelopes,
            more,
            total: None,
            errors,
        })
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimMessageGet<V> for GmailPimBackend {
    /// The message in its raw form (`messages.get`), which must carry the
    /// label, by id else resolved as listed, Gmail ids naming messages
    /// account-wide; its flags from its system labels. With `seen`, its
    /// `UNREAD` label removed (`messages.modify`).
    async fn message_get(
        &mut self,
        io: Io<V>,
        mailbox: &str,
        id: &str,
        seen: bool,
    ) -> Result<PimMessage> {
        let session = self.session(io).await?;
        let format = GmailMessageFormat::Raw;
        let get = async |http, auth: &_, user: &_| {
            gmail_message_get(http, auth, user, id, format, &[]).await
        };
        let message = match session.run(io, get).await {
            Ok(message) => message,
            Err(err) if err.api().is_some_and(unknown) => {
                let text = format!("Message `{id}` not found");
                let code = PimErrorCode::MessageNotFound;
                return Err(PimError::wrapped(code, text, &err as &dyn Error));
            }
            Err(err) => return Err(failed(err)),
        };

        let held = |label: &str| message.label_ids.iter().any(|held| held == label);
        if !held(mailbox) && !held(&self.resolve(io, mailbox).await?) {
            let text = format!("Message `{id}` not found in `{mailbox}`");
            return Err(PimError::new(PimErrorCode::MessageNotFound, text));
        }

        let raw = message.raw.as_deref();
        let raw = raw.ok_or_else(|| backend("Gmail message has no raw payload"))?;
        let raw = decode_raw(raw);
        let raw =
            raw.map_err(|err| backend(format!("Gmail raw message could not be decoded: {err}")))?;
        let mut flags = flags(&message.label_ids);

        if seen {
            let session = self.session(io).await?;
            let remove = [UNREAD.to_string()];
            let modify = async |http, auth: &_, user: &_| {
                gmail_message_modify(http, auth, user, id, &[], &remove).await
            };
            session.run(io, modify).await.map_err(failed)?;
            flags.push(PimFlag::from_iana(PimFlagIana::Seen));
        }

        let flags = pim_flags(flags);
        Ok(PimMessage { raw, flags })
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimSubmit<V> for GmailPimBackend {
    /// Sends the message (`messages.send`) in the thread it answers,
    /// Gmail filing it under `SENT`; its id kept for the copy.
    async fn submit(&mut self, io: Io<V>, message: &[u8]) -> Result<()> {
        let sent = GmailMessage {
            thread_id: self.thread(io, message).await?,
            raw: Some(encode_raw(message)),
            ..Default::default()
        };
        let session = self.session(io).await?;
        let send =
            async |http, auth: &_, user: &_| gmail_message_send(http, auth, user, &sent).await;
        let id = session.run(io, send).await.map_err(failed)?.id;
        self.sent = Some((id, message.to_vec()));
        Ok(())
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimMessageAdd<V> for GmailPimBackend {
    /// The message sent last, added again, takes the label, resolved as
    /// listed, and `flags` in place of a second copy. Any other is inserted
    /// (`messages.insert`) under the label and the labels of `flags`, dated
    /// by its `Date:`, in the thread it answers. Gives the message's id.
    async fn message_add(
        &mut self,
        io: Io<V>,
        mailbox: &str,
        message: &[u8],
        flags: &[PimFlag],
    ) -> Result<Option<String>> {
        let sent = self.sent.take().filter(|(_, sent)| sent == message);
        let label = self.resolve(io, mailbox).await?;
        let iana = |iana| flags.iter().any(|flag| flag.iana == Some(iana));

        let Some((id, _)) = sent else {
            let mut label_ids = vec![label];
            let marks = [
                (!iana(PimFlagIana::Seen), UNREAD),
                (iana(PimFlagIana::Flagged), STARRED),
                (iana(PimFlagIana::Important), IMPORTANT),
                (iana(PimFlagIana::Junk), SPAM),
            ];
            label_ids.extend(marks.iter().filter(|m| m.0).map(|m| m.1.to_string()));
            let custom = flags.iter().filter(|flag| flag.iana.is_none());
            label_ids.extend(custom.map(|flag| flag.raw.clone()));

            let inserted = GmailMessage {
                thread_id: self.thread(io, message).await?,
                raw: Some(encode_raw(message)),
                label_ids,
                ..Default::default()
            };
            let session = self.session(io).await?;
            let source = Some(GmailInternalDateSource::DateHeader);
            let insert = async |http, auth: &_, user: &_| {
                gmail_message_insert(http, auth, user, &inserted, source, false).await
            };
            return Ok(Some(session.run(io, insert).await.map_err(failed)?.id));
        };

        let (mut add, mut remove) = (Vec::new(), Vec::new());
        for flag in flags {
            match flag.iana {
                Some(PimFlagIana::Seen) => remove.push(UNREAD.to_string()),
                Some(PimFlagIana::Flagged) => add.push(STARRED.to_string()),
                Some(PimFlagIana::Important) => add.push(IMPORTANT.to_string()),
                Some(PimFlagIana::Draft) => add.push(DRAFT.to_string()),
                Some(PimFlagIana::Junk) => add.push(SPAM.to_string()),
                Some(_) => {}
                None => add.push(flag.raw.clone()),
            }
        }
        if label != SENT {
            add.push(label);
        }

        if !add.is_empty() || !remove.is_empty() {
            let session = self.session(io).await?;
            let modify = async |http, auth: &_, user: &_| {
                gmail_message_modify(http, auth, user, &id, &add, &remove).await
            };
            session.run(io, modify).await.map_err(failed)?;
        }

        Ok(Some(id))
    }
}

impl<V: NetIo + Yields<PimSecretGet> + TimeIo> PimFlagWrite<V> for GmailPimBackend {
    /// Adds and removes the [`labels`] of `flags` on the messages of `ids`
    /// carrying the label, resolved as listed, as a batched `messages.get`
    /// tells, Gmail ids naming messages account-wide; then a batched
    /// `messages.modify`, none when no label changes. A message Gmail
    /// could not answer is an item error.
    async fn flag_write(
        &mut self,
        io: Io<V>,
        mailbox: &str,
        ids: &[&str],
        flags: &[PimFlag],
        op: PimFlagOp,
    ) -> Result<PimFlagged> {
        let label = self.resolve(io, mailbox).await?;
        let (found, errors) = self.labelled(io, &label, ids).await?;

        let (add, remove) = labels(flags, op);
        if add.is_empty() && remove.is_empty() {
            let count = found.len();
            return Ok(PimFlagged { count, errors });
        }

        let done = self.modify(io, (found, errors), &add, &remove).await?;
        let (count, errors) = (done.count, done.errors);
        Ok(PimFlagged { count, errors })
    }
}

impl<V: NetIo + Yields<PimSecretGet> + TimeIo> PimMessageCopy<V> for GmailPimBackend {
    /// Adds the label `to` on the messages of `ids` carrying the label
    /// `from`, both resolved as listed, Gmail labelling a message rather
    /// than copying it.
    async fn message_copy(
        &mut self,
        io: Io<V>,
        from: &str,
        to: &str,
        ids: &[&str],
    ) -> Result<PimMessagesDone> {
        let from = self.resolve(io, from).await?;
        let to = self.resolve(io, to).await?;
        let found = self.labelled(io, &from, ids).await?;
        self.modify(io, found, &[to], &[]).await
    }
}

impl<V: NetIo + Yields<PimSecretGet> + TimeIo> PimMessageMove<V> for GmailPimBackend {
    /// Swaps the label `from` for `to` on the messages of `ids` carrying
    /// it, both resolved as listed; a move onto the same label changes
    /// nothing.
    async fn message_move(
        &mut self,
        io: Io<V>,
        from: &str,
        to: &str,
        ids: &[&str],
    ) -> Result<PimMessagesDone> {
        let from = self.resolve(io, from).await?;
        let to = self.resolve(io, to).await?;
        let (found, errors) = self.labelled(io, &from, ids).await?;
        if from == to {
            let count = found.len();
            return Ok(PimMessagesDone { count, errors });
        }

        self.modify(io, (found, errors), &[to], &[from]).await
    }
}

impl<V: NetIo + Yields<PimSecretGet> + TimeIo> PimMessageTrash<V> for GmailPimBackend {
    /// The `TRASH` label, when listed.
    async fn mailbox_trash(&mut self, io: Io<V>) -> Result<Option<String>> {
        let labels = self.labels(io).await?.into_iter();
        let mut trash = labels.filter(|label| role(&label.id) == Some(PimMailboxRole::Trash));
        Ok(trash.next().map(|label| label.id))
    }

    /// The label resolved as listed.
    async fn mailbox_resolve(&mut self, io: Io<V>, mailbox: &str) -> Result<String> {
        self.resolve(io, mailbox).await
    }

    /// Deletes for good (batched `messages.delete`) the messages of `ids`
    /// carrying the label.
    async fn message_expunge(
        &mut self,
        io: Io<V>,
        mailbox: &str,
        ids: &[&str],
    ) -> Result<PimMessagesDeleted> {
        let found = self.labelled(io, mailbox, ids).await?;
        let session = self.session(io).await?;
        let requests = found
            .0
            .iter()
            .enumerate()
            .map(|(index, id)| GmailBatchRequest::message_delete(index, &session.user_id, id));
        let requests = requests.collect::<core::result::Result<Vec<_>, _>>();
        let requests = requests.map_err(failed)?;
        let done = self.write(io, found, &requests).await?;

        Ok(PimMessagesDeleted {
            deletion: PimDeletion::Removed,
            count: done.count,
            errors: done.errors,
        })
    }
}

impl GmailPimBackend {
    /// The vacation settings (`settings.getVacation`).
    async fn vacation<V: NetIo + Yields<PimSecretGet>>(
        &mut self,
        io: Io<V>,
    ) -> Result<GmailVacationSettings> {
        let session = self.session(io).await?;
        let get = async |http, auth: &_, user: &_| gmail_vacation_get(http, auth, user).await;
        session.run(io, get).await.map_err(failed)
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimVacationGet<V> for GmailPimBackend {
    /// The auto-reply, its window read from epoch milliseconds into UTC.
    async fn vacation_get(&mut self, io: Io<V>) -> Result<PimVacation> {
        let settings = self.vacation(io).await?;
        let date = |value: String| {
            let millis = value.parse().ok().and_then(DateTime::from_timestamp_millis);
            millis.map(pim_vacation_date).unwrap_or(value)
        };
        Ok(PimVacation {
            enabled: settings.enable_auto_reply,
            start: settings.start_time.map(date),
            end: settings.end_time.map(date),
            subject: settings.response_subject,
            text: settings.response_body_plain_text,
            html: settings.response_body_html,
        })
    }
}

impl<V: NetIo + Yields<PimSecretGet>> PimVacationSet<V> for GmailPimBackend {
    /// Changes what `patch` names in the settings read first, as
    /// `settings.updateVacation` replaces them whole, then reads the
    /// auto-reply again.
    async fn vacation_set(&mut self, io: Io<V>, patch: PimVacationPatch) -> Result<PimVacation> {
        let mut settings = self.vacation(io).await?;
        let millis = |date: DateTime<Utc>| date.timestamp_millis().to_string();
        if let Some(enabled) = patch.enabled {
            settings.enable_auto_reply = enabled;
        }
        if let Some(start) = patch.start {
            settings.start_time = start.map(millis);
        }
        if let Some(end) = patch.end {
            settings.end_time = end.map(millis);
        }
        if let Some(subject) = patch.subject {
            settings.response_subject = subject;
        }
        if let Some(text) = patch.text {
            settings.response_body_plain_text = text;
        }
        if let Some(html) = patch.html {
            settings.response_body_html = html;
        }

        let session = self.session(io).await?;
        let update = async |http, auth: &_, user: &_| {
            gmail_vacation_update(http, auth, user, settings).await
        };
        session.run(io, update).await.map_err(failed)?;
        self.vacation_get(io).await
    }
}

/// The mailbox of a label.
fn mailbox(label: GmailLabel) -> PimMailbox {
    PimMailbox {
        role: role(&label.id),
        id: label.id,
        name: label.name,
        total: label.messages_total,
        unread: label.messages_unread,
    }
}

/// The role of a system label; none is the archive, archiving being the
/// loss of `INBOX`.
fn role(id: &str) -> Option<PimMailboxRole> {
    match id {
        "INBOX" => Some(PimMailboxRole::Inbox),
        SENT => Some(PimMailboxRole::Sent),
        DRAFT => Some(PimMailboxRole::Drafts),
        "TRASH" => Some(PimMailboxRole::Trash),
        SPAM => Some(PimMailboxRole::Junk),
        STARRED => Some(PimMailboxRole::Flagged),
        IMPORTANT => Some(PimMailboxRole::Important),
        _ => None,
    }
}

/// The flags of a message's system labels.
fn flags(labels: &[String]) -> Vec<PimFlag> {
    let has = |label: &str| labels.iter().any(|id| id == label);
    let marks = [
        (!has(UNREAD), PimFlagIana::Seen),
        (has(STARRED), PimFlagIana::Flagged),
        (has(IMPORTANT), PimFlagIana::Important),
        (has(DRAFT), PimFlagIana::Draft),
        (has(SPAM), PimFlagIana::Junk),
    ];
    let flags = marks.into_iter().filter(|mark| mark.0);
    pim_flags(flags.map(|mark| PimFlag::from_iana(mark.1)))
}

/// The envelope of a metadata message: its headers as Gmail gives them,
/// its flags from its system labels.
fn envelope(message: GmailMessage) -> PimEnvelope {
    let flags = flags(&message.label_ids);
    let header = |name| message.payload.as_ref().and_then(|p| p.header(name));
    let addresses = |name| {
        let list = parse_addresses(header(name).unwrap_or_default().as_bytes());
        let mailboxes = list.mailboxes().filter_map(|mailbox| {
            let email = mailbox.address.clone().filter(|email| !email.is_empty())?;
            let name = mailbox.name.clone();
            Some(PimAddress { name, email })
        });
        Vec::from_iter(mailboxes)
    };

    PimEnvelope {
        message_id: header("Message-ID").and_then(pim_message_id),
        in_reply_to: pim_message_ids(header("In-Reply-To").unwrap_or_default()),
        flags,
        subject: header("Subject").map(String::from),
        from: addresses("From"),
        to: addresses("To"),
        date: header("Date").and_then(pim_date),
        size: message.size_estimate,
        has_attachment: None,
        id: message.id,
    }
}

/// The labels to add and to remove for a flag write: `\Seen` the absence
/// of `UNREAD`, `\Flagged` `STARRED`, `$Important` `IMPORTANT`, `\Draft`
/// `DRAFT`, `$Junk` `SPAM`, a custom keyword the label of its id, other
/// keywords dropped. A set names each of `UNREAD`, `STARRED`, `IMPORTANT`
/// and `SPAM`, adds the custom ones and drops `DRAFT`, which Gmail
/// refuses from a client.
fn labels(flags: &[PimFlag], op: PimFlagOp) -> (Vec<String>, Vec<String>) {
    let (mut add, mut remove) = (Vec::new(), Vec::new());
    let system = [
        (PimFlagIana::Seen, UNREAD, true),
        (PimFlagIana::Flagged, STARRED, false),
        (PimFlagIana::Important, IMPORTANT, false),
        (PimFlagIana::Junk, SPAM, false),
    ];

    if op == PimFlagOp::Set {
        for (iana, label, inverted) in system {
            let wanted = flags.iter().any(|flag| flag.iana == Some(iana));
            if wanted ^ inverted {
                &mut add
            } else {
                &mut remove
            }
            .push(label.to_string());
        }
        let custom = flags.iter().filter(|flag| flag.iana.is_none());
        add.extend(custom.map(|flag| flag.raw.clone()));
        return (add, remove);
    }

    for flag in flags {
        let found = system.iter().find(|(iana, ..)| flag.iana == Some(*iana));
        let (label, inverted) = match (flag.iana, found) {
            (_, Some((_, label, inverted))) => (*label, *inverted),
            (Some(PimFlagIana::Draft), None) => (DRAFT, false),
            (Some(_), None) => continue,
            (None, None) => (flag.raw.as_str(), false),
        };
        let removed = inverted ^ (op == PimFlagOp::Remove);
        if removed { &mut remove } else { &mut add }.push(label.to_string());
    }
    (add, remove)
}

/// The item error of a message a batched call failed on: Gmail's
/// refusal, coded as [`failed`] codes it, else not found for an unknown
/// id, its status and reasons as sources; an answer that does not parse;
/// no answer at all.
fn unanswered(err: GmailBatchResponseError) -> PimError {
    match err {
        GmailBatchResponseError::Api(api) => PimError {
            code: refusal(&api)
                .or_else(|| unknown(&api).then_some(PimErrorCode::MessageNotFound))
                .unwrap_or(PimErrorCode::Backend),
            text: format!(
                "Gmail refused the message: {}",
                pim_text_sanitize(&api.message)
            ),
            sources: iter::once(format!("HTTP {}", api.status))
                .chain(api.reasons.iter().map(|reason| pim_text_sanitize(reason)))
                .collect(),
            origin: None,
        },
        GmailBatchResponseError::ParseResponse(_) => {
            let text = "Cannot parse the Gmail message";
            backend(err).wrap(PimErrorCode::MessageUnreadable, text)
        }
        GmailBatchResponseError::Missing => backend(err),
    }
}

/// The code of what Gmail refused: a rate limit (429, or a 403 naming
/// one) or the daily quota `rate-limited`, another 403
/// `permission-denied`; the unauthenticated daily limit aside, which a
/// missing token meets.
fn refusal(err: &GmailApiError) -> Option<PimErrorCode> {
    let text = err.message.chars().filter(|c| c.is_alphanumeric());
    let text = String::from_iter(text.flat_map(char::to_lowercase));
    let named = text.contains("dailylimit") || text.contains("perday");
    let daily =
        err.has_reason("dailyLimitExceeded") || (named && !text.contains("unauthenticated"));

    match err.status {
        _ if err.is_rate_limited() || daily => Some(PimErrorCode::RateLimited),
        403 => Some(PimErrorCode::PermissionDenied),
        _ => None,
    }
}

/// Whether Gmail knows no message of the id it refused: 404, or 400
/// `Invalid id value`.
fn unknown(err: &GmailApiError) -> bool {
    err.status == 404 || (err.status == 400 && err.message == "Invalid id value")
}

/// A request that failed, coded by Gmail's refusal, else `backend`, its
/// causes kept.
fn failed(err: GmailSendError) -> PimError {
    let code = err.api().and_then(refusal);
    PimError::caused(code.unwrap_or(PimErrorCode::Backend), &err as &dyn Error)
}

/// A failure the server gave no reason for, under `backend`.
fn backend(text: impl ToString) -> PimError {
    PimError::new(PimErrorCode::Backend, text)
}

/// The `q` of a search filter, the Gmail search box syntax.
fn gmail_q(filter: &PimSearchFilter) -> Result<String> {
    q(filter, false)
}

/// The `q` of `filter` or of its negation, expanded through De Morgan so
/// a `-` only prefixes a leaf. A prefix, a pattern holding no word, and a
/// flag with no operator are refused.
fn q(filter: &PimSearchFilter, negated: bool) -> Result<String> {
    use PimSearchFilter as Q;

    let not = if negated { "-" } else { "" };
    let q = match filter {
        Q::And(left, right) if negated => any_of(&q(left, true)?, &q(right, true)?),
        Q::And(left, right) => format!("{} {}", q(left, false)?, q(right, false)?),
        Q::Or(left, right) if negated => format!("{} {}", q(left, true)?, q(right, true)?),
        Q::Or(left, right) => any_of(&q(left, false)?, &q(right, false)?),
        Q::Not(inner) => q(inner, !negated)?,
        Q::Date(date) => {
            let (since, end) = (since_q(*date), day_start(next_day(*date)));
            match negated {
                true => format!("{{-after:{since} -before:{end}}}"),
                false => format!("after:{since} before:{end}"),
            }
        }
        Q::AfterDate(date) => format!("{not}after:{}", since_q(next_day(*date))),
        Q::BeforeDate(date) => format!("{not}before:{}", day_start(*date)),
        Q::AfterInstant(instant) => format!("{not}after:{}", instant.timestamp()),
        Q::BeforeInstant(instant) => format!("{not}before:{}", instant.timestamp()),
        Q::From(pattern) => format!("{not}from:{}", text_q(filter, pattern)?),
        Q::To(pattern) => format!("{not}to:{}", text_q(filter, pattern)?),
        Q::Cc(pattern) => format!("{not}cc:{}", text_q(filter, pattern)?),
        Q::Bcc(pattern) => format!("{not}bcc:{}", text_q(filter, pattern)?),
        Q::Address(pattern) => {
            let value = text_q(filter, pattern)?;
            match negated {
                true => format!("-from:{value} -to:{value} -cc:{value} -bcc:{value}"),
                false => format!("{{from:{value} to:{value} cc:{value} bcc:{value}}}"),
            }
        }
        Q::Subject(pattern) => format!("{not}subject:{}", text_q(filter, pattern)?),
        Q::Body(pattern) | Q::Text(pattern) => format!("{not}{}", text_q(filter, pattern)?),
        Q::Flag(flag) => format!("{not}{}", flag_q(filter, flag)?),
        Q::Attachment => format!("{not}has:attachment"),
        Q::MessageId(id) => format!("{not}rfc822msgid:{}", value_q(filter, id)?),
    };
    Ok(q)
}

/// The brace group matching `left` or `right`, a side of several terms
/// in parentheses, Gmail reading each term inside braces as an
/// alternative.
fn any_of(left: &str, right: &str) -> String {
    format!("{{{} {}}}", group(left), group(right))
}

/// `q` in parentheses when it is a conjunction, a blank outside any
/// quote, brace or parenthesis separating two of its terms.
fn group(q: &str) -> String {
    let mut depth = 0usize;
    let mut quoted = false;

    let conjunction = q.chars().any(|c| {
        match c {
            '"' => quoted = !quoted,
            '{' | '(' if !quoted => depth += 1,
            '}' | ')' if !quoted => depth = depth.saturating_sub(1),
            c if c.is_whitespace() => return !quoted && depth == 0,
            _ => (),
        }
        false
    });

    match conjunction {
        true => format!("({q})"),
        false => q.to_string(),
    }
}

/// The text of `clause` as a `q` value, a phrase quoted; a prefix refused,
/// Gmail matching whole words with no wildcard.
fn text_q(clause: &PimSearchFilter, text: &PimSearchText) -> Result<String> {
    if text.prefix {
        let reason = "Gmail search matches whole words and has no prefix search";
        return Err(pim_search_unsupported(clause, reason));
    }

    value_q(clause, &text.text)
}

/// The pattern of `clause` as a `q` value matching it literally, refused
/// when left with no word. Gmail reads `OR`, `AND`, braces and
/// parentheses even quoted, with no escape: those marks become blanks, a
/// bare `OR` or `AND` is lowercased, and the rest is quoted so no `-` or
/// `:` is an operator.
fn value_q(clause: &PimSearchFilter, pattern: &str) -> Result<String> {
    let words = pattern
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '{' | '}' | '(' | ')'))
        .filter(|word| !word.is_empty());
    let words = Vec::from_iter(words.map(|word| match word {
        "OR" | "AND" => word.to_lowercase(),
        word => word.to_string(),
    }));

    if words.is_empty() {
        let reason = "Gmail search matches words, and it holds none";
        return Err(pim_search_unsupported(clause, reason));
    }

    let bare = |c: char| c.is_alphanumeric() || matches!(c, '@' | '.' | '_' | '+');
    match words.as_slice() {
        [word] if word.chars().all(bare) => Ok(word.clone()),
        words => Ok(format!("\"{}\"", words.join(" "))),
    }
}

/// The first second of `day` in UTC, as Unix seconds: Gmail reads a bare
/// `yyyy/mm/dd` as midnight PST but seconds as an exact instant.
fn day_start(day: NaiveDate) -> i64 {
    day.and_time(NaiveTime::MIN).and_utc().timestamp()
}

/// The `after:` value keeping the mail from the start of `day` on, one
/// second before, whether Gmail compares `after:` strictly or not.
fn since_q(day: NaiveDate) -> i64 {
    day_start(day) - 1
}

/// The day after `day`.
fn next_day(day: NaiveDate) -> NaiveDate {
    day + Days::new(1)
}

/// The operator of a flag, as the system labels pair them; `\Answered`
/// and the keywords refused.
fn flag_q(clause: &PimSearchFilter, flag: &PimFlag) -> Result<&'static str> {
    match flag.iana {
        Some(PimFlagIana::Seen) => Ok("is:read"),
        Some(PimFlagIana::Flagged) => Ok("is:starred"),
        Some(PimFlagIana::Draft) => Ok("is:draft"),
        Some(PimFlagIana::Important) => Ok("is:important"),
        Some(PimFlagIana::Junk) => Ok("in:spam"),
        _ => {
            let reason = "Gmail search offers no operator for this flag";
            Err(pim_search_unsupported(clause, reason))
        }
    }
}

#[cfg(test)]
mod tests {
    use core::{future::Future, pin::pin};

    use alloc::{boxed::Box, collections::VecDeque, string::String, vec, vec::Vec};

    use chrono::NaiveDate;
    use io_free::{
        buffer::{Handle, ReadBuffer},
        io::Io,
        pump::{Pump, PumpState},
        vocab,
    };
    use io_net::{NetAnswer, NetOutput, NetYield};
    use io_pim::{
        mail::{
            flag::{PimFlag, PimFlagIana, PimFlagOp},
            search::{PimSearchFilter, PimSearchText},
            vacation::PimVacationGet,
        },
        secret::{PimSecretGet, PimSecretKey},
    };
    use secrecy::SecretString;
    use serde_json::json;

    use crate::{
        pim::*,
        v1::{batch::GmailBatchResponseError, client::GmailSession, send::GmailApiError},
    };

    vocab! {
        Hand, HandYield, HandOutput {
            Net(group io_net::net_group),
            SecretGet(PimSecretGet),
        }
    }

    const IO: Io<Hand> = Io::new();

    /// Runs `coroutine` over [`Hand`], each connect answered `Handle(0)`,
    /// each read the next of `reads`, each token asked `t`: its output and
    /// what it wrote, with a line in angle brackets for each token asked.
    fn hand<F: Future>(reads: &[Vec<u8>], coroutine: F) -> (F::Output, String) {
        let coroutine = pin!(coroutine);
        let mut buffer = ReadBuffer::new(1024, 64 * 1024);
        let mut pump = Pump::<Hand, _, _>::new(coroutine, &mut buffer);
        let mut reads = VecDeque::from_iter(reads.iter());
        let mut written = Vec::new();

        let output = loop {
            let (request, mut answer) = match pump.resume() {
                PumpState::Yielded { request, answer } => (request, answer),
                PumpState::Complete(output) => break output,
            };

            match request {
                HandYield::Net(NetYield::Connect(_)) => {
                    answer.reply(HandOutput::Net(NetOutput::Connect(Ok(Handle(0)))));
                }
                HandYield::Net(NetYield::Write(params)) => {
                    written.extend_from_slice(&params.bytes);
                    answer.reply(HandOutput::Net(NetOutput::Write(Ok(()))));
                }
                HandYield::Net(NetYield::Read(params)) => {
                    let chunk = reads.pop_front().map(Vec::as_slice).unwrap_or_default();
                    let spare = answer.spare(params.handle).expect("read buffer full");
                    spare[..chunk.len()].copy_from_slice(chunk);
                    answer.filled(params.handle, chunk.len());
                }
                HandYield::Net(NetYield::Close(_)) => {
                    answer.reply(HandOutput::Net(NetOutput::Close(Ok(()))));
                }
                HandYield::SecretGet(PimSecretKey(key)) => {
                    written.extend_from_slice(format!("<get {key}>\r\n").as_bytes());
                    answer.reply(HandOutput::SecretGet(Ok(SecretString::from("t"))));
                }
                _ => panic!("a binding asks no other request"),
            }
        };

        assert!(reads.is_empty(), "{} reads never asked", reads.len());
        (output, String::from_utf8(written).unwrap())
    }

    /// An HTTP response of `status` carrying `body`.
    fn http(status: &str, body: &str) -> Vec<u8> {
        let len = body.len();
        format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\n\r\n{body}").into_bytes()
    }

    /// A backend over a kept session.
    fn backend() -> GmailPimBackend {
        let mut session = GmailSession::new(SecretString::from("Bearer t"));
        session.layer.probe = false;
        let config = GmailPimConfig {
            token: PimSecretKey(0),
            user_id: String::from("me"),
            alpn: Vec::new(),
        };
        GmailPimBackend {
            config,
            session: Some(session),
            sent: None,
        }
    }

    fn api(status: u16, message: &str, reason: &str) -> GmailApiError {
        let body = json!({
            "error": {
                "code": status,
                "message": message,
                "errors": [{ "reason": reason }],
            },
        });
        GmailApiError::parse(status, body.to_string().as_bytes())
    }

    /// A session opens on the token as a bearer credential, the owner and
    /// the ALPN of the account, the token asked of the host, no request
    /// sent, and is kept after.
    #[test]
    fn a_session_opens_on_the_bearer_token_and_is_kept() {
        use secrecy::ExposeSecret;

        let mut gmail = backend();
        gmail.session = None;
        gmail.config.user_id = String::from("a@x.org");
        gmail.config.alpn = vec![String::from("http/1.1")];

        let (session, written) = hand(&[], gmail.session(IO));
        let session = session.unwrap();
        assert_eq!("Bearer t", session.http_auth.expose_secret());
        assert_eq!("a@x.org", session.user_id);
        assert_eq!(vec![String::from("http/1.1")], session.layer.alpn);
        assert_eq!("<get 0>\r\n", written);

        gmail.session.as_mut().unwrap().user_id = String::from("kept");
        let (session, written) = hand(&[], gmail.session(IO));
        assert_eq!("kept", session.unwrap().user_id);
        assert!(written.is_empty());
    }

    /// The window reads epoch milliseconds into UTC, any other value kept
    /// as Gmail wrote it.
    #[test]
    fn vacation_dates_read_from_epoch_millis_or_are_kept_raw() {
        let settings = json!({
            "enableAutoReply": true,
            "responseSubject": "Away",
            "startTime": "1795478400000",
            "endTime": "soon",
        });
        let response = http("200 OK", &settings.to_string());
        let mut backend = backend();
        let (got, written) = hand(&[response], backend.vacation_get(IO));
        assert!(written.starts_with("GET /gmail/v1/users/me/settings/vacation "));
        let Ok(got) = got else {
            panic!("the vacation was not read");
        };
        assert!(got.enabled);
        assert_eq!(Some("2026-11-24T00:00:00Z"), got.start.as_deref());
        assert_eq!(Some("soon"), got.end.as_deref());
        assert_eq!(Some("Away"), got.subject.as_deref());
    }

    #[test]
    fn a_refused_request_is_coded_by_gmail_refusal() {
        let code = |status: &str, message: &str, reason: &str| {
            let body = json!({ "error": { "message": message, "errors": [{ "reason": reason }] } });
            let mut backend = backend();
            let response = http(status, &body.to_string());
            match hand(&[response], backend.vacation_get(IO)).0 {
                Ok(_) => panic!("expected a refusal"),
                Err(err) => err.code.name(),
            }
        };
        assert_eq!(
            "permission-denied",
            code("403 Forbidden", "Nope", "forbidden")
        );
        let limited = code("403 Forbidden", "Slow down", "userRateLimitExceeded");
        assert_eq!("rate-limited", limited);
        assert_eq!("backend", code("400 Bad Request", "Bad", "invalid"));
    }

    /// A daily limit is a rate limit by reason or by text, except the
    /// unauthenticated one a missing token meets.
    #[test]
    fn a_refusal_codes_rate_limits_daily_limits_and_403() {
        let code = |err: GmailApiError| refusal(&err).map(PimErrorCode::name);
        let limited = Some("rate-limited");

        assert_eq!(limited, code(api(429, "Slow", "x")));
        assert_eq!(limited, code(api(403, "Slow", "rateLimitExceeded")));
        assert_eq!(limited, code(api(400, "x", "dailyLimitExceeded")));
        assert_eq!(limited, code(api(403, "Daily Limit Exceeded", "x")));
        assert_eq!(limited, code(api(403, "Quota exceeded per day", "x")));
        let unauthenticated = api(403, "Daily Limit for Unauthenticated Use Exceeded", "x");
        assert_eq!(Some("permission-denied"), code(unauthenticated));
        assert_eq!(None, code(api(500, "Boom", "backendError")));
    }

    #[test]
    fn a_batched_call_failed_is_an_item_error_coded_by_its_refusal() {
        let code = |status, message: &str| {
            let err = unanswered(GmailBatchResponseError::Api(api(status, message, "r\u{7}")));
            (err.code.name(), err.text, err.sources)
        };
        let missing = (
            "message-not-found",
            String::from("Gmail refused the message: Not \u{fffd}found"),
            vec![String::from("HTTP 404"), String::from("r\u{fffd}")],
        );
        assert_eq!(missing, code(404, "Not \u{1b}found"));
        assert_eq!("message-not-found", code(400, "Invalid id value").0);
        assert_eq!("backend", code(400, "Invalid id").0);
        assert_eq!("permission-denied", code(403, "No").0);

        let err = unanswered(GmailBatchResponseError::Missing);
        let text = "Gmail batch answer holds no response for this call";
        assert_eq!(("backend", String::from(text)), (err.code.name(), err.text));
    }

    #[test]
    fn system_labels_are_roles_and_flags() {
        assert_eq!(Some(PimMailboxRole::Inbox), role("INBOX"));
        assert_eq!(Some(PimMailboxRole::Junk), role("SPAM"));
        assert_eq!(Some(PimMailboxRole::Flagged), role("STARRED"));
        assert_eq!(Some(PimMailboxRole::Important), role("IMPORTANT"));
        assert_eq!(None, role("CATEGORY_SOCIAL"));
        assert_eq!(None, role("Label_1"));

        let raw = |labels: &[&str]| {
            let labels = Vec::from_iter(labels.iter().map(|label| String::from(*label)));
            Vec::from_iter(flags(&labels).into_iter().map(|flag| flag.raw))
        };
        assert_eq!(vec!["\\Seen"], raw(&["INBOX", "Label_1"]));
        let all = raw(&["UNREAD", "STARRED", "IMPORTANT", "DRAFT", "SPAM"]);
        assert_eq!(vec!["\\Flagged", "\\Draft", "$Junk", "$Important"], all);
    }

    fn patch(flags: &[&str], op: PimFlagOp) -> (Vec<String>, Vec<String>) {
        let flags = Vec::from_iter(flags.iter().map(|flag| PimFlag::from_raw(*flag)));
        labels(&flags, op)
    }

    fn names(labels: &[&str]) -> Vec<String> {
        Vec::from_iter(labels.iter().map(|label| String::from(*label)))
    }

    #[test]
    fn a_flag_write_adds_and_removes_system_labels_seen_inverted() {
        let added = patch(
            &["\\Seen", "\\Flagged", "Work", "\\Answered"],
            PimFlagOp::Add,
        );
        assert_eq!((names(&["STARRED", "Work"]), names(&["UNREAD"])), added);
        let removed = patch(&["\\Seen", "$Junk"], PimFlagOp::Remove);
        assert_eq!((names(&["UNREAD"]), names(&["SPAM"])), removed);

        let set = patch(&["\\Flagged", "\\Draft", "Work"], PimFlagOp::Set);
        let add = names(&["UNREAD", "STARRED", "Work"]);
        assert_eq!((add, names(&["IMPORTANT", "SPAM"])), set);
    }

    /// v3 bug kept: `\Draft` maps to `DRAFT` on add and remove although
    /// Gmail refuses it from a client.
    #[test]
    fn a_draft_flag_added_or_removed_names_the_draft_label() {
        let added = patch(&["\\Draft"], PimFlagOp::Add);
        assert_eq!((names(&["DRAFT"]), names(&[])), added);
        let removed = patch(&["\\Draft"], PimFlagOp::Remove);
        assert_eq!((names(&[]), names(&["DRAFT"])), removed);
    }

    fn text(text: &str) -> PimSearchText {
        PimSearchText {
            text: String::from(text),
            phrase: false,
            prefix: false,
        }
    }

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 24).unwrap()
    }

    /// A `-` only prefixes a leaf, De Morgan expanding the rest; a day
    /// reads as UTC seconds.
    #[test]
    fn a_search_lowers_to_q_negations_on_leaves_only() {
        use PimSearchFilter as Q;

        let q = |filter: &Q| gmail_q(filter).unwrap();
        let from = || Box::new(Q::From(text("bob")));
        let subject = || Box::new(Q::Subject(text("hi there")));

        assert_eq!(
            "from:bob subject:\"hi there\"",
            q(&Q::And(from(), subject()))
        );
        let neither = Q::Not(Box::new(Q::Or(from(), subject())));
        assert_eq!("-from:bob -subject:\"hi there\"", q(&neither));
        let both = Q::Not(Box::new(Q::And(from(), Box::new(Q::Attachment))));
        assert_eq!("{-from:bob -has:attachment}", q(&both));
        let either = Q::Or(Box::new(Q::And(from(), subject())), Box::new(Q::Attachment));
        assert_eq!(
            "{(from:bob subject:\"hi there\") has:attachment}",
            q(&either)
        );

        assert_eq!("after:1795478399 before:1795564800", q(&Q::Date(day())));
        let not_on = Q::Not(Box::new(Q::Date(day())));
        assert_eq!("{-after:1795478399 -before:1795564800}", q(&not_on));
        assert_eq!("after:1795564799", q(&Q::AfterDate(day())));
        assert_eq!(
            "-before:1795478400",
            q(&Q::Not(Box::new(Q::BeforeDate(day()))))
        );

        let address = Q::Address(text("bob@x"));
        assert_eq!("{from:bob@x to:bob@x cc:bob@x bcc:bob@x}", q(&address));
        let junk = Q::Flag(PimFlag::from_iana(PimFlagIana::Junk));
        assert_eq!("in:spam", q(&junk));
        let mid = Q::MessageId(String::from("a-b@x"));
        assert_eq!("rfc822msgid:\"a-b@x\"", q(&mid));
        let operators = Q::Body(text("cats OR (dogs)"));
        assert_eq!("\"cats or dogs\"", q(&operators));
    }

    #[test]
    fn a_prefix_a_wordless_pattern_and_an_unpaired_flag_are_refused() {
        use PimSearchFilter as Q;

        let refused = |filter: &Q| match gmail_q(filter) {
            Ok(q) => panic!("expected a refusal, got {q}"),
            Err(err) => (err.code.name(), err.text),
        };
        let prefix = PimSearchText {
            prefix: true,
            ..text("bo")
        };
        let (code, text_) = refused(&Q::From(prefix));
        assert_eq!("search-unsupported", code);
        assert!(text_.ends_with("Gmail search matches whole words and has no prefix search"));
        let (_, text_) = refused(&Q::Subject(text("(){}")));
        assert!(text_.ends_with("Gmail search matches words, and it holds none"));
        let answered = Q::Flag(PimFlag::from_iana(PimFlagIana::Answered));
        let (_, text_) = refused(&answered);
        assert!(text_.ends_with("Gmail search offers no operator for this flag"));
    }

    /// v3 bug kept: the day after the last of the calendar panics.
    #[test]
    #[should_panic]
    fn a_date_on_the_last_day_of_the_calendar_panics() {
        let _ = gmail_q(&PimSearchFilter::Date(NaiveDate::MAX));
    }

    #[test]
    fn an_envelope_reads_the_headers_gmail_gives_and_the_labels() {
        let message = json!({
            "id": "m1",
            "labelIds": ["INBOX", "STARRED", "UNREAD"],
            "sizeEstimate": 42,
            "payload": {
                "headers": [
                    { "name": "message-id", "value": "<a@x>" },
                    { "name": "In-Reply-To", "value": "<b@x> <c@x>" },
                    { "name": "Subject", "value": "Hi" },
                    { "name": "From", "value": "Bob <bob@x>, <>" },
                    { "name": "Date", "value": "Tue, 24 Nov 2026 12:00:00 +0200" },
                ],
            },
        });
        let envelope = envelope(serde_json::from_value(message).unwrap());
        assert_eq!("m1", envelope.id);
        assert_eq!(Some("a@x"), envelope.message_id.as_deref());
        assert_eq!(vec!["b@x", "c@x"], envelope.in_reply_to);
        let flags = Vec::from_iter(envelope.flags.iter().map(|flag| flag.raw.as_str()));
        assert_eq!(vec!["\\Flagged"], flags);
        assert_eq!(1, envelope.from.len());
        assert_eq!(Some("Bob"), envelope.from[0].name.as_deref());
        assert!(envelope.to.is_empty() && envelope.has_attachment.is_none());
        let date = envelope.date.unwrap().to_rfc3339();
        assert_eq!("2026-11-24T12:00:00+02:00", date);
    }
}
