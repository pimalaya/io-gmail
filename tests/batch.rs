//! # Batch
//!
//! The batch coroutine driven by hand: refused before it asks anything
//! when its calls or its token are invalid, and failing on an outer
//! answer that is an error or no `multipart/mixed`. Its body and the
//! reading of its parts are unit tested in src/v1/batch.rs.

mod scripted;

use io_gmail::v1::{
    batch::{GMAIL_BATCH_MAX_REQUESTS, GmailBatchRequest, gmail_batch},
    rest::messages::{GmailMessage, GmailMessageFormat},
    send::GmailSendError,
};
use secrecy::SecretString;
use serde_json::Value;

use crate::scripted::{IO, ok, refused, script, send};

const HEADERS: [&str; 3] = ["From", "Subject", "Date"];

fn auth() -> SecretString {
    SecretString::from("Bearer fake-token")
}

fn metadata_get(id: &str) -> GmailBatchRequest {
    GmailBatchRequest::message_get(id, "me", id, GmailMessageFormat::Metadata, &HEADERS).unwrap()
}

#[test]
fn surfaces_outer_errors() {
    let auth = auth();
    let body = br#"{"error":{"code":401,"message":"Request had invalid authentication credentials.","errors":[{"message":"Request had invalid authentication credentials.","domain":"global","reason":"authError"}],"status":"UNAUTHENTICATED"}}"#;
    let requests = [metadata_get("f1")];
    let batch = gmail_batch::<_, GmailMessage>(IO, &auth, &requests);
    let err = script(batch, vec![send(401, body)]).output.unwrap_err();

    assert_eq!(err.status(), Some(401));
    assert_eq!(err.api().unwrap().reasons, ["authError"]);
}

#[test]
fn refuses_non_multipart_answers() {
    let auth = auth();
    let requests = [metadata_get("g1")];
    let batch = gmail_batch::<_, GmailMessage>(IO, &auth, &requests);
    let err = script(batch, vec![ok(b"{}")]).output.unwrap_err();

    assert!(matches!(err, GmailSendError::ParseResponse(_)));
}

#[test]
fn refuses_invalid_batches() {
    let new = |requests: &[GmailBatchRequest]| {
        refused(gmail_batch::<_, GmailMessage>(IO, &auth(), requests))
    };
    let invalid = |result: Option<Result<_, _>>| {
        matches!(result, Some(Err(GmailSendError::InvalidRequest(_))))
    };

    assert!(invalid(new(&[])));

    let too_many: Vec<_> = (0..=GMAIL_BATCH_MAX_REQUESTS)
        .map(|i| metadata_get(&format!("m{i}")))
        .collect();
    assert!(invalid(new(&too_many)));
    assert!(new(&too_many[..GMAIL_BATCH_MAX_REQUESTS]).is_none());

    assert!(invalid(new(&[metadata_get("h1"), metadata_get("h1")])));

    let bad_id = GmailBatchRequest {
        id: "h<1>".into(),
        path: "/gmail/v1/users/me/messages/h1".into(),
        ..Default::default()
    };
    assert!(invalid(new(&[bad_id])));

    let bad_path = GmailBatchRequest {
        id: "h2".into(),
        path: "/gmail/v1/users/me/messages/h2 HTTP/1.1\r\nX-Injected: 1".into(),
        ..Default::default()
    };
    assert!(invalid(new(&[bad_path])));
}

#[test]
fn refuses_fragment_in_request_path() {
    let request = GmailBatchRequest {
        id: "k1".into(),
        path: "/gmail/v1/users/me/messages/k1#frag".into(),
        ..Default::default()
    };
    let result = refused(gmail_batch::<_, GmailMessage>(IO, &auth(), &[request]));

    assert!(matches!(
        result,
        Some(Err(GmailSendError::InvalidRequest(_)))
    ));
}

#[test]
fn refuses_tokens_holding_control_characters() {
    for token in ["fake\n", "fake\r\nX-Injected: 1"] {
        let auth = SecretString::from(format!("Bearer {token}"));
        let result = refused(gmail_batch::<_, GmailMessage>(
            IO,
            &auth,
            &[metadata_get("l1")],
        ));

        assert!(
            matches!(result, Some(Err(GmailSendError::InvalidRequest(_)))),
            "token {token:?} reached the Authorization header"
        );
    }
}

#[test]
fn refuses_invalid_write_calls() {
    let new =
        |requests: &[GmailBatchRequest]| refused(gmail_batch::<_, Value>(IO, &auth(), requests));
    let invalid = |result: Option<Result<_, _>>| {
        matches!(result, Some(Err(GmailSendError::InvalidRequest(_))))
    };
    let call = |method: &str, body: Option<&str>| GmailBatchRequest {
        id: "w1".into(),
        method: method.into(),
        path: "/gmail/v1/users/me/messages/w1".into(),
        body: body.map(|body| body.as_bytes().to_vec()),
    };

    for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
        assert!(new(&[call(method, None)]).is_none(), "{method} refused");
    }

    for method in ["", "get", "HEAD", "OPTIONS", "POST /x HTTP/1.1\r\n"] {
        assert!(invalid(new(&[call(method, None)])), "{method:?} accepted");
    }

    assert!(invalid(new(&[call("GET", Some("{}"))])));
    assert!(new(&[call("DELETE", Some("{}"))]).is_none());

    let patch = [call("PATCH", Some("{}"))];
    let auth = auth();
    let run = script(gmail_batch::<_, Value>(IO, &auth, &patch), vec![ok(b"{}")]);
    let boundary = boundary(&run.wire());
    let body = format!("{{\"name\":\"\r\n--{boundary}--\r\n\"}}");
    assert!(invalid(new(&[call("PATCH", Some(&body))])));

    let modify = GmailBatchRequest::message_modify("w2", "me", "w2", &[], &[]);
    assert!(matches!(modify, Err(GmailSendError::InvalidRequest(_))));
}

/// The multipart boundary of a written batch request.
fn boundary(written: &str) -> String {
    let (head, _) = written.split_once("\r\n\r\n").unwrap();
    head.lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-type")
                .then_some(value.trim())
        })
        .and_then(|value| value.strip_prefix("multipart/mixed; boundary="))
        .expect("multipart content type")
        .to_string()
}
