//! # PIM
//!
//! Gmail as a backend of io-pim's contract: [`GmailPimBackend`] lists the
//! labels as mailboxes and the envelopes of one, sends a message and adds
//! one to a label, over the session it keeps between calls, its token
//! resolved through io-pim's secret when the session opens.

use core::{error::Error, iter, time::Duration};

use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use chrono::{DateTime, FixedOffset};
use io_free::{io::Io, vocab::Yields};
use io_net::NetIo;
use io_pim::{
    error::{PimError, PimErrorCode, Result},
    mail::{
        envelope::{PimAddress, PimEnvelope, PimEnvelopeList, PimEnvelopes},
        flag::{PimFlag, PimFlagIana, pim_flags},
        header::pim_message_id,
        mailbox::{
            PimMailbox, PimMailboxCreate, PimMailboxDelete, PimMailboxList, PimMailboxRename,
            PimMailboxRole, PimMailboxes, pim_mailbox_level,
        },
        message::{PimMessageAdd, PimSubmit},
    },
    secret::PimSecret,
};
use io_process::ProcessExec;
use io_time::{TimeAsk, TimeIo};
use mime::{
    header::marker::IN_REPLY_TO,
    tree::{cst::MimeCst, field::address::parse_addresses, parse::MimeParseOptions},
};
use secrecy::{ExposeSecret, SecretString};

use crate::v1::{
    batch::{GmailBatchRequest, GmailBatchResponseError, gmail_batch},
    client::GmailSession,
    rest::{
        labels::{
            GmailLabel, create::gmail_label_create, delete::gmail_label_delete,
            get::gmail_label_get, list::gmail_label_list, patch::gmail_label_patch,
        },
        messages::{
            GmailInternalDateSource, GmailMessage, GmailMessageFormat, encode_raw,
            insert::gmail_message_insert,
            list::{GmailMessageListParams, gmail_message_list},
            modify::gmail_message_modify,
            send::gmail_message_send,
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

/// The Gmail account: the OAuth 2.0 token, the owner of the mailbox and
/// the protocols an `https` connection offers through ALPN.
pub struct GmailPimConfig {
    /// The bearer token.
    pub token: PimSecret,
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
    /// The kept session, else one built on the token, no request sent.
    pub async fn session<V: Yields<ProcessExec>>(
        &mut self,
        io: Io<V>,
    ) -> Result<&mut GmailSession> {
        if let Some(kept) = self.session.take() {
            return Ok(self.session.insert(kept));
        }

        let token = self.config.token.get(io).await?;
        let auth = format!("Bearer {}", token.expose_secret());
        let mut session = GmailSession::new(SecretString::from(auth));
        session.user_id = self.config.user_id.clone();
        session.layer.alpn = self.config.alpn.clone();
        Ok(self.session.insert(session))
    }

    /// Every label (`labels.list`), in Gmail's order.
    async fn labels<V: NetIo + Yields<ProcessExec>>(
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
    async fn resolve<V: NetIo + Yields<ProcessExec>>(
        &mut self,
        io: Io<V>,
        mailbox: &str,
    ) -> Result<String> {
        let labels = self.labels(io).await?;
        if labels.iter().any(|label| label.id == mailbox) {
            return Ok(mailbox.to_string());
        }

        let ids = |keep: &dyn Fn(&GmailLabel) -> bool| {
            let kept = labels.iter().filter(|label| keep(label));
            Vec::from_iter(kept.map(|label| label.id.clone()))
        };
        let named = ids(&|label| label.name == mailbox);
        let known = PimMailboxRole::known(mailbox);
        let roled = ids(&|label| known.is_some() && role(&label.id) == known);

        match (named.as_slice(), roled.as_slice()) {
            ([id], _) | ([], [id]) => Ok(id.clone()),
            ([], []) => Err(PimError::new(
                PimErrorCode::MailboxNotFound,
                format!("Gmail has no label `{mailbox}`, by id, name or role"),
            )),
            ([], ids) => Err(backend(format!(
                "Several mailboxes carry the `{role}` role ({}): pass the mailbox id, or set \
                `mailbox.alias.{role}` in your configuration",
                ids.join(", "),
                role = known.map_or("", PimMailboxRole::name),
            ))),
            (ids, _) => Err(backend(format!(
                "Several mailboxes are named `{mailbox}` ({}): pass the mailbox id",
                ids.join(", ")
            ))),
        }
    }

    /// The thread of the first `In-Reply-To:` parent of `message` the
    /// account holds, found by `rfc822msgid:`: Gmail threads a message by
    /// its `threadId` alone. A parent a query cannot carry is skipped.
    async fn thread<V: NetIo + Yields<ProcessExec>>(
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

    /// The metadata of `ids` by batched `messages.get`, one answer per id
    /// in order, at most [`BATCH_SIZE`] calls a batch; a throttled or 5xx
    /// call is sent again after the round's longest `Retry-After`, up to
    /// [`BATCH_RETRIES`] times, a call left unanswered `Missing`.
    async fn messages<V: NetIo + Yields<ProcessExec> + TimeIo>(
        &mut self,
        io: Io<V>,
        ids: &[String],
    ) -> Result<Vec<core::result::Result<GmailMessage, GmailBatchResponseError>>> {
        let session = self.session(io).await?;
        let format = GmailMessageFormat::Metadata;
        let requests = ids.iter().enumerate().map(|(index, id)| {
            GmailBatchRequest::message_get(index, &session.user_id, id, format, &[])
        });
        let requests = requests.collect::<core::result::Result<Vec<_>, _>>();
        let requests = requests.map_err(failed)?;
        let mut answers = Vec::from_iter(ids.iter().map(|_| None));
        let mut pending = Vec::from_iter(0..ids.len());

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
                    let worth = |api: &GmailApiError| {
                        api.is_rate_limited() || matches!(api.status, 500 | 502 | 503 | 504)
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
}

impl<V: NetIo + Yields<ProcessExec>> PimMailboxList<V> for GmailPimBackend {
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
                    let err = failed(err);
                    let text = "Cannot count the messages of the label";
                    let mut item = PimError::new(PimErrorCode::MailboxUnreadable, text);
                    item.sources = iter::once(err.text).chain(err.sources).collect();
                    errors.push((Some(label.id.clone()), item));
                    mailboxes.push(mailbox(label));
                }
                Err(err) => return Err(failed(err)),
            }
        }

        Ok(PimMailboxes { mailboxes, errors })
    }
}

impl<V: NetIo + Yields<ProcessExec>> PimMailboxCreate<V> for GmailPimBackend {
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
                let text = format!("Cannot create mailbox `{}`: it exists already", label.name);
                Err(PimError::wrapped(
                    PimErrorCode::MailboxDuplicate,
                    text,
                    &err,
                ))
            }
            Err(err) => Err(failed(err)),
        }
    }
}

impl<V: NetIo + Yields<ProcessExec>> PimMailboxRename<V> for GmailPimBackend {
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

impl<V: NetIo + Yields<ProcessExec>> PimMailboxDelete<V> for GmailPimBackend {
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

impl<V: NetIo + Yields<ProcessExec> + TimeIo> PimEnvelopeList<V> for GmailPimBackend {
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
                q: None,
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
        let answers = self.messages(io, &ids).await?;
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

impl<V: NetIo + Yields<ProcessExec>> PimSubmit<V> for GmailPimBackend {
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

impl<V: NetIo + Yields<ProcessExec>> PimMessageAdd<V> for GmailPimBackend {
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

/// The envelope of a metadata message: its headers as Gmail gives them,
/// its flags from its system labels.
fn envelope(message: GmailMessage) -> PimEnvelope {
    let has = |label: &str| message.label_ids.iter().any(|id| id == label);
    let marks = [
        (!has(UNREAD), PimFlagIana::Seen),
        (has(STARRED), PimFlagIana::Flagged),
        (has(IMPORTANT), PimFlagIana::Important),
        (has(DRAFT), PimFlagIana::Draft),
        (has(SPAM), PimFlagIana::Junk),
    ];
    let flags = marks.into_iter().filter(|mark| mark.0);
    let flags = pim_flags(flags.map(|mark| PimFlag::from_iana(mark.1)));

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
    let in_reply_to = header("In-Reply-To").unwrap_or_default();
    let in_reply_to = match in_reply_to.contains('<') {
        true => Vec::from_iter(in_reply_to.split('<').filter_map(|rest| {
            let (id, _) = rest.split_once('>')?;
            pim_message_id(id)
        })),
        false => Vec::from_iter(in_reply_to.split_whitespace().filter_map(pim_message_id)),
    };

    PimEnvelope {
        message_id: header("Message-ID").and_then(pim_message_id),
        in_reply_to,
        flags,
        subject: header("Subject").map(String::from),
        from: addresses("From"),
        to: addresses("To"),
        date: header("Date").and_then(date),
        size: message.size_estimate,
        has_attachment: None,
        id: message.id,
    }
}

/// An RFC 2822 date, read again without its day of week when chrono
/// refuses it, as many senders get the day wrong.
fn date(raw: &str) -> Option<DateTime<FixedOffset>> {
    let raw = raw.trim();
    let weekless = match raw.split_once(", ") {
        Some((day, rest)) if day.len() == 3 && day.bytes().all(|b| b.is_ascii_alphabetic()) => rest,
        _ => raw,
    };
    let date = DateTime::parse_from_rfc2822(raw);
    date.or_else(|_| DateTime::parse_from_rfc2822(weekless))
        .ok()
}

/// The item error of a message a batched `messages.get` failed on:
/// Gmail's refusal, coded as [`failed`] codes it, its status and reasons
/// as sources; an answer that does not parse; no answer at all.
fn unanswered(err: GmailBatchResponseError) -> PimError {
    match err {
        GmailBatchResponseError::Api(api) => PimError {
            code: refusal(&api).unwrap_or(PimErrorCode::Backend),
            text: format!("Gmail refused the message: {}", sanitize(&api.message)),
            sources: iter::once(format!("HTTP {}", api.status))
                .chain(api.reasons.iter().map(|reason| sanitize(reason)))
                .collect(),
        },
        GmailBatchResponseError::ParseResponse(_) => PimError {
            code: PimErrorCode::MessageUnreadable,
            text: String::from("Cannot parse the Gmail message"),
            sources: vec![err.to_string()],
        },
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

/// A request that failed, coded by Gmail's refusal, else `backend`, its
/// causes kept.
fn failed(err: GmailSendError) -> PimError {
    let code = err.api().and_then(refusal);
    PimError::caused(code.unwrap_or(PimErrorCode::Backend), &err as &dyn Error)
}

/// Text from Gmail with its control and bidi characters replaced by
/// U+FFFD.
fn sanitize(text: &str) -> String {
    let bidi = |c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let safe = text.chars().map(|c| match c.is_control() || bidi(c) {
        true => char::REPLACEMENT_CHARACTER,
        false => c,
    });
    safe.collect()
}

/// A failure the server gave no reason for, under `backend`.
fn backend(text: impl ToString) -> PimError {
    PimError::new(PimErrorCode::Backend, text)
}
