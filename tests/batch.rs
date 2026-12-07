//! # Batch
//!
//! The batch coroutine runs against scripted `multipart/mixed` answers
//! shaped like the ones Google sends, covering the request body, the
//! matching of answers to calls and the per-call errors.

mod scripted;

use std::time::Duration;

use io_gmail::v1::{
    batch::{
        GMAIL_BATCH_MAX_REQUESTS, GmailBatchRequest, GmailBatchResponse, GmailBatchResponseError,
        gmail_batch,
    },
    rest::messages::{GmailMessage, GmailMessageFormat, modify::gmail_message_modify},
    send::{GMAIL_API_BASE, GmailSendError},
};
use secrecy::SecretString;
use serde_json::{Value, json};
use url::Url;

use crate::scripted::{IO, batch_part, batch_response, http_response, json_response, refused, run};

const BOUNDARY: &str = "batch_7Tq1kZ0yAAQ_ABrG3kyLhb0AAAA";

const HEADERS: [&str; 3] = ["From", "Subject", "Date"];

fn auth() -> SecretString {
    SecretString::from("Bearer fake-token")
}

fn metadata_get(id: &str) -> GmailBatchRequest {
    GmailBatchRequest::message_get(id, "me", id, GmailMessageFormat::Metadata, &HEADERS).unwrap()
}

fn message_json(id: &str, labels: &str) -> String {
    format!(
        r#"{{
  "id": "{id}",
  "threadId": "{id}",
  "labelIds": [{labels}],
  "snippet": "Hello",
  "payload": {{
    "partId": "",
    "mimeType": "multipart/alternative",
    "filename": "",
    "headers": [
      {{ "name": "From", "value": "Alice <alice@example.com>" }},
      {{ "name": "Subject", "value": "Hello {id}" }},
      {{ "name": "Date", "value": "Tue, 6 Oct 2026 09:00:00 +0200" }}
    ]
  }},
  "sizeEstimate": 4321,
  "historyId": "987654",
  "internalDate": "1791270000000"
}}"#
    )
}

fn error_json(code: u16, message: &str, reason: &str, status: &str) -> String {
    format!(
        r#"{{
  "error": {{
    "code": {code},
    "message": "{message}",
    "errors": [
      {{
        "message": "{message}",
        "domain": "global",
        "reason": "{reason}"
      }}
    ],
    "status": "{status}"
  }}
}}"#
    )
}

fn close() -> String {
    format!("--{BOUNDARY}--\r\n")
}

/// Splits a written batch request into its multipart boundary and its body.
fn split_written(written: &str) -> (&str, &str) {
    let (head, body) = written.split_once("\r\n\r\n").unwrap();
    let boundary = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-type")
                .then_some(value.trim())
        })
        .and_then(|value| value.strip_prefix("multipart/mixed; boundary="))
        .expect("multipart content type");

    (boundary, body)
}

fn run_batch(
    requests: &[GmailBatchRequest],
    body: &str,
) -> (Vec<GmailBatchResponse<GmailMessage>>, String) {
    let (ret, written) = run(
        gmail_batch::<_, GmailMessage>(IO, &auth(), requests),
        &batch_response(BOUNDARY, body),
    );
    (ret.unwrap(), String::from_utf8(written).unwrap())
}

#[test]
fn writes_one_http_part_per_call() {
    let requests = [metadata_get("18c2f0a1"), metadata_get("18c2f0a2")];
    let body = [
        batch_part(
            BOUNDARY,
            "18c2f0a1",
            "HTTP/1.1 200 OK",
            &message_json("18c2f0a1", ""),
        ),
        batch_part(
            BOUNDARY,
            "18c2f0a2",
            "HTTP/1.1 200 OK",
            &message_json("18c2f0a2", ""),
        ),
        close(),
    ]
    .concat();
    let (_, written) = run_batch(&requests, &body);

    assert!(
        written.starts_with("POST /batch/gmail/v1 HTTP/1.1\r\n"),
        "got: {written}"
    );

    let lower = written.to_ascii_lowercase();
    assert!(
        lower.contains("host: www.googleapis.com\r\n"),
        "got: {written}"
    );
    assert!(
        lower.contains("authorization: bearer fake-token\r\n"),
        "got: {written}"
    );

    let (boundary, body) = split_written(&written);

    let expected = format!(
        "--{boundary}\r\n\
         Content-Type: application/http\r\n\
         Content-ID: <18c2f0a1>\r\n\
         \r\n\
         GET /gmail/v1/users/me/messages/18c2f0a1?format=METADATA&metadataHeaders=From&metadataHeaders=Subject&metadataHeaders=Date HTTP/1.1\r\n\
         \r\n\
         \r\n\
         --{boundary}\r\n\
         Content-Type: application/http\r\n\
         Content-ID: <18c2f0a2>\r\n\
         \r\n\
         GET /gmail/v1/users/me/messages/18c2f0a2?format=METADATA&metadataHeaders=From&metadataHeaders=Subject&metadataHeaders=Date HTTP/1.1\r\n\
         \r\n\
         \r\n\
         --{boundary}--\r\n"
    );
    assert_eq!(body, expected);
}

#[test]
fn reads_every_answer() {
    let requests = [metadata_get("a1"), metadata_get("a2"), metadata_get("a3")];
    let body = [
        batch_part(
            BOUNDARY,
            "a1",
            "HTTP/1.1 200 OK",
            &message_json("a1", r#""INBOX","UNREAD""#),
        ),
        batch_part(
            BOUNDARY,
            "a2",
            "HTTP/1.1 200 OK",
            &message_json("a2", r#""SENT""#),
        ),
        batch_part(
            BOUNDARY,
            "a3",
            "HTTP/1.1 200 OK",
            &message_json("a3", r#""INBOX""#),
        ),
        close(),
    ]
    .concat();
    let (responses, _) = run_batch(&requests, &body);

    assert_eq!(responses.len(), 3);

    for (response, id) in responses.iter().zip(["a1", "a2", "a3"]) {
        assert_eq!(response.id, id);
        assert_eq!(response.status, Some(200));

        let message = response.result.as_ref().unwrap();
        assert_eq!(message.id, id);
        assert_eq!(message.size_estimate, Some(4321));

        let payload = message.payload.as_ref().unwrap();
        assert_eq!(
            payload.header("subject"),
            Some(format!("Hello {id}").as_str())
        );
    }

    let message = responses[0].result.as_ref().unwrap();
    assert_eq!(message.label_ids, ["INBOX", "UNREAD"]);
}

#[test]
fn matches_answers_out_of_order() {
    let requests = [metadata_get("b1"), metadata_get("b2"), metadata_get("b3")];
    let body = [
        batch_part(BOUNDARY, "b3", "HTTP/1.1 200 OK", &message_json("b3", "")),
        batch_part(BOUNDARY, "b1", "HTTP/1.1 200 OK", &message_json("b1", "")),
        batch_part(BOUNDARY, "b2", "HTTP/1.1 200 OK", &message_json("b2", "")),
        close(),
    ]
    .concat();
    let (responses, _) = run_batch(&requests, &body);

    let ids: Vec<_> = responses.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["b1", "b2", "b3"]);

    for response in &responses {
        assert_eq!(response.result.as_ref().unwrap().id, response.id);
    }
}

#[test]
fn keeps_each_call_error() {
    let requests = [
        metadata_get("c1"),
        metadata_get("c2"),
        metadata_get("c3"),
        metadata_get("c4"),
        metadata_get("c5"),
        metadata_get("c6"),
    ];
    let body = [
        batch_part(BOUNDARY, "c1", "HTTP/1.1 200 OK", &message_json("c1", "")),
        batch_part(
            BOUNDARY,
            "c2",
            "HTTP/1.1 404 Not Found",
            &error_json(
                404,
                "Requested entity was not found.",
                "notFound",
                "NOT_FOUND",
            ),
        ),
        batch_part(
            BOUNDARY,
            "c3",
            "HTTP/1.1 429 Too Many Requests",
            &error_json(
                429,
                "Too many concurrent requests for user",
                "rateLimitExceeded",
                "RESOURCE_EXHAUSTED",
            ),
        ),
        batch_part(
            BOUNDARY,
            "c4",
            "HTTP/1.1 403 Forbidden",
            &error_json(
                403,
                "Rate Limit Exceeded",
                "rateLimitExceeded",
                "PERMISSION_DENIED",
            ),
        ),
        batch_part(
            BOUNDARY,
            "c5",
            "HTTP/1.1 403 Forbidden",
            &error_json(
                403,
                "Daily Limit Exceeded",
                "dailyLimitExceeded",
                "PERMISSION_DENIED",
            ),
        ),
        close(),
    ]
    .concat();
    let (responses, _) = run_batch(&requests, &body);

    assert_eq!(responses.len(), 6);
    assert!(responses[0].result.is_ok());

    let err = |i: usize| -> &GmailBatchResponseError { responses[i].result.as_ref().unwrap_err() };

    assert_eq!(responses[1].status, Some(404));
    assert!(err(1).is_not_found());
    assert!(!err(1).is_retryable());
    assert_eq!(err(1).api().unwrap().reasons, ["notFound"]);
    assert_eq!(
        err(1).api().unwrap().message,
        "Requested entity was not found."
    );

    assert_eq!(responses[2].status, Some(429));
    assert!(err(2).is_rate_limited());
    assert!(err(2).is_retryable());
    assert_eq!(
        err(2).api().unwrap().google_status.as_deref(),
        Some("RESOURCE_EXHAUSTED")
    );

    assert_eq!(responses[3].status, Some(403));
    assert!(err(3).is_rate_limited());
    assert!(err(3).is_retryable());
    assert!(err(3).api().unwrap().has_reason("rateLimitExceeded"));

    assert_eq!(responses[4].status, Some(403));
    assert!(!err(4).is_rate_limited());
    assert!(!err(4).is_retryable());

    assert_eq!(responses[5].status, None);
    assert!(matches!(err(5), GmailBatchResponseError::Missing));
    assert!(err(5).is_retryable());
}

/// Each part of a batch knows the method of its own call: a GET part
/// answered 503 is worth sending again, a delete or a modify part answered
/// 503 is not, since it may have landed.
#[test]
fn a_5xx_part_is_worth_sending_again_only_to_a_safe_method() {
    let starred = ["STARRED".to_string()];
    let requests = [
        metadata_get("c1"),
        GmailBatchRequest::message_delete("c2", "me", "m2").unwrap(),
        GmailBatchRequest::message_modify("c3", "me", "m3", &starred, &[]).unwrap(),
    ];
    let unavailable = error_json(503, "Backend Error", "backendError", "UNAVAILABLE");
    let body = [
        batch_part(
            BOUNDARY,
            "c1",
            "HTTP/1.1 503 Service Unavailable",
            &unavailable,
        ),
        batch_part(
            BOUNDARY,
            "c2",
            "HTTP/1.1 503 Service Unavailable",
            &unavailable,
        ),
        batch_part(
            BOUNDARY,
            "c3",
            "HTTP/1.1 503 Service Unavailable",
            &unavailable,
        ),
        close(),
    ]
    .concat();
    let (responses, _) = run_batch(&requests, &body);

    let err = |i: usize| -> &GmailBatchResponseError { responses[i].result.as_ref().unwrap_err() };

    assert_eq!(err(0).api().unwrap().method, "GET");
    assert!(err(0).is_retryable());
    assert_eq!(err(1).api().unwrap().method, "DELETE");
    assert!(!err(1).is_retryable());
    assert_eq!(err(2).api().unwrap().method, "POST");
    assert!(!err(2).is_retryable());
}

#[test]
fn reads_bare_lf_answers() {
    let requests = [metadata_get("d1"), metadata_get("d2")];
    let body = [
        batch_part(BOUNDARY, "d2", "HTTP/1.1 200 OK", &message_json("d2", "")),
        batch_part(
            BOUNDARY,
            "d1",
            "HTTP/1.1 404 Not Found",
            &error_json(
                404,
                "Requested entity was not found.",
                "notFound",
                "NOT_FOUND",
            ),
        ),
        close(),
    ]
    .concat()
    .replace("\r\n", "\n");
    let (responses, _) = run_batch(&requests, &body);

    assert!(responses[0].result.as_ref().unwrap_err().is_not_found());
    assert_eq!(responses[1].result.as_ref().unwrap().id, "d2");
}

#[test]
fn reads_quoted_boundary_and_preamble() {
    let requests = [metadata_get("e1")];
    let body = [
        "This is a preamble.\r\n".to_string(),
        batch_part(BOUNDARY, "e1", "HTTP/1.1 200 OK", &message_json("e1", "")),
        close(),
        "an epilogue\r\n".to_string(),
    ]
    .concat();

    let content_type = format!("multipart/mixed; boundary=\"{BOUNDARY}\"");
    let response = http_response(
        "HTTP/1.1 200 OK",
        &[("Content-Type", &content_type)],
        body.as_bytes(),
    );

    let (ret, _) = run(
        gmail_batch::<_, GmailMessage>(IO, &auth(), &requests),
        &response,
    );
    let responses = ret.unwrap();

    assert_eq!(responses[0].result.as_ref().unwrap().id, "e1");
}

#[test]
fn reads_any_get_call() {
    let url = Url::parse(GMAIL_API_BASE)
        .unwrap()
        .join("users/me/labels/INBOX")
        .unwrap();
    let requests = [GmailBatchRequest::get("label", &url)];
    let body = [
        batch_part(
            BOUNDARY,
            "label",
            "HTTP/1.1 200 OK",
            r#"{"id":"INBOX","name":"INBOX","type":"system","messagesTotal":12}"#,
        ),
        close(),
    ]
    .concat();

    let (ret, written) = run(
        gmail_batch::<_, serde_json::Value>(IO, &auth(), &requests),
        &batch_response(BOUNDARY, &body),
    );
    let responses = ret.unwrap();

    let written = String::from_utf8(written).unwrap();
    assert!(
        written.contains("GET /gmail/v1/users/me/labels/INBOX HTTP/1.1\r\n"),
        "got: {written}"
    );
    assert_eq!(responses[0].result.as_ref().unwrap()["messagesTotal"], 12);
}

#[test]
fn drops_the_fragment_of_a_get_call() {
    let url = Url::parse(GMAIL_API_BASE)
        .unwrap()
        .join("users/me/labels?fields=labels#frag")
        .unwrap();
    let request = GmailBatchRequest::get("label", &url);

    assert_eq!(request.path, "/gmail/v1/users/me/labels?fields=labels");
}

#[test]
fn stops_reading_parts_past_twice_the_calls() {
    let requests = [metadata_get("j1")];
    let stray = |id| batch_part(BOUNDARY, id, "HTTP/1.1 200 OK", "{}");
    let answer = batch_part(BOUNDARY, "j1", "HTTP/1.1 200 OK", &message_json("j1", ""));

    let body = [stray("x1"), answer.clone(), close()].concat();
    let (responses, _) = run_batch(&requests, &body);

    assert_eq!(responses[0].result.as_ref().unwrap().id, "j1");

    let body = [stray("x1"), stray("x2"), answer, close()].concat();
    let (responses, _) = run_batch(&requests, &body);

    assert_eq!(responses[0].status, None);
    assert!(matches!(
        responses[0].result,
        Err(GmailBatchResponseError::Missing)
    ));
}

#[test]
fn keeps_each_call_retry_delay() {
    let requests = [metadata_get("n1"), metadata_get("n2")];
    let throttled = error_json(429, "Too many requests", "rateLimitExceeded", "UNAVAILABLE");
    let body = [
        batch_part(
            BOUNDARY,
            "n1",
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 30",
            &throttled,
        ),
        batch_part(BOUNDARY, "n2", "HTTP/1.1 429 Too Many Requests", &throttled),
        close(),
    ]
    .concat();
    let (responses, _) = run_batch(&requests, &body);
    let retry_after = |i: usize| responses[i].result.as_ref().unwrap_err().retry_after();

    assert_eq!(retry_after(0), Some(Duration::from_secs(30)));
    assert_eq!(retry_after(1), None);
}

#[test]
fn surfaces_outer_errors() {
    let response = json_response(
        "HTTP/1.1 401 Unauthorized",
        &error_json(
            401,
            "Request had invalid authentication credentials.",
            "authError",
            "UNAUTHENTICATED",
        ),
    );
    let (ret, _) = run(
        gmail_batch::<_, GmailMessage>(IO, &auth(), &[metadata_get("f1")]),
        &response,
    );
    let err = ret.unwrap_err();

    assert_eq!(err.status(), Some(401));
    assert_eq!(err.api().unwrap().reasons, ["authError"]);
}

#[test]
fn refuses_non_multipart_answers() {
    let response = json_response("HTTP/1.1 200 OK", "{}");
    let (ret, _) = run(
        gmail_batch::<_, GmailMessage>(IO, &auth(), &[metadata_get("g1")]),
        &response,
    );

    assert!(matches!(ret.unwrap_err(), GmailSendError::ParseResponse(_)));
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

fn message_writes() -> [GmailBatchRequest; 5] {
    let starred = ["STARRED".to_string()];

    [
        GmailBatchRequest::message_modify("m1", "me", "m1", &starred, &[]).unwrap(),
        GmailBatchRequest::message_delete("m2", "me", "m2").unwrap(),
        GmailBatchRequest::message_delete("m3", "me", "m3").unwrap(),
        GmailBatchRequest::message_trash("m4", "me", "m4").unwrap(),
        GmailBatchRequest::message_untrash("m5", "me", "m5").unwrap(),
    ]
}

#[test]
fn writes_message_writes() {
    let starred = ["STARRED".to_string()];
    let response = json_response("HTTP/1.1 200 OK", &message_json("m1", ""));
    let (_, written) = run(
        gmail_message_modify(IO, &auth(), "me", "m1", &starred, &[]),
        &response,
    );
    let written = String::from_utf8(written).unwrap();
    let (_, json) = written.split_once("\r\n\r\n").unwrap();

    let (_, written) = run(
        gmail_batch::<_, Value>(IO, &auth(), &message_writes()),
        &batch_response(BOUNDARY, &close()),
    );
    let written = String::from_utf8(written).unwrap();
    let (boundary, body) = split_written(&written);

    let len = json.len();
    let expected = format!(
        "--{boundary}\r\n\
         Content-Type: application/http\r\n\
         Content-ID: <m1>\r\n\
         \r\n\
         POST /gmail/v1/users/me/messages/m1/modify HTTP/1.1\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {len}\r\n\
         \r\n\
         {json}\r\n\
         --{boundary}\r\n\
         Content-Type: application/http\r\n\
         Content-ID: <m2>\r\n\
         \r\n\
         DELETE /gmail/v1/users/me/messages/m2 HTTP/1.1\r\n\
         Content-Length: 0\r\n\
         \r\n\
         \r\n\
         --{boundary}\r\n\
         Content-Type: application/http\r\n\
         Content-ID: <m3>\r\n\
         \r\n\
         DELETE /gmail/v1/users/me/messages/m3 HTTP/1.1\r\n\
         Content-Length: 0\r\n\
         \r\n\
         \r\n\
         --{boundary}\r\n\
         Content-Type: application/http\r\n\
         Content-ID: <m4>\r\n\
         \r\n\
         POST /gmail/v1/users/me/messages/m4/trash HTTP/1.1\r\n\
         Content-Length: 0\r\n\
         \r\n\
         \r\n\
         --{boundary}\r\n\
         Content-Type: application/http\r\n\
         Content-ID: <m5>\r\n\
         \r\n\
         POST /gmail/v1/users/me/messages/m5/untrash HTTP/1.1\r\n\
         Content-Length: 0\r\n\
         \r\n\
         \r\n\
         --{boundary}--\r\n"
    );

    assert_eq!(json, r#"{"addLabelIds":["STARRED"],"removeLabelIds":[]}"#);
    assert_eq!(body, expected);
}

#[test]
fn reads_an_answer_per_write() {
    let not_found = error_json(
        404,
        "Requested entity was not found.",
        "notFound",
        "NOT_FOUND",
    );
    let body = [
        batch_part(
            BOUNDARY,
            "m1",
            "HTTP/1.1 200 OK",
            &message_json("m1", r#""INBOX","STARRED""#),
        ),
        batch_part(BOUNDARY, "m2", "HTTP/1.1 404 Not Found", &not_found),
        format!(
            "--{BOUNDARY}\r\n\
             Content-Type: application/http\r\n\
             Content-ID: <response-m3>\r\n\
             \r\n\
             HTTP/1.1 204 No Content\r\n\
             \r\n\
             \r\n"
        ),
        batch_part(
            BOUNDARY,
            "m4",
            "HTTP/1.1 200 OK",
            &message_json("m4", r#""TRASH""#),
        ),
        batch_part(
            BOUNDARY,
            "m5",
            "HTTP/1.1 200 OK",
            &message_json("m5", r#""INBOX""#),
        ),
        close(),
    ]
    .concat();

    let (ret, _) = run(
        gmail_batch::<_, Value>(IO, &auth(), &message_writes()),
        &batch_response(BOUNDARY, &body),
    );
    let responses = ret.unwrap();

    let statuses: Vec<_> = responses.iter().map(|r| r.status).collect();
    assert_eq!(
        statuses,
        [Some(200), Some(404), Some(204), Some(200), Some(200)]
    );

    let labels = &responses[0].result.as_ref().unwrap()["labelIds"];
    assert_eq!(*labels, json!(["INBOX", "STARRED"]));

    let err = responses[1].result.as_ref().unwrap_err();
    assert!(matches!(err, GmailBatchResponseError::Api(_)));
    assert_eq!(err.status(), Some(404));
    assert!(err.is_not_found());

    assert_eq!(*responses[2].result.as_ref().unwrap(), json!({}));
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
    let coroutine = gmail_batch::<_, Value>(IO, &auth, &patch);
    let (_, written) = run(coroutine, &batch_response(BOUNDARY, &close()));
    let written = String::from_utf8(written).unwrap();
    let (boundary, _) = split_written(&written);
    let body = format!("{{\"name\":\"\r\n--{boundary}--\r\n\"}}");
    assert!(invalid(new(&[call("PATCH", Some(&body))])));

    let modify = GmailBatchRequest::message_modify("w2", "me", "w2", &[], &[]);
    assert!(matches!(modify, Err(GmailSendError::InvalidRequest(_))));
}

/// The `Debug` of a batch call shows the length of its body, never the
/// body, which may carry a whole message.
#[test]
fn a_batch_call_keeps_its_body_out_of_its_debug_output() {
    let call = GmailBatchRequest {
        id: "c1".into(),
        method: "POST".into(),
        path: "/gmail/v1/users/me/messages/send".into(),
        body: Some(br#"{"raw":"PRIVATE-CONTENT"}"#.to_vec()),
    };
    let debug = format!("{call:?}");

    assert!(!debug.contains("PRIVATE"), "{debug}");
    assert!(debug.contains("25 bytes"), "{debug}");
}
