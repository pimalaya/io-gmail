//! # Coroutines
//!
//! Each coroutine driven by hand: the requests it asks read back, each
//! answered in process with a canned response, covering the request
//! shape, the response read and the errors surfaced.

mod scripted;

use std::time::Duration;

use io_gmail::v1::{
    rest::{
        history::{
            GmailHistoryType,
            list::{GmailHistoryListParams, gmail_history_list},
        },
        labels::{
            GmailLabel, GmailLabelListVisibility, create::gmail_label_create,
            delete::gmail_label_delete, list::gmail_label_list, update::gmail_label_update,
        },
        messages::list::{GmailMessageListParams, gmail_message_list},
        users::get_profile::gmail_profile_get,
    },
    send::{
        GmailApiError, GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send,
    },
};
use io_http::{
    coroutine::{HttpOutput, HttpSendError},
    rfc9110::request::HttpRequest,
    rfc9112::send::Http11SendError,
};
use secrecy::SecretString;
use serde_json::{Value, json};

use crate::scripted::{IO, fail, ok, refused, response, script, send, send_with};

fn auth() -> SecretString {
    SecretString::from("Bearer fake-token")
}

/// The error a label listing fails with when answered `status`, `headers`
/// and `body`.
fn api_error(status: u16, headers: &[(&str, &str)], body: &[u8]) -> GmailSendError {
    let auth = auth();
    let reply = HttpOutput::Send(Ok(response(status, headers, body)));
    let run = script(gmail_label_list(IO, &auth, "me"), vec![reply]);
    run.output.unwrap_err()
}

#[test]
fn deletes_label() {
    let auth = auth();
    let run = script(
        gmail_label_delete(IO, &auth, "me", "Label_1"),
        vec![send(204, b"")],
    );

    let wire = run.wire();
    assert!(
        wire.starts_with("DELETE /gmail/v1/users/me/labels/Label_1 HTTP/1.1\r\n"),
        "got: {wire}"
    );

    run.output.unwrap();
}

#[test]
fn surfaces_api_errors() {
    let body = br#"{"error":{"code":403,"message":"insufficient permissions"}}"#;

    match api_error(403, &[], body) {
        GmailSendError::Api(err) => {
            assert_eq!(err.status, 403);
            assert_eq!(err.message, "insufficient permissions");
        }
        err => panic!("unexpected error: {err}"),
    }
}

/// The header wins over the envelope; its date form is not read.
#[test]
fn keeps_the_delay_to_retry_after() {
    let plain = br#"{"error":{"code":429,"message":"slow down"}}"#;
    let info = br#"{"error":{"code":429,"message":"slow down","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"1.5s"}]}}"#;
    let retry_after =
        |headers: &[(&str, &str)], body: &[u8]| api_error(429, headers, body).retry_after();

    assert_eq!(retry_after(&[], plain), None);
    assert_eq!(
        retry_after(&[("Retry-After", "120")], plain),
        Some(Duration::from_secs(120))
    );
    assert_eq!(retry_after(&[], info), Some(Duration::from_millis(1500)));
    assert_eq!(
        retry_after(&[("Retry-After", "7")], info),
        Some(Duration::from_secs(7))
    );

    let date = [("Retry-After", "Fri, 13 Nov 2026 10:00:00 GMT")];
    assert_eq!(retry_after(&date, plain), None);
    assert_eq!(retry_after(&date, info), Some(Duration::from_millis(1500)));
}

/// A 5xx may follow a write that landed: only a safe method is worth
/// sending again on it, while a rate limit is worth it for any method.
#[test]
fn a_5xx_is_worth_sending_again_only_to_a_safe_method() {
    let auth = auth();
    let unavailable = || send(503, br#"{"error":{"code":503,"message":"backend error"}}"#);

    let run = script(gmail_label_list(IO, &auth, "me"), vec![unavailable()]);
    let err = run.output.unwrap_err();
    assert_eq!(err.api().unwrap().method, "GET");
    assert!(err.is_retryable());

    let delete = gmail_label_delete(IO, &auth, "me", "Label_1");
    let err = script(delete, vec![unavailable()]).output.unwrap_err();
    assert_eq!(err.api().unwrap().method, "DELETE");
    assert!(!err.is_retryable());

    let throttled = send(
        429,
        br#"{"error":{"code":429,"message":"slow down","status":"RESOURCE_EXHAUSTED"}}"#,
    );
    let delete = gmail_label_delete(IO, &auth, "me", "Label_1");
    let err = script(delete, vec![throttled]).output.unwrap_err();
    assert!(err.is_retryable());

    let parsed = GmailApiError::parse(503, b"");
    assert!(parsed.method.is_empty());
    assert!(!parsed.is_retryable());
}

#[test]
fn lists_account_messages() {
    let auth = auth();
    let params = GmailMessageListParams {
        max_results: Some(500),
        page_token: Some("page-1"),
        include_spam_trash: true,
        ..Default::default()
    };
    let reply = ok(br#"{"messages":[{"id":"18c2f0a1","threadId":"18c2f0a0"},{"id":"18c2f09f","threadId":"18c2f09f"}],"nextPageToken":"page-2","resultSizeEstimate":1000}"#);
    let run = script(gmail_message_list(IO, &auth, "me", &params), vec![reply]);

    let wire = run.wire();
    assert!(
        wire.starts_with(
            "GET /gmail/v1/users/me/messages?maxResults=500&pageToken=page-1&includeSpamTrash=true HTTP/1.1\r\n"
        ),
        "got: {wire}"
    );

    let out = run.output.unwrap();
    assert_eq!(out.messages.len(), 2);
    assert_eq!(out.messages[0].id, "18c2f0a1");
    assert_eq!(out.messages[0].thread_id.as_deref(), Some("18c2f0a0"));
    assert_eq!(out.next_page_token.as_deref(), Some("page-2"));
}

/// A listing with no parameter set keeps the bare `?` of its URL.
#[test]
fn lists_messages_without_parameters_on_a_bare_query() {
    let auth = auth();
    let params = GmailMessageListParams::default();
    let reply = ok(br#"{"resultSizeEstimate":0}"#);
    let run = script(gmail_message_list(IO, &auth, "me", &params), vec![reply]);

    let wire = run.wire();
    assert!(
        wire.starts_with("GET /gmail/v1/users/me/messages? HTTP/1.1\r\n"),
        "got: {wire}"
    );
    assert!(run.output.unwrap().messages.is_empty());
}

#[test]
fn lists_account_history() {
    let auth = auth();
    let body = json!({
        "history": [
            {
                "id": "1235",
                "messages": [{ "id": "m1", "threadId": "t1" }],
                "messagesAdded": [
                    { "message": { "id": "m1", "threadId": "t1", "labelIds": ["INBOX", "UNREAD", "CATEGORY_UPDATES"] } }
                ]
            },
            {
                "id": "1236",
                "messages": [{ "id": "m2", "threadId": "t2" }],
                "labelsRemoved": [
                    { "message": { "id": "m2", "threadId": "t2", "labelIds": ["IMPORTANT"] }, "labelIds": ["INBOX"] }
                ]
            },
            {
                "id": "1237",
                "messages": [{ "id": "m3", "threadId": "t3" }],
                "labelsAdded": [
                    { "message": { "id": "m3", "threadId": "t3", "labelIds": ["INBOX", "STARRED"] }, "labelIds": ["STARRED"] }
                ]
            },
            {
                "id": "1238",
                "messages": [{ "id": "m4", "threadId": "t4" }],
                "messagesDeleted": [
                    { "message": { "id": "m4", "threadId": "t4" } }
                ]
            }
        ],
        "nextPageToken": "history-2",
        "historyId": "1240"
    });
    let types = [
        GmailHistoryType::MessageAdded,
        GmailHistoryType::MessageDeleted,
        GmailHistoryType::LabelAdded,
        GmailHistoryType::LabelRemoved,
    ];
    let params = GmailHistoryListParams {
        start_history_id: "1234",
        history_types: &types,
        max_results: Some(500),
        ..Default::default()
    };
    let reply = ok(body.to_string().as_bytes());
    let run = script(gmail_history_list(IO, &auth, "me", &params), vec![reply]);

    let wire = run.wire();
    assert!(
        wire.starts_with(
            "GET /gmail/v1/users/me/history?startHistoryId=1234&historyTypes=messageAdded&historyTypes=messageDeleted&historyTypes=labelAdded&historyTypes=labelRemoved&maxResults=500 HTTP/1.1\r\n"
        ),
        "got: {wire}"
    );

    let out = run.output.unwrap();
    assert_eq!(out.history.len(), 4);
    assert_eq!(out.history_id.as_deref(), Some("1240"));
    assert_eq!(out.next_page_token.as_deref(), Some("history-2"));

    let added = &out.history[0].messages_added[0].message;
    assert_eq!(added.id, "m1");
    assert_eq!(added.label_ids, ["INBOX", "UNREAD", "CATEGORY_UPDATES"]);

    let removed = &out.history[1].labels_removed[0];
    assert_eq!(removed.message.id, "m2");
    assert_eq!(removed.message.label_ids, ["IMPORTANT"]);
    assert_eq!(removed.label_ids, ["INBOX"]);

    let labelled = &out.history[2].labels_added[0];
    assert_eq!(labelled.message.id, "m3");
    assert_eq!(labelled.message.label_ids, ["INBOX", "STARRED"]);
    assert_eq!(labelled.label_ids, ["STARRED"]);

    let deleted = &out.history[3].messages_deleted[0].message;
    assert_eq!(deleted.id, "m4");
    assert!(deleted.label_ids.is_empty());
}

#[test]
fn rejects_empty_label_name() {
    let label = GmailLabel {
        name: "  ".into(),
        ..Default::default()
    };
    let result = refused(gmail_label_create(IO, &auth(), "me", &label));
    assert!(matches!(
        result,
        Some(Err(GmailSendError::InvalidRequest(_)))
    ));
}

#[test]
fn refuses_tokens_holding_control_characters() {
    for token in ["fake\n", "fake\r\nX-Injected: 1", "fa\tke", "fa\u{7f}ke"] {
        let auth = SecretString::from(format!("Bearer {token}"));

        let Some(Err(GmailSendError::InvalidRequest(message))) =
            refused(gmail_profile_get(IO, &auth, "me"))
        else {
            panic!("token {token:?} reached the Authorization header");
        };

        assert!(!message.contains("fa"), "got: {message}");
    }
}

#[test]
fn refuses_to_write_back_a_value_it_does_not_know() {
    let label = GmailLabel {
        id: "Label_1".into(),
        name: "todo".into(),
        label_list_visibility: Some(GmailLabelListVisibility::Unknown),
        ..Default::default()
    };
    let result = refused(gmail_label_update(IO, &auth(), "me", &label));

    assert!(matches!(
        result,
        Some(Err(GmailSendError::SerializeRequest(_)))
    ));
}

/// A GET request of the Gmail API at `path`.
fn get(path: &[&str]) -> HttpRequest {
    let auth = SecretString::from("Bearer fake-token");
    let url = gmail_api_url(path).unwrap();
    gmail_request(&auth, "GET", url).unwrap()
}

/// The request asked is the one built, the host of its URL written by
/// the host's serialiser.
#[test]
fn request_is_asked_as_built() {
    let request = get(&["users", "me", "profile"]);
    let run = script(gmail_send::<_, Value>(IO, request), vec![ok(b"{}")]);
    let wire = run.wire();

    assert!(
        wire.starts_with("GET /gmail/v1/users/me/profile HTTP/1.1\r\n"),
        "{wire}"
    );
    assert!(wire.contains("host: gmail.googleapis.com\r\n"), "{wire}");
    assert!(
        wire.contains("Authorization: Bearer fake-token\r\n"),
        "{wire}"
    );
    assert!(wire.contains("Accept: application/json\r\n"), "{wire}");
}

#[test]
fn empty_success_body_reads_as_an_empty_object() {
    let request = get(&["users", "me", "labels", "L1"]);
    let run = script(
        gmail_send::<_, GmailNoResponse>(IO, request),
        vec![send(204, b"")],
    );
    assert_eq!(run.output.unwrap(), GmailNoResponse);

    let request = get(&["users", "me", "labels", "L1"]);
    let run = script(gmail_send::<_, Value>(IO, request), vec![send(200, b"")]);
    assert_eq!(run.output.unwrap(), serde_json::json!({}));
}

/// A redirect is a value, never followed; neither its message nor its
/// `Debug` holds the userinfo or the query of the URL it names.
#[test]
fn redirect_returns_unexpected_redirect() {
    let location = "https://alice:hunter2@other.example.com/gmail/?token=s3cr3t";
    let request = get(&["users", "me", "profile"]);
    let reply = send_with(302, &[("Location", location)]);
    let run = script(gmail_send::<_, Value>(IO, request), vec![reply]);
    let err = run.output.unwrap_err();
    let message = err.to_string();

    assert!(
        matches!(&err, GmailSendError::UnexpectedRedirect(url) if url.as_str() == location),
        "{err:?}"
    );
    assert!(!message.contains("hunter2"), "{message}");
    assert!(!message.contains("s3cr3t"), "{message}");
    let shown = "https://[REDACTED]@other.example.com/gmail/?token=[REDACTED]";
    assert!(message.ends_with(shown), "{message}");

    let debug = format!("{err:?}");
    assert!(!debug.contains("hunter2"), "{debug}");
    assert!(!debug.contains("s3cr3t"), "{debug}");
    assert!(debug.contains(shown), "{debug}");
}

/// A 3xx carrying no location reads as its status.
#[test]
fn redirect_without_location_returns_api_error() {
    let request = get(&["users", "me", "profile"]);
    let run = script(gmail_send::<_, Value>(IO, request), vec![send(302, b"")]);

    assert_eq!(run.output.unwrap_err().status(), Some(302));
}

#[test]
fn host_failure_returns_send_error() {
    let request = get(&["users", "me", "profile"]);
    let reply = fail(HttpSendError::Send(Http11SendError::Eof));
    let run = script(gmail_send::<_, Value>(IO, request), vec![reply]);

    assert!(matches!(
        run.output.unwrap_err(),
        GmailSendError::Send(HttpSendError::Send(Http11SendError::Eof))
    ));
}
