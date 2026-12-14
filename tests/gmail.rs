//! # Gmail live
//!
//! End-to-end Gmail REST API test.
//!
//! Google only accepts an OAuth2 Bearer token, and there are two ways
//! to hand one to this test.
//!
//! A token minted by hand, with read/write/send scopes, acts as you and
//! dies within the hour:
//!
//! ```sh
//! GMAIL_ACCESS_TOKEN="<token>" \
//! cargo test --test gmail -- --include-ignored
//! ```
//!
//! A Workspace service account with domain-wide delegation instead
//! signs its own assertion on behalf of a user of the domain, so the
//! run needs no human. The account owns no mailbox of its own, hence
//! the subject naming the user whose mailbox the test borrows:
//!
//! ```sh
//! GMAIL_SERVICE_ACCOUNT_KEY_FILE=key.json \
//! GMAIL_SERVICE_ACCOUNT_SUBJECT=google@pimalaya.org \
//! cargo test --test gmail -- --include-ignored
//! ```
//!
//! CI passes the key itself rather than a path, as
//! `GMAIL_SERVICE_ACCOUNT_KEY`, since it comes straight out of a secret.
//! The subject defaults to `google@pimalaya.org`, the Pimalaya test user.
//! The delegation must grant the `https://mail.google.com/` scope.
//!
//! `GMAIL_USER_ID` is optional and defaults to `me`.
//!
//! Everything the run creates is named after one `io-gmail-test-<millis>`
//! tag, and [`with_cleanup`] deletes it however the run ends. Messages
//! the run sends land in the borrowed mailbox, since they are sent to
//! the mailbox itself, and are deleted with the rest.
//!
//! The settings are only read, never written, and the Pub/Sub `watch` is
//! left out: a settings write changes the whole mailbox, a watch needs a
//! Pub/Sub topic.

use core::fmt::Debug;

use std::{
    borrow::Cow,
    env, fs,
    panic::{self, AssertUnwindSafe},
    slice,
    sync::Arc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use io_free::{app, run::Run};
use io_gmail::v1::{
    batch::{GmailBatchRequest, gmail_batch},
    client::{GmailRun, GmailSession},
    history_poll::GmailHistoryPollEvent,
    rest::{
        drafts::{GmailDraft, list::GmailDraftListParams},
        history::{GmailHistoryType, list::GmailHistoryListParams},
        labels::{GmailLabel, GmailLabelListVisibility},
        messages::{
            GmailInternalDateSource, GmailMessage, GmailMessageFormat, GmailMessageId,
            GmailMessageListVisibility, GmailMessagePayload, decode_raw, encode_raw,
            import::GmailMessageImportParams, list::GmailMessageListParams,
        },
        threads::list::GmailThreadListParams,
    },
    send::{gmail_api_url, gmail_request, gmail_send},
};
use io_net_std::view::NetView;
use io_oauth::{
    client::{Oauth20Run, Oauth20Session},
    rfc7523::{
        assertion::{Oauth20JwtBearerClaims, Oauth20JwtBearerKey},
        auth_grant::Oauth20JwtBearerGrantRequestParams,
    },
};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

app! {
    net: io_net_std;
    env: io_env_std;
    time: io_time_std;
}

/// The application's configuration: the net view alone, shared with the
/// net module.
struct Config(Arc<NetView>);

impl AsRef<Arc<NetView>> for Config {
    fn as_ref(&self) -> &Arc<NetView> {
        &self.0
    }
}

/// The scope the test needs: full access to the mailbox, the one Gmail
/// scope that covers labels, sending and permanent deletion.
const GMAIL_SCOPE: &str = "https://mail.google.com/";

/// The Pimalaya Workspace user the service account acts as when
/// `GMAIL_SERVICE_ACCOUNT_SUBJECT` names none.
const DEFAULT_SUBJECT: &str = "google@pimalaya.org";

/// The `Date` header of every message the run builds.
const DATE: &str = "Thu, 01 Jan 2026 00:00:00 +0000";

/// [`DATE`] in epoch milliseconds, as Gmail reports an internal date.
const DATE_MILLIS: &str = "1767225600000";

/// The attachment the sent message carries, and its base64 encoding.
const ATTACHMENT: &[u8] = b"io-gmail attachment\n";
const ATTACHMENT_BASE64: &str = "aW8tZ21haWwgYXR0YWNobWVudAo=";

/// How long a socket operation waits for Google: a server gone silent
/// fails the request rather than blocking the run.
const TIMEOUT: Duration = Duration::from_secs(60);

/// A message id no mailbox holds.
const MISSING: &str = "0000000000000000";

/// A catalogue over the std net module, and the session its commands
/// are lent.
struct Live {
    app: App<'static>,
    session: GmailSession,
}

/// Runs every scenario on one client, then cleans up whatever the run
/// left. A message sent to the mailbox itself is delivered back a moment
/// later, and lands as a new message when the run deleted the sent one by
/// then. Nothing signals that delivery, so the cleanup reads the history
/// since the run started a few times, and deletes whatever it added under
/// the run tag.
#[test]
#[ignore = "requires GMAIL_ACCESS_TOKEN or a service account key, and --include-ignored"]
fn gmail() {
    let mut client = connect();
    let tag = format!("io-gmail-test-{}", unix_millis());
    let mut leftovers = Leftovers::default();

    let start_history_id = client
        .app
        .gmail_profile_get(&mut client.session)
        .expect("profile get")
        .history_id
        .expect("profile should expose a history id");

    with_cleanup(
        &mut client,
        &mut leftovers,
        |client, leftovers| {
            let email = profile(client);
            let label_id = labels(client, &tag, leftovers);
            let sent = messages(client, &email, &tag, &label_id, leftovers);
            threads(client, &sent, &label_id, leftovers);
            insert_and_import(client, &email, &tag, &label_id, leftovers);
            history_poll(client, &email, &tag, &label_id, leftovers);
            drafts(client, &email, &tag, leftovers);
            settings(client, &email);
            caller_coroutines(client);
            error_answers(client, &tag);
            label_delete(client, &label_id, leftovers);
        },
        |client, leftovers| {
            for id in &leftovers.drafts {
                if let Err(err) = client.app.gmail_draft_delete(&mut client.session, id) {
                    report_leftover("draft", id, &err);
                }
            }

            for id in &leftovers.messages {
                if let Err(err) = client.app.gmail_message_delete(&mut client.session, id) {
                    report_leftover("message", id, &err);
                }
            }

            for _ in 0..3 {
                thread::sleep(Duration::from_secs(3));

                let history = client
                    .app
                    .gmail_history_list(
                        &mut client.session,
                        &GmailHistoryListParams {
                            start_history_id: &start_history_id,
                            history_types: &[GmailHistoryType::MessageAdded],
                            max_results: Some(500),
                            ..Default::default()
                        },
                    )
                    .expect("history list");

                for added in history.history.iter().flat_map(|r| &r.messages_added) {
                    let id = &added.message.id;

                    if subject(client, id).is_some_and(|s| s.starts_with(&tag))
                        && let Err(err) = client.app.gmail_message_delete(&mut client.session, id)
                    {
                        report_leftover("message", id, &err);
                    }
                }
            }

            if let Some(id) = &leftovers.label
                && let Err(err) = client.app.gmail_label_delete(&mut client.session, id)
            {
                report_leftover("label", id, &err);
            }
        },
    );
}

/// Reads the profile of the borrowed mailbox and returns its address.
fn profile(client: &mut Live) -> String {
    let profile = client
        .app
        .gmail_profile_get(&mut client.session)
        .expect("profile get");
    assert!(
        !profile.email_address.is_empty(),
        "profile should expose an email address"
    );
    assert!(
        profile.history_id.is_some(),
        "profile should expose a history id"
    );

    profile.email_address
}

/// Creates, reads, renames and patches the test label, and returns its
/// id.
fn labels(client: &mut Live, tag: &str, leftovers: &mut Leftovers) -> String {
    let labels = client
        .app
        .gmail_label_list(&mut client.session)
        .expect("labels list");
    assert!(
        labels.labels.iter().any(|label| label.id == "INBOX"),
        "labels list should contain the INBOX system label"
    );

    let label = client
        .app
        .gmail_label_create(
            &mut client.session,
            &GmailLabel {
                name: tag.to_owned(),
                ..Default::default()
            },
        )
        .expect("label create");
    let id = label.id.clone();
    leftovers.label = Some(id.clone());
    assert_eq!(label.name, tag, "created label name mismatch");

    let fetched = client
        .app
        .gmail_label_get(&mut client.session, &id)
        .expect("label get");
    assert_eq!(fetched.id, id, "label get id mismatch");

    let renamed_name = format!("{tag}-renamed");
    let renamed = client
        .app
        .gmail_label_update(
            &mut client.session,
            &GmailLabel {
                id: id.clone(),
                name: renamed_name.clone(),
                ..Default::default()
            },
        )
        .expect("label update");
    assert_eq!(renamed.name, renamed_name, "label rename not reflected");

    let patched = client
        .app
        .gmail_label_patch(
            &mut client.session,
            &GmailLabel {
                id: id.clone(),
                label_list_visibility: Some(GmailLabelListVisibility::LabelHide),
                message_list_visibility: Some(GmailMessageListVisibility::Hide),
                ..Default::default()
            },
        )
        .expect("label patch");
    assert_eq!(
        patched.label_list_visibility,
        Some(GmailLabelListVisibility::LabelHide)
    );
    assert_eq!(
        patched.name, renamed_name,
        "a patch leaves the fields it does not carry alone"
    );

    id
}

/// Sends a message with an attachment to the mailbox itself, reads it
/// and its attachment back, labels, lists, trashes and untrashes it.
fn messages(
    client: &mut Live,
    email: &str,
    tag: &str,
    label_id: &str,
    leftovers: &mut Leftovers,
) -> GmailMessageId {
    let eml = eml_with_attachment(email, &format!("{tag} sent"));
    let sent = client
        .app
        .gmail_message_send(
            &mut client.session,
            &GmailMessage {
                raw: Some(encode_raw(eml.as_bytes())),
                ..Default::default()
            },
        )
        .expect("message send");
    let id = sent.id.clone();
    leftovers.messages.push(id.clone());

    let message = client
        .app
        .gmail_message_get(&mut client.session, &id, GmailMessageFormat::Full, &[])
        .expect("message get");
    assert_eq!(message.id, id, "message get id mismatch");

    let attachment_id = message
        .payload
        .as_ref()
        .and_then(|payload| find_part(payload, "io-gmail.txt"))
        .and_then(|part| part.body.as_ref())
        .and_then(|body| body.attachment_id.clone())
        .expect("the attachment part carries an attachment id");

    let attachment = client
        .app
        .gmail_attachment_get(&mut client.session, &id, &attachment_id)
        .expect("attachment get");
    let data = attachment.data.expect("the attachment carries its data");
    assert_eq!(
        decode_raw(&data).expect("the attachment data is base64url"),
        ATTACHMENT
    );

    let labelled = client
        .app
        .gmail_message_modify(&mut client.session, &id, &[label_id.to_owned()], &[])
        .expect("message modify add");
    assert!(
        labelled.label_ids.iter().any(|l| l == label_id),
        "message should carry the test label after modify"
    );

    let unlabelled = client
        .app
        .gmail_message_modify(&mut client.session, &id, &[], &[label_id.to_owned()])
        .expect("message modify remove");
    assert!(
        !unlabelled.label_ids.iter().any(|l| l == label_id),
        "message should not carry the test label after removal"
    );

    let listed = client
        .app
        .gmail_message_list(
            &mut client.session,
            &GmailMessageListParams {
                q: Some("subject:io-gmail"),
                max_results: Some(10),
                include_spam_trash: true,
                ..Default::default()
            },
        )
        .expect("messages list");
    assert!(
        listed.messages.iter().any(|m| m.id == id),
        "messages list should surface the sent message"
    );

    let trashed = client
        .app
        .gmail_message_trash(&mut client.session, &id)
        .expect("message trash");
    assert!(
        trashed.label_ids.iter().any(|l| l == "TRASH"),
        "trashed message should carry the TRASH label"
    );

    let untrashed = client
        .app
        .gmail_message_untrash(&mut client.session, &id)
        .expect("message untrash");
    assert!(
        !untrashed.label_ids.iter().any(|l| l == "TRASH"),
        "untrashed message should no longer carry the TRASH label"
    );

    sent
}

/// Walks the thread of the sent message: labels, finds, reads,
/// unlabels, trashes, untrashes, then deletes it with its message.
///
/// The thread is found by label rather than by query, since a label
/// applies at once while the search index lags behind.
fn threads(client: &mut Live, sent: &GmailMessageId, label_id: &str, leftovers: &mut Leftovers) {
    let thread_id = sent
        .thread_id
        .as_deref()
        .expect("the sent message carries a thread id");
    let label_ids = [label_id.to_owned()];

    client
        .app
        .gmail_thread_modify(&mut client.session, thread_id, &label_ids, &[])
        .expect("thread modify add");

    let listed = client
        .app
        .gmail_thread_list(
            &mut client.session,
            &GmailThreadListParams {
                label_ids: &label_ids,
                max_results: Some(10),
                ..Default::default()
            },
        )
        .expect("threads list");
    assert!(
        listed.threads.iter().any(|t| t.id == thread_id),
        "threads list should surface the labelled thread"
    );

    let thread = client
        .app
        .gmail_thread_get(
            &mut client.session,
            thread_id,
            GmailMessageFormat::Minimal,
            &[],
        )
        .expect("thread get");
    let message = thread
        .messages
        .iter()
        .find(|m| m.id == sent.id)
        .expect("the thread holds the sent message");
    assert!(
        message.label_ids.iter().any(|l| l == label_id),
        "the thread label applies to its messages"
    );

    client
        .app
        .gmail_thread_modify(&mut client.session, thread_id, &[], &label_ids)
        .expect("thread modify remove");

    let trashed = client
        .app
        .gmail_thread_trash(&mut client.session, thread_id)
        .expect("thread trash");
    assert!(
        trashed
            .messages
            .iter()
            .all(|m| m.label_ids.iter().any(|l| l == "TRASH")),
        "every message of a trashed thread carries the TRASH label"
    );

    client
        .app
        .gmail_thread_untrash(&mut client.session, thread_id)
        .expect("thread untrash");

    client
        .app
        .gmail_thread_delete(&mut client.session, thread_id)
        .expect("thread delete");
    leftovers.forget_message(&sent.id);
}

/// Inserts then imports a message, sees both in the history since the
/// profile's history id, labels both at once, then deletes them one
/// by one and in batch.
///
/// The id an import answers is not always the id the message ends up with
/// (the answered one may 404 right after), so both messages are found back
/// by subject among the ones the history reports added.
fn insert_and_import(
    client: &mut Live,
    email: &str,
    tag: &str,
    label_id: &str,
    leftovers: &mut Leftovers,
) {
    let start_history_id = client
        .app
        .gmail_profile_get(&mut client.session)
        .expect("profile get")
        .history_id
        .expect("profile should expose a history id");

    let message = GmailMessage {
        raw: Some(encode_raw(
            eml(email, &format!("{tag} inserted")).as_bytes(),
        )),
        label_ids: vec![String::from("INBOX")],
        ..Default::default()
    };
    client
        .app
        .gmail_message_insert(
            &mut client.session,
            &message,
            Some(GmailInternalDateSource::DateHeader),
            false,
        )
        .expect("message insert");

    let message = GmailMessage {
        raw: Some(encode_raw(
            eml(email, &format!("{tag} imported")).as_bytes(),
        )),
        label_ids: vec![String::from("INBOX")],
        ..Default::default()
    };
    client
        .app
        .gmail_message_import(
            &mut client.session,
            &message,
            GmailMessageImportParams {
                internal_date_source: Some(GmailInternalDateSource::DateHeader),
                never_mark_spam: true,
                ..Default::default()
            },
        )
        .expect("message import");

    let history = client
        .app
        .gmail_history_list(
            &mut client.session,
            &GmailHistoryListParams {
                start_history_id: &start_history_id,
                history_types: &[GmailHistoryType::MessageAdded],
                ..Default::default()
            },
        )
        .expect("history list");
    let added: Vec<String> = history
        .history
        .iter()
        .flat_map(|record| &record.messages_added)
        .map(|added| added.message.id.clone())
        .collect();

    let mut inserted = None;
    let mut imported = None;

    for id in added {
        let subject = subject(client, &id).unwrap_or_default();

        if subject == format!("{tag} inserted") {
            inserted = Some(id);
        } else if subject == format!("{tag} imported") {
            imported = Some(id);
        }
    }

    let inserted = inserted.expect("the history reports the inserted message");
    let imported = imported.expect("the history reports the imported message");
    leftovers.messages.push(inserted.clone());
    leftovers.messages.push(imported.clone());

    let message = client
        .app
        .gmail_message_get(
            &mut client.session,
            &inserted,
            GmailMessageFormat::Minimal,
            &[],
        )
        .expect("message get");
    assert_eq!(
        message.internal_date.as_deref(),
        Some(DATE_MILLIS),
        "the internal date comes from the Date header"
    );

    let ids = [inserted.clone(), imported.clone()];
    client
        .app
        .gmail_message_batch_modify(&mut client.session, &ids, &[label_id.to_owned()], &[])
        .expect("messages batch modify");

    for id in &ids {
        let message = client
            .app
            .gmail_message_get(&mut client.session, id, GmailMessageFormat::Minimal, &[])
            .expect("message get");
        assert!(
            message.label_ids.iter().any(|l| l == label_id),
            "batch modify labels every message"
        );
    }

    client
        .app
        .gmail_message_delete(&mut client.session, &inserted)
        .expect("message delete");
    leftovers.forget_message(&inserted);

    client
        .app
        .gmail_message_batch_delete(&mut client.session, slice::from_ref(&imported))
        .expect("messages batch delete");
    leftovers.forget_message(&imported);
}

/// Watches the test label through history poll rounds: once a round has
/// baselined, inserts a labelled message and waits for the diff adding
/// it, then deletes it and waits for the diff removing it.
///
/// A watch waits 30 seconds between rounds; the test performs its change
/// instead after the first one, and only sleeps briefly between the next
/// ones, while the history catches up.
fn history_poll(
    client: &mut Live,
    email: &str,
    tag: &str,
    label_id: &str,
    leftovers: &mut Leftovers,
) {
    let subject = format!("{tag} polled");

    let started = client
        .app
        .gmail_history_poll(&mut client.session, label_id, None)
        .expect("history poll");
    let mut history_id = started.history_id().to_owned();

    let message = GmailMessage {
        raw: Some(encode_raw(eml(email, &subject).as_bytes())),
        label_ids: vec![label_id.to_owned()],
        ..Default::default()
    };
    client
        .app
        .gmail_message_insert(&mut client.session, &message, None, false)
        .expect("message insert");

    let mut added: Option<String> = None;
    let mut removed = false;
    let mut rounds = 0;

    while !removed {
        rounds += 1;
        assert!(rounds <= 10, "the history poll never reported the changes");
        thread::sleep(Duration::from_secs(2));

        let event = client
            .app
            .gmail_history_poll(&mut client.session, label_id, Some(&history_id))
            .expect("history poll");
        history_id = event.history_id().to_owned();

        let diff = match event {
            GmailHistoryPollEvent::Diff(diff) => diff,
            GmailHistoryPollEvent::Expired(history_id) => {
                panic!("the history cursor expired, starting over from {history_id}");
            }
            GmailHistoryPollEvent::Started(_) => unreachable!("a cursor was given"),
        };

        assert!(!diff.history_id.is_empty(), "a diff carries its cursor");

        match &added {
            None => {
                let message = diff.added.iter().find(|message| {
                    message.payload.iter().any(|payload| {
                        payload
                            .headers
                            .iter()
                            .any(|h| h.name == "Subject" && h.value == subject)
                    })
                });

                if let Some(message) = message {
                    let id = message.id.clone();
                    leftovers.messages.push(id.clone());
                    client
                        .app
                        .gmail_message_delete(&mut client.session, &id)
                        .expect("message delete");
                    leftovers.forget_message(&id);
                    added = Some(id);
                }
            }
            Some(id) => removed = diff.removed.iter().any(|m| &m.id == id),
        }
    }
}

/// Creates, reads, lists, updates and deletes a draft, then sends a
/// second one and deletes the message it became.
///
/// A message a draft send just produced answers a delete with a 500 for a
/// few seconds, which Gmail documents as retryable.
fn drafts(client: &mut Live, email: &str, tag: &str, leftovers: &mut Leftovers) {
    let subject = format!("{tag} draft");
    let new_draft = draft(email, &subject);
    let created = client
        .app
        .gmail_draft_create(&mut client.session, &new_draft)
        .expect("draft create");
    let id = created.id.clone();
    leftovers.drafts.push(id.clone());

    let fetched = client
        .app
        .gmail_draft_get(&mut client.session, &id, GmailMessageFormat::Raw)
        .expect("draft get");
    let raw = fetched
        .message
        .and_then(|message| message.raw)
        .expect("a raw draft carries its message");
    let raw = String::from_utf8(decode_raw(&raw).expect("the raw draft is base64url"))
        .expect("the raw draft is UTF-8");
    assert!(raw.contains(&subject), "the draft keeps its subject");

    let listed = client
        .app
        .gmail_draft_list(
            &mut client.session,
            &GmailDraftListParams {
                max_results: Some(100),
                ..Default::default()
            },
        )
        .expect("drafts list");
    assert!(
        listed.drafts.iter().any(|d| d.id == id),
        "drafts list should surface the created draft"
    );

    let updated_subject = format!("{subject} updated");
    let updated = client
        .app
        .gmail_draft_update(
            &mut client.session,
            &GmailDraft {
                id: id.clone(),
                ..draft(email, &updated_subject)
            },
        )
        .expect("draft update");
    assert_eq!(updated.id, id, "an update keeps the draft id");

    client
        .app
        .gmail_draft_delete(&mut client.session, &id)
        .expect("draft delete");
    leftovers.forget_draft(&id);

    let created = client
        .app
        .gmail_draft_create(
            &mut client.session,
            &draft(email, &format!("{tag} draft sent")),
        )
        .expect("draft create");
    leftovers.drafts.push(created.id.clone());

    let sent = client
        .app
        .gmail_draft_send(&mut client.session, &created)
        .expect("draft send");
    leftovers.forget_draft(&created.id);
    leftovers.messages.push(sent.id.clone());

    let message = client
        .app
        .gmail_message_get(
            &mut client.session,
            &sent.id,
            GmailMessageFormat::Minimal,
            &[],
        )
        .expect("message get");
    assert!(
        message.label_ids.iter().any(|l| l == "SENT"),
        "a sent draft becomes a SENT message"
    );

    for attempt in 1.. {
        match client
            .app
            .gmail_message_delete(&mut client.session, &sent.id)
        {
            Ok(_) => break,
            Err(_) if attempt < 10 => thread::sleep(Duration::from_secs(2)),
            Err(err) => panic!("message delete: {err:?}"),
        }
    }
    leftovers.forget_message(&sent.id);
}

/// Reads the settings of the mailbox, never writing them: the IMAP, POP,
/// language, vacation and auto-forwarding settings, the filters, the
/// send-as aliases (the mailbox address among them) and the forwarding
/// addresses.
fn settings(client: &mut Live, email: &str) {
    let session = &mut client.session;

    client.app.gmail_imap_get(session).expect("imap get");
    client.app.gmail_pop_get(session).expect("pop get");
    client
        .app
        .gmail_language_get(session)
        .expect("language get");
    client
        .app
        .gmail_vacation_get(session)
        .expect("vacation get");
    client
        .app
        .gmail_auto_forwarding_get(session)
        .expect("auto forwarding get");
    client.app.gmail_filter_list(session).expect("filter list");
    client
        .app
        .gmail_forwarding_address_list(session)
        .expect("forwarding address list");

    let aliases = client
        .app
        .gmail_send_as_list(session)
        .expect("send as list");
    assert!(
        aliases
            .send_as
            .iter()
            .any(|alias| alias.send_as_email.eq_ignore_ascii_case(email)),
        "send-as list should hold the mailbox address"
    );
}

/// Runs coroutines of the caller's through the session, as the commands
/// do: `gmail_send` on a request of its own, then `gmail_batch` reading a
/// label and a message that does not exist, whose part alone fails with a
/// 404.
fn caller_coroutines(client: &mut Live) {
    let Live { app, session } = client;
    let url = gmail_api_url(&["users", "me", "labels", "INBOX"]).unwrap();

    let inbox = app.run(|io| {
        session.run(io, async move |http, auth, _| {
            let request = gmail_request(auth, "GET", url)?;
            gmail_send::<_, Value>(http, request).await
        })
    });
    assert_eq!(inbox.expect("send on a request")["id"], "INBOX");

    let label_url = gmail_api_url(&["users", "me", "labels", "INBOX"]).unwrap();
    let requests = [
        GmailBatchRequest::get("label", &label_url),
        GmailBatchRequest::message_get("missing", "me", MISSING, GmailMessageFormat::Minimal, &[])
            .unwrap(),
    ];
    let answers = app.run(|io| {
        session.run(io, async |http, auth, _| {
            gmail_batch::<_, Value>(http, auth, &requests).await
        })
    });
    let [label, missing] = answers.expect("batch").try_into().unwrap();

    assert_eq!(label.id, "label");
    assert_eq!(label.result.expect("batch label")["id"], "INBOX");
    assert_eq!(missing.id, "missing");
    assert!(
        missing.result.as_ref().unwrap_err().is_not_found(),
        "{missing:?}"
    );
}

/// Reads Gmail's own error answers: a message that does not exist (404)
/// and a label whose name is taken (409).
fn error_answers(client: &mut Live, tag: &str) {
    let err = client
        .app
        .gmail_message_get(
            &mut client.session,
            MISSING,
            GmailMessageFormat::Minimal,
            &[],
        )
        .unwrap_err();
    assert!(err.is_not_found(), "{err:?}");
    assert!(!err.is_retryable(), "{err:?}");

    let taken = GmailLabel {
        name: format!("{tag}-renamed"),
        ..Default::default()
    };
    match client.app.gmail_label_create(&mut client.session, &taken) {
        Err(err) => assert_eq!(err.status(), Some(409), "{err:?}"),
        Ok(label) => {
            let _ = client
                .app
                .gmail_label_delete(&mut client.session, &label.id);
            panic!("a label name already taken was created again");
        }
    }
}

/// Deletes the test label, then reads it back as gone.
fn label_delete(client: &mut Live, id: &str, leftovers: &mut Leftovers) {
    client
        .app
        .gmail_label_delete(&mut client.session, id)
        .expect("label delete");
    leftovers.label = None;

    let err = client
        .app
        .gmail_label_get(&mut client.session, id)
        .unwrap_err();
    assert!(err.is_not_found(), "{err:?}");
}

/// What the run created and has not deleted yet, for [`with_cleanup`]
/// to remove whichever way the run ends.
#[derive(Debug, Default)]
struct Leftovers {
    label: Option<String>,
    messages: Vec<String>,
    drafts: Vec<String>,
}

impl Leftovers {
    fn forget_message(&mut self, id: &str) {
        self.messages.retain(|m| m != id);
    }

    fn forget_draft(&mut self, id: &str) {
        self.drafts.retain(|d| d != id);
    }
}

/// Builds the catalogue and the session out of the environment token;
/// the connections open as the requests need them.
fn connect() -> Live {
    env_logger::try_init().ok();

    let view = NetView {
        connect_timeout: Some(TIMEOUT),
        read_timeout: Some(TIMEOUT),
        write_timeout: Some(TIMEOUT),
        ..NetView::default()
    };
    let mut app = App::new(&Config(Arc::new(view)));

    let token = token(&mut app);
    let mut session = GmailSession::new(SecretString::from(format!("Bearer {token}")));
    session.user_id = env::var("GMAIL_USER_ID").unwrap_or_else(|_| String::from("me"));

    Live { app, session }
}

/// A plain text message from and to the mailbox itself.
fn eml(email: &str, subject: &str) -> String {
    [
        &format!("From: io-gmail test <{email}>"),
        &format!("To: io-gmail test <{email}>"),
        &format!("Subject: {subject}"),
        &format!("Date: {DATE}"),
        "MIME-Version: 1.0",
        "Content-Type: text/plain; charset=utf-8",
        "",
        "This is an automated test email from io-gmail integration tests.",
    ]
    .join("\r\n")
}

/// A multipart message from and to the mailbox itself, carrying
/// [`ATTACHMENT`] as `io-gmail.txt`.
fn eml_with_attachment(email: &str, subject: &str) -> String {
    [
        &format!("From: io-gmail test <{email}>"),
        &format!("To: io-gmail test <{email}>"),
        &format!("Subject: {subject}"),
        &format!("Date: {DATE}"),
        "MIME-Version: 1.0",
        "Content-Type: multipart/mixed; boundary=io-gmail",
        "",
        "--io-gmail",
        "Content-Type: text/plain; charset=utf-8",
        "",
        "This is an automated test email from io-gmail integration tests.",
        "--io-gmail",
        "Content-Type: text/plain; charset=utf-8; name=io-gmail.txt",
        "Content-Disposition: attachment; filename=io-gmail.txt",
        "Content-Transfer-Encoding: base64",
        "",
        ATTACHMENT_BASE64,
        "--io-gmail--",
    ]
    .join("\r\n")
}

/// A draft holding a plain text message from and to the mailbox itself.
fn draft(email: &str, subject: &str) -> GmailDraft {
    GmailDraft {
        message: Some(GmailMessage {
            raw: Some(encode_raw(eml(email, subject).as_bytes())),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The `Subject` header of the given message, if it still exists.
fn subject(client: &mut Live, id: &str) -> Option<String> {
    let message = client
        .app
        .gmail_message_get(
            &mut client.session,
            id,
            GmailMessageFormat::Metadata,
            &["Subject"],
        )
        .ok()?;

    message
        .payload
        .into_iter()
        .flat_map(|payload| payload.headers)
        .find(|header| header.name.eq_ignore_ascii_case("Subject"))
        .map(|header| header.value)
}

/// Finds the part of the given payload tree named `filename`.
fn find_part<'a>(
    payload: &'a GmailMessagePayload,
    filename: &str,
) -> Option<&'a GmailMessagePayload> {
    if payload.filename == filename {
        return Some(payload);
    }

    payload
        .parts
        .iter()
        .find_map(|part| find_part(part, filename))
}

/// Milliseconds since the Unix epoch, to mint a unique tag per run.
fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

/// Runs `body`, then `cleanup` whichever way `body` went, and only then
/// re-raises a panic `body` may have raised.
///
/// The flow runs against a real mailbox. Every step panics on failure,
/// so a teardown written as the last statements of the flow is skipped
/// the moment anything goes wrong, and each failed run leaves labels and
/// messages behind for good. `body` records what it creates in `state`,
/// which `cleanup` then removes.
fn with_cleanup<S, B, C>(client: &mut Live, state: &mut S, body: B, cleanup: C)
where
    B: FnOnce(&mut Live, &mut S),
    C: FnOnce(&mut Live, &mut S),
{
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| body(client, state)));

    if panic::catch_unwind(AssertUnwindSafe(|| cleanup(client, state))).is_err() {
        eprintln!("WARNING: cleanup itself failed, the mailbox may hold leftovers");
    }

    if let Err(payload) = outcome {
        panic::resume_unwind(payload);
    }
}

/// Reports a failed teardown without panicking, naming what was left
/// behind so it can be removed by hand.
fn report_leftover(what: &str, id: &str, err: &dyn Debug) {
    eprintln!("WARNING: could not clean up {what} `{id}`, remove it by hand: {err:?}");
}

/// The bearer token the run authenticates with.
///
/// `GMAIL_ACCESS_TOKEN` short-circuits everything when it is set, for
/// the token you minted by hand. Otherwise a service account key, held
/// inline in `GMAIL_SERVICE_ACCOUNT_KEY` or at the path
/// `GMAIL_SERVICE_ACCOUNT_KEY_FILE`, is traded for a fresh token acting
/// as `GMAIL_SERVICE_ACCOUNT_SUBJECT`.
fn token(app: &mut App) -> String {
    if let Ok(token) = env::var("GMAIL_ACCESS_TOKEN") {
        return token;
    }

    if let Some(key) = env::var("GMAIL_SERVICE_ACCOUNT_KEY")
        .ok()
        .filter(|key| !key.is_empty())
    {
        return mint_token(app, &key);
    }

    if let Ok(path) = env::var("GMAIL_SERVICE_ACCOUNT_KEY_FILE") {
        let key = fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("cannot read the service account key at {path}: {err}"));

        return mint_token(app, &key);
    }

    panic!(
        "set GMAIL_ACCESS_TOKEN, or GMAIL_SERVICE_ACCOUNT_KEY / \
         GMAIL_SERVICE_ACCOUNT_KEY_FILE to mint one"
    );
}

/// The subset of a service account key file the JWT bearer grant needs.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
struct ServiceAccountKey {
    client_email: String,
    private_key: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
}

fn default_token_uri() -> String {
    String::from("https://oauth2.googleapis.com/token")
}

/// Signs a JWT bearer assertion with the service account key, on behalf
/// of the delegated subject, and trades it for an access token (RFC 7523
/// section 2.1).
///
/// The scopes ride in the claims, which is Google's deviation from the
/// RFC, and io-oauth models it: the token endpoint reads them from there
/// rather than from the request body.
fn mint_token(app: &mut App, key: &str) -> String {
    let key: ServiceAccountKey =
        serde_json::from_str(key).expect("the service account key is valid JSON");
    let subject =
        env::var("GMAIL_SERVICE_ACCOUNT_SUBJECT").unwrap_or_else(|_| String::from(DEFAULT_SUBJECT));

    let signer = Oauth20JwtBearerKey::from_pkcs8_pem(&key.private_key)
        .expect("the service account key holds a PKCS#8 private key");

    let token_uri: Url = key.token_uri.parse().expect("the token URI is a valid URL");

    let mut session = Oauth20Session::new(token_uri, key.client_email.as_str());

    let claims = Oauth20JwtBearerClaims {
        iss: key.client_email.as_str().into(),
        sub: Some(subject.into()),
        scope: [Cow::from(GMAIL_SCOPE)].into_iter().collect(),
        ..Default::default()
    };

    let assertion = session
        .jwt_bearer_assertion_sign(&signer, claims, None, Duration::from_secs(600))
        .expect("sign the assertion");

    let params = Oauth20JwtBearerGrantRequestParams {
        assertion,
        scope: Default::default(),
    };

    let response = app
        .oauth20_jwt_bearer_grant_request(&mut session, params)
        .expect("trade the assertion for an access token");

    match response {
        Ok(granted) => granted.access_token.expose_secret().to_owned(),
        Err(err) => panic!("the token endpoint refused the assertion: {err:?}"),
    }
}
