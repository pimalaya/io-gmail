//! # Coroutines
//!
//! Every coroutine runs against a scripted in-memory HTTP response,
//! covering request shape, response parsing and error surfacing.

mod scripted;

use std::time::Duration;

use io_gmail::v1::{
    rest::{
        history::{
            GmailHistoryType,
            list::{GmailHistoryListParams, gmail_history_list},
        },
        labels::{
            GmailLabel, GmailLabelListVisibility, GmailLabelType, create::gmail_label_create,
            delete::gmail_label_delete, list::gmail_label_list, patch::gmail_label_patch,
            update::gmail_label_update,
        },
        messages::{
            GmailMessageListVisibility, decode_raw, encode_raw,
            list::{GmailMessageListParams, gmail_message_list},
        },
        settings::{
            GmailAutoForwarding, GmailDisposition, GmailExpungeBehavior, GmailImapSettings,
            GmailPopAccessWindow, GmailPopSettings, GmailVerificationStatus,
            filters::{GmailFilter, GmailFilterSizeComparison},
            forwarding_addresses::GmailForwardingAddress,
            send_as::{GmailSecurityMode, GmailSendAs, GmailSmtpMsa},
        },
        users::get_profile::gmail_profile_get,
    },
    send::{
        GmailApiError, GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send,
        parse_api_error,
    },
};
use io_http::{
    coroutine::HttpSendError, rfc9110::request::HttpRequest, rfc9112::send::Http11SendError,
};
use secrecy::SecretString;
use serde_json::Value;

use crate::scripted::{
    IO, empty_response, fail, http_response, json_response, ok, refused, run, script, send,
    send_with,
};

fn auth() -> SecretString {
    SecretString::from("Bearer fake-token")
}

#[test]
fn gets_profile() {
    let response = json_response(
        "HTTP/1.1 200 OK",
        r#"{"emailAddress":"me@example.com","messagesTotal":12,"threadsTotal":8}"#,
    );
    let (ret, _) = run(gmail_profile_get(IO, &auth(), "me"), &response);
    let out = ret.unwrap();

    assert_eq!(out.email_address, "me@example.com");
    assert_eq!(out.messages_total, Some(12));
}

#[test]
fn lists_labels() {
    let response = json_response(
        "HTTP/1.1 200 OK",
        r#"{"labels":[{"id":"INBOX","name":"INBOX","type":"system"}]}"#,
    );
    let (ret, _) = run(gmail_label_list(IO, &auth(), "me"), &response);
    let out = ret.unwrap();

    assert_eq!(out.labels.len(), 1);
    assert_eq!(out.labels[0].id, "INBOX");
}

#[test]
fn creates_label_with_visibilities() {
    let response = json_response(
        "HTTP/1.1 200 OK",
        r#"{"id":"Label_1","name":"todo","type":"user"}"#,
    );
    let label = GmailLabel {
        name: "todo".into(),
        label_list_visibility: Some(GmailLabelListVisibility::LabelShow),
        message_list_visibility: Some(GmailMessageListVisibility::Show),
        ..Default::default()
    };
    let (ret, written) = run(gmail_label_create(IO, &auth(), "me", &label), &response);

    assert_eq!(ret.unwrap().id, "Label_1");

    let request = String::from_utf8_lossy(&written);
    assert!(
        request.contains("\"labelListVisibility\":\"labelShow\""),
        "got: {request}"
    );
    assert!(
        request.contains("\"messageListVisibility\":\"show\""),
        "got: {request}"
    );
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
fn updates_label_with_patch() {
    let response = json_response(
        "HTTP/1.1 200 OK",
        r#"{"id":"Label_1","name":"renamed","type":"user"}"#,
    );
    let label = GmailLabel {
        id: "Label_1".into(),
        name: "renamed".into(),
        ..Default::default()
    };
    let (ret, written) = run(gmail_label_patch(IO, &auth(), "me", &label), &response);

    assert_eq!(ret.unwrap().name, "renamed");

    let request = String::from_utf8_lossy(&written);
    assert!(
        request.starts_with("PATCH /gmail/v1/users/me/labels/Label_1"),
        "got: {request}"
    );
}

#[test]
fn deletes_label() {
    let response = empty_response("HTTP/1.1 204 No Content");
    let (ret, written) = run(gmail_label_delete(IO, &auth(), "me", "Label_1"), &response);

    ret.unwrap();

    let request = String::from_utf8_lossy(&written);
    assert!(
        request.starts_with("DELETE /gmail/v1/users/me/labels/Label_1"),
        "got: {request}"
    );
}

#[test]
fn surfaces_api_errors() {
    let response = json_response(
        "HTTP/1.1 403 Forbidden",
        r#"{"error":{"code":403,"message":"insufficient permissions"}}"#,
    );
    let (ret, _) = run(gmail_label_list(IO, &auth(), "me"), &response);

    match ret.unwrap_err() {
        GmailSendError::Api(err) => {
            assert_eq!(err.status, 403);
            assert_eq!(err.message, "insufficient permissions");
        }
        err => panic!("unexpected error: {err}"),
    }
}

#[test]
fn parses_error_envelope() {
    let (status, message) =
        parse_api_error(400, br#"{"error":{"code":401,"message":"bad token"}}"#);
    assert_eq!(status, 401);
    assert_eq!(message, "bad token");
}

#[test]
fn falls_back_when_message_missing() {
    let (status, message) = parse_api_error(403, br#"{"error":{"code":403}}"#);
    assert_eq!(status, 403);
    assert_eq!(message, "unknown Gmail API error");
}

#[test]
fn handles_non_json_error_body() {
    let (status, message) = parse_api_error(502, b"upstream failure");
    assert_eq!(status, 502);
    assert_eq!(message, "upstream failure");
}

#[test]
fn summarizes_non_json_error_bodies() {
    let page = format!(
        "<html><head><title>502 Bad Gateway</title></head><body>{}</body></html>",
        "<p>upstream failure</p>".repeat(1000)
    );
    let (_, message) = parse_api_error(502, page.as_bytes());
    assert_eq!(message, "502 Bad Gateway");

    let (_, message) = parse_api_error(502, b"<p>upstream\n  <b>failure</b></p>");
    assert_eq!(message, "upstream failure");

    let (_, message) = parse_api_error(502, "x".repeat(10_000).as_bytes());
    assert_eq!(message, format!("{}…", "x".repeat(200)));
}

#[test]
fn reads_label_values_it_does_not_know() {
    let response = json_response(
        "HTTP/1.1 200 OK",
        r#"{"labels":[{"id":"Label_1","name":"todo","type":"shared","messageListVisibility":"dim","labelListVisibility":"labelShowIfStarred"}]}"#,
    );
    let (ret, _) = run(gmail_label_list(IO, &auth(), "me"), &response);
    let label = &ret.unwrap().labels[0];

    assert_eq!(label.id, "Label_1");
    assert_eq!(label.label_type, Some(GmailLabelType::Unknown));
    assert_eq!(
        label.message_list_visibility,
        Some(GmailMessageListVisibility::Unknown)
    );
    assert_eq!(
        label.label_list_visibility,
        Some(GmailLabelListVisibility::Unknown)
    );
}

#[test]
fn reads_setting_values_it_does_not_know() {
    let forwarding = r#"{"enabled":true,"disposition":"snooze"}"#;
    let forwarding: GmailAutoForwarding = serde_json::from_str(forwarding).unwrap();
    assert_eq!(forwarding.disposition, Some(GmailDisposition::Unknown));

    let imap = r#"{"enabled":true,"expungeBehavior":"shred"}"#;
    let imap: GmailImapSettings = serde_json::from_str(imap).unwrap();
    assert_eq!(imap.expunge_behavior, Some(GmailExpungeBehavior::Unknown));

    let pop = r#"{"accessWindow":"lastWeek","disposition":"snooze"}"#;
    let pop: GmailPopSettings = serde_json::from_str(pop).unwrap();
    assert_eq!(pop.access_window, Some(GmailPopAccessWindow::Unknown));
    assert_eq!(pop.disposition, Some(GmailDisposition::Unknown));

    let address = r#"{"forwardingEmail":"a@example.com","verificationStatus":"revoked"}"#;
    let address: GmailForwardingAddress = serde_json::from_str(address).unwrap();
    assert_eq!(
        address.verification_status,
        Some(GmailVerificationStatus::Unknown)
    );

    let send_as = r#"{"sendAsEmail":"a@example.com","smtpMsa":{"host":"smtp.example.com","port":587,"securityMode":"quic"}}"#;
    let send_as: GmailSendAs = serde_json::from_str(send_as).unwrap();
    assert_eq!(
        send_as.smtp_msa.unwrap().security_mode,
        Some(GmailSecurityMode::Unknown)
    );

    let filter = r#"{"id":"f1","criteria":{"size":10,"sizeComparison":"equal"}}"#;
    let filter: GmailFilter = serde_json::from_str(filter).unwrap();
    assert_eq!(
        filter.criteria.unwrap().size_comparison,
        Some(GmailFilterSizeComparison::Unknown)
    );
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

/// The header wins over the envelope; its date form is not read.
#[test]
fn keeps_the_delay_to_retry_after() {
    let status = "HTTP/1.1 429 Too Many Requests";
    let plain = br#"{"error":{"code":429,"message":"slow down"}}"#;
    let info = br#"{"error":{"code":429,"message":"slow down","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"1.5s"}]}}"#;
    let retry_after = |headers: &[(&str, &str)], body: &[u8]| {
        api_error(&http_response(status, headers, body)).retry_after()
    };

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

#[test]
fn round_trips_raw_messages() {
    let raw = b"Subject: test\r\n\r\nhello";
    assert_eq!(decode_raw(&encode_raw(raw)).unwrap(), raw);
}

#[test]
fn decodes_padded_and_wrapped_raw_messages() {
    assert_eq!(decode_raw("SGVsbG8=").unwrap(), b"Hello");
    assert_eq!(decode_raw("SGVs\nbG8=\r\n").unwrap(), b"Hello");
}

/// `+` and `/` belong to the standard alphabet, not base64url.
#[test]
fn refuses_raw_messages_outside_base64url() {
    assert!(decode_raw("Pz8+Pz8/").is_err());
    assert!(decode_raw("SGVs!bG8").is_err());
}

fn api_error(response: &[u8]) -> GmailSendError {
    let (ret, _) = run(gmail_label_list(IO, &auth(), "me"), response);
    ret.unwrap_err()
}

#[test]
fn keeps_google_error_codes() {
    let response = json_response(
        "HTTP/1.1 403 Forbidden",
        r#"{
  "error": {
    "code": 403,
    "message": "Quota exceeded for quota metric 'Total Query Cost' and limit 'Units per minute per user' of service 'gmail.googleapis.com' for consumer 'project_number:123456789'.",
    "errors": [
      {
        "message": "Quota exceeded for quota metric 'Total Query Cost' and limit 'Units per minute per user' of service 'gmail.googleapis.com' for consumer 'project_number:123456789'.",
        "domain": "usageLimits",
        "reason": "rateLimitExceeded"
      }
    ],
    "status": "PERMISSION_DENIED",
    "details": [
      {
        "@type": "type.googleapis.com/google.rpc.ErrorInfo",
        "reason": "RATE_LIMIT_EXCEEDED",
        "domain": "googleapis.com",
        "metadata": {
          "quota_limit": "UnitsPerMinutePerUser",
          "service": "gmail.googleapis.com",
          "consumer": "projects/123456789"
        }
      }
    ]
  }
}"#,
    );
    let err = api_error(&response);
    let api = err.api().unwrap();

    assert_eq!(api.status, 403);
    assert_eq!(api.reasons, ["rateLimitExceeded"]);
    assert_eq!(api.google_status.as_deref(), Some("PERMISSION_DENIED"));
    assert_eq!(api.detail_reasons, ["RATE_LIMIT_EXCEEDED"]);
    assert!(err.is_rate_limited());
    assert!(err.is_retryable());
    assert!(!err.is_not_found());
}

#[test]
fn tells_rate_limits_from_daily_quota() {
    let error = |status_line: &str, code: u16, reason: &str, status: &str| {
        api_error(&json_response(
            status_line,
            &format!(
                r#"{{"error":{{"code":{code},"message":"limited","errors":[{{"domain":"usageLimits","reason":"{reason}","message":"limited"}}],"status":"{status}"}}}}"#
            ),
        ))
    };

    let user = error(
        "HTTP/1.1 403 Forbidden",
        403,
        "userRateLimitExceeded",
        "PERMISSION_DENIED",
    );
    assert!(user.is_rate_limited());

    let quota = error(
        "HTTP/1.1 403 Forbidden",
        403,
        "quotaExceeded",
        "PERMISSION_DENIED",
    );
    assert!(quota.is_rate_limited());

    let concurrent = error(
        "HTTP/1.1 429 Too Many Requests",
        429,
        "rateLimitExceeded",
        "RESOURCE_EXHAUSTED",
    );
    assert!(concurrent.is_rate_limited());

    let daily = error(
        "HTTP/1.1 403 Forbidden",
        403,
        "dailyLimitExceeded",
        "PERMISSION_DENIED",
    );
    assert!(daily.api().unwrap().has_reason("dailyLimitExceeded"));
    assert!(!daily.is_rate_limited());
    assert!(!daily.is_retryable());

    let denied = error(
        "HTTP/1.1 403 Forbidden",
        403,
        "insufficientPermissions",
        "PERMISSION_DENIED",
    );
    assert!(!denied.is_rate_limited());

    let details_only = api_error(&json_response(
        "HTTP/1.1 403 Forbidden",
        r#"{"error":{"code":403,"message":"limited","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"RATE_LIMIT_EXCEEDED"}]}}"#,
    ));
    assert!(details_only.is_rate_limited());

    let unavailable = api_error(&json_response(
        "HTTP/1.1 503 Service Unavailable",
        r#"{"error":{"code":503,"message":"The service is currently unavailable.","status":"UNAVAILABLE"}}"#,
    ));
    assert!(!unavailable.is_rate_limited());
    assert!(unavailable.is_retryable());
}

/// A 5xx may follow a write that landed: only a safe method is worth
/// sending again on it, while a rate limit is worth it for any method.
#[test]
fn a_5xx_is_worth_sending_again_only_to_a_safe_method() {
    let unavailable = || {
        json_response(
            "HTTP/1.1 503 Service Unavailable",
            r#"{"error":{"code":503,"message":"backend error"}}"#,
        )
    };

    let (ret, _) = run(gmail_label_list(IO, &auth(), "me"), &unavailable());
    let err = ret.unwrap_err();
    assert_eq!(err.api().unwrap().method, "GET");
    assert!(err.is_retryable());

    let (ret, _) = run(
        gmail_label_delete(IO, &auth(), "me", "Label_1"),
        &unavailable(),
    );
    let err = ret.unwrap_err();
    assert_eq!(err.api().unwrap().method, "DELETE");
    assert!(!err.is_retryable());

    let throttled = json_response(
        "HTTP/1.1 429 Too Many Requests",
        r#"{"error":{"code":429,"message":"slow down","status":"RESOURCE_EXHAUSTED"}}"#,
    );
    let (ret, _) = run(gmail_label_delete(IO, &auth(), "me", "Label_1"), &throttled);
    assert!(ret.unwrap_err().is_retryable());

    let parsed = GmailApiError::parse(503, b"");
    assert!(parsed.method.is_empty());
    assert!(!parsed.is_retryable());
}

#[test]
fn lists_account_messages() {
    let response = json_response(
        "HTTP/1.1 200 OK",
        r#"{"messages":[{"id":"18c2f0a1","threadId":"18c2f0a0"},{"id":"18c2f09f","threadId":"18c2f09f"}],"nextPageToken":"page-2","resultSizeEstimate":1000}"#,
    );
    let params = GmailMessageListParams {
        max_results: Some(500),
        page_token: Some("page-1"),
        include_spam_trash: true,
        ..Default::default()
    };
    let (ret, written) = run(gmail_message_list(IO, &auth(), "me", &params), &response);
    let out = ret.unwrap();

    let request = String::from_utf8_lossy(&written);
    assert!(
        request.starts_with(
            "GET /gmail/v1/users/me/messages?maxResults=500&pageToken=page-1&includeSpamTrash=true HTTP/1.1\r\n"
        ),
        "got: {request}"
    );

    assert_eq!(out.messages.len(), 2);
    assert_eq!(out.messages[0].id, "18c2f0a1");
    assert_eq!(out.messages[0].thread_id.as_deref(), Some("18c2f0a0"));
    assert_eq!(out.next_page_token.as_deref(), Some("page-2"));
}

/// A listing with no parameter set keeps the bare `?` of its URL.
#[test]
fn lists_messages_without_parameters_on_a_bare_query() {
    let response = json_response("HTTP/1.1 200 OK", r#"{"resultSizeEstimate":0}"#);
    let params = GmailMessageListParams::default();
    let (ret, written) = run(gmail_message_list(IO, &auth(), "me", &params), &response);

    let request = String::from_utf8_lossy(&written);
    assert!(
        request.starts_with("GET /gmail/v1/users/me/messages? HTTP/1.1\r\n"),
        "got: {request}"
    );

    assert!(ret.unwrap().messages.is_empty());
}

#[test]
fn lists_account_history() {
    let response = json_response(
        "HTTP/1.1 200 OK",
        r#"{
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
}"#,
    );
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
    let (ret, written) = run(gmail_history_list(IO, &auth(), "me", &params), &response);
    let out = ret.unwrap();

    let request = String::from_utf8_lossy(&written);
    assert!(
        request.starts_with(
            "GET /gmail/v1/users/me/history?startHistoryId=1234&historyTypes=messageAdded&historyTypes=messageDeleted&historyTypes=labelAdded&historyTypes=labelRemoved&maxResults=500 HTTP/1.1\r\n"
        ),
        "got: {request}"
    );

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
fn tells_expired_history_cursor() {
    let response = json_response(
        "HTTP/1.1 404 Not Found",
        r#"{"error":{"code":404,"message":"Requested entity was not found.","errors":[{"message":"Requested entity was not found.","domain":"global","reason":"notFound"}],"status":"NOT_FOUND"}}"#,
    );
    let params = GmailHistoryListParams {
        start_history_id: "1",
        ..Default::default()
    };
    let (ret, _) = run(gmail_history_list(IO, &auth(), "me", &params), &response);
    let err = ret.unwrap_err();

    assert!(err.is_history_expired());
    assert!(err.is_not_found());
    assert!(!err.is_retryable());
    assert_eq!(
        err.api().unwrap().google_status.as_deref(),
        Some("NOT_FOUND")
    );
}

/// A request the layer refuses before any byte of it was sent (a method
/// that is no token, a scheme it does not speak) is no failure of the
/// exchange: `http_send_error` gives `None` for it.
#[cfg(feature = "std")]
#[test]
fn http_send_error_is_none_for_a_refusal() {
    use io_gmail::v1::{
        batch::{GmailBatchRequest, gmail_batch_with_url},
        client::error::GmailClientError,
    };
    use url::Url;

    let url = Url::parse("https://gmail.googleapis.com/gmail/v1/users/me/profile").unwrap();
    let request = gmail_request(&auth(), "GE T", url).unwrap();
    let (sent, _) = run(gmail_send::<_, Value>(IO, request), &[]);
    let err = GmailClientError::from(sent.unwrap_err());
    assert!(err.http_send_error().is_none(), "{err:?}");

    let url = Url::parse("ftp://gmail.googleapis.com/batch/gmail/v1").unwrap();
    let requests = [GmailBatchRequest::message_delete("d1", "me", "m1").unwrap()];
    let auth = auth();
    let batch = gmail_batch_with_url::<_, Value>(IO, &auth, url, &requests);
    let (sent, _) = run(batch, &[]);
    let err = GmailClientError::from(sent.unwrap_err());
    assert!(err.http_send_error().is_none(), "{err:?}");
}

/// A GET request of the Gmail API at `path`.
fn get(path: &[&str]) -> HttpRequest {
    let auth = SecretString::from("Bearer fake-token");
    let url = gmail_api_url(path).unwrap();
    gmail_request(&auth, "GET", url).unwrap()
}

#[test]
fn empty_and_dot_segments_are_refused() {
    for id in ["", ".", ".."] {
        let result = gmail_api_url(&["users", "me", "labels", id]);

        assert!(
            matches!(result, Err(GmailSendError::InvalidRequest(_))),
            "id {id:?} got: {result:?}"
        );
    }
}

#[test]
fn segments_the_url_would_alter_are_refused() {
    for id in [".\t.", "\n..", "Label\t_1", "Label_1\r\n"] {
        let result = gmail_api_url(&["users", "me", "labels", id]);

        assert!(
            matches!(result, Err(GmailSendError::InvalidRequest(_))),
            "id {id:?} got: {result:?}"
        );
    }
}

#[test]
fn each_segment_stays_one_path_segment() {
    let url = gmail_api_url(&["users", "me", "labels", "Label_1?x=1#f/../2"]).unwrap();

    assert_eq!(
        url.as_str(),
        "https://gmail.googleapis.com/gmail/v1/users/me/labels/Label_1%3Fx=1%23f%2F..%2F2"
    );
    assert_eq!(url.query(), None);
    assert_eq!(url.fragment(), None);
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

/// The token is checked where the request is built, before anything
/// is asked.
#[test]
fn token_holding_a_control_character_is_refused() {
    let auth = SecretString::from("Bearer fake\r\nX-Injected: 1");
    let url = gmail_api_url(&["users", "me", "profile"]).unwrap();
    let result = gmail_request(&auth, "GET", url);

    assert!(matches!(result, Err(GmailSendError::InvalidRequest(_))));
}

/// The `Debug` of an SMTP relay never shows its password, and says
/// whether it holds one.
#[test]
fn smtp_msa_keeps_its_password_out_of_its_debug_output() {
    let msa = GmailSmtpMsa {
        host: String::from("smtp.example.com"),
        port: 587,
        username: Some(String::from("alice")),
        password: Some(String::from("hunter2")),
        security_mode: None,
    };
    let debug = format!("{msa:?}");

    assert!(!debug.contains("hunter2"), "{debug}");
    assert!(debug.contains("[REDACTED]"), "{debug}");
    assert!(debug.contains("smtp.example.com"), "{debug}");
}
