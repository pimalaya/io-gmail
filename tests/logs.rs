//! # Logs
//!
//! A capturing logger records every line the coroutines log at trace level
//! while they send a body carrying private content, each coroutine driven
//! by hand. It is alone in its binary so that the global logger sees no
//! other test.

mod scripted;

use std::{future::Future, sync::Mutex};

use io_gmail::v1::{
    batch::{GmailBatchRequest, gmail_batch},
    rest::{
        drafts::{
            GmailDraft, create::gmail_draft_create, send::gmail_draft_send,
            update::gmail_draft_update,
        },
        labels::{
            GmailLabel, create::gmail_label_create, patch::gmail_label_patch,
            update::gmail_label_update,
        },
        messages::{
            GmailMessage,
            batch_delete::gmail_message_batch_delete,
            batch_modify::gmail_message_batch_modify,
            import::{GmailMessageImportParams, gmail_message_import},
            insert::gmail_message_insert,
            modify::gmail_message_modify,
            send::gmail_message_send,
        },
        settings::{
            GmailVacationSettings,
            filters::{GmailFilter, GmailFilterCriteria, create::gmail_filter_create},
            send_as::{
                GmailSendAs, create::gmail_send_as_create, patch::gmail_send_as_patch,
                update::gmail_send_as_update,
            },
            update_vacation::gmail_vacation_update,
        },
        threads::modify::gmail_thread_modify,
    },
};
use log::{LevelFilter, Log, Metadata, Record, set_logger, set_max_level};
use secrecy::SecretString;

use crate::scripted::{IO, ok, script};

/// The private content every body carries, never to be logged.
const PRIVATE: &str = "PRIVATE-CONTENT-7f3a";

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

static LOGGER: Capturing = Capturing;

/// A logger keeping every line it is given.
struct Capturing;

impl Log for Capturing {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        LINES.lock().unwrap().push(record.args().to_string());
    }

    fn flush(&self) {}
}

/// Drives `coroutine` by hand, its request answered with an empty JSON
/// object.
fn answered<F: Future>(coroutine: F) {
    let _ = script(coroutine, vec![ok(b"{}")]);
}

fn auth() -> SecretString {
    SecretString::from("Bearer fake-token")
}

fn message() -> GmailMessage {
    GmailMessage {
        raw: Some(PRIVATE.into()),
        ..Default::default()
    }
}

fn draft() -> GmailDraft {
    GmailDraft {
        id: "r-1".into(),
        message: Some(message()),
    }
}

fn label() -> GmailLabel {
    GmailLabel {
        id: "Label_1".into(),
        name: PRIVATE.into(),
        ..Default::default()
    }
}

fn send_as() -> GmailSendAs {
    GmailSendAs {
        send_as_email: "alias@example.com".into(),
        signature: Some(PRIVATE.into()),
        ..Default::default()
    }
}

/// No coroutine logs the body it sends: a message, a draft, a batch call, a
/// label, a filter, a send-as alias, the vacation responder and the label
/// and message ids of a modify, a batch modify or a batch delete each carry
/// private content, and each of the eighteen requests built with
/// `gmail_request_json` still logs its body's length.
#[test]
fn no_request_body_is_logged() {
    set_logger(&LOGGER).unwrap();
    set_max_level(LevelFilter::Trace);

    let auth = auth();

    answered(gmail_message_send(IO, &auth, "me", &message()));
    answered(gmail_message_insert(
        IO,
        &auth,
        "me",
        &message(),
        None,
        false,
    ));
    let params = GmailMessageImportParams::default();
    answered(gmail_message_import(IO, &auth, "me", &message(), params));
    answered(gmail_draft_create(IO, &auth, "me", &draft()));
    answered(gmail_draft_update(IO, &auth, "me", &draft()));
    answered(gmail_draft_send(IO, &auth, "me", &draft()));

    let call = GmailBatchRequest {
        id: "c1".into(),
        method: "POST".into(),
        path: "/gmail/v1/users/me/messages/send".into(),
        body: Some(format!(r#"{{"raw":"{PRIVATE}"}}"#).into_bytes()),
    };
    answered(gmail_batch::<_, GmailMessage>(IO, &auth, &[call]));

    answered(gmail_label_create(IO, &auth, "me", &label()));
    answered(gmail_label_update(IO, &auth, "me", &label()));
    answered(gmail_label_patch(IO, &auth, "me", &label()));

    let filter = GmailFilter {
        criteria: Some(GmailFilterCriteria {
            query: Some(PRIVATE.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    answered(gmail_filter_create(IO, &auth, "me", &filter));

    let alias = "alias@example.com";
    answered(gmail_send_as_create(IO, &auth, "me", &send_as()));
    answered(gmail_send_as_update(IO, &auth, "me", alias, &send_as()));
    answered(gmail_send_as_patch(IO, &auth, "me", alias, &send_as()));

    let vacation = GmailVacationSettings {
        response_body_plain_text: Some(PRIVATE.into()),
        ..Default::default()
    };
    answered(gmail_vacation_update(IO, &auth, "me", vacation));

    let labels = [String::from(PRIVATE)];
    let ids = [String::from(PRIVATE)];
    answered(gmail_message_modify(IO, &auth, "me", "m1", &labels, &[]));
    answered(gmail_thread_modify(IO, &auth, "me", "t1", &[], &labels));
    answered(gmail_message_batch_modify(
        IO,
        &auth,
        "me",
        &ids,
        &labels,
        &[],
    ));
    answered(gmail_message_batch_delete(IO, &auth, "me", &ids));

    let lines = LINES.lock().unwrap();
    let leaked: Vec<&String> = lines.iter().filter(|l| l.contains(PRIVATE)).collect();
    assert!(leaked.is_empty(), "{leaked:#?}");

    let lengths = lines.iter().filter(|l| l.starts_with("body: ")).count();
    assert_eq!(lengths, 18, "{lines:#?}");
}
