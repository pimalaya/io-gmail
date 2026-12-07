//! # History poll
//!
//! Each round runs against a scripted host answering one canned response
//! per request, covering what it reports, where it starts from and how it
//! fails.

mod scripted;

use io_gmail::v1::history_poll::{
    GMAIL_HISTORY_POLL_MAX_PAGES, GmailHistoryPollError, GmailHistoryPollEvent, gmail_history_poll,
};
use io_http::{
    coroutine::HttpOutput,
    rfc9110::{request::HttpRequest, response::HttpResponse},
};
use secrecy::SecretString;

use crate::scripted::{IO, Run, json, refused, script, wire};

fn auth() -> SecretString {
    SecretString::from("Bearer fake-token")
}

/// Runs one round over `INBOX` from `history_id` against `responses`.
fn round(
    history_id: Option<&str>,
    responses: Vec<HttpResponse>,
) -> Run<Result<GmailHistoryPollEvent, GmailHistoryPollError>> {
    let auth = auth();
    let replies = responses
        .into_iter()
        .map(|r| HttpOutput::Send(Ok(r)))
        .collect();
    script(
        gmail_history_poll(IO, &auth, "me", "INBOX", history_id),
        replies,
    )
}

fn ok(body: &str) -> HttpResponse {
    json(200, body)
}

fn error(code: u16) -> HttpResponse {
    let body = format!(r#"{{"error":{{"code":{code},"message":"scripted"}}}}"#);
    json(code, &body)
}

fn profile(history_id: &str) -> HttpResponse {
    ok(&format!(
        r#"{{"emailAddress":"me@example.com","historyId":"{history_id}"}}"#
    ))
}

/// A history page adding the given message ids.
fn added(ids: &[&str], history_id: &str) -> HttpResponse {
    let records: Vec<_> = ids
        .iter()
        .map(|id| format!(r#"{{"id":"1","messagesAdded":[{{"message":{{"id":"{id}"}}}}]}}"#))
        .collect();

    ok(&format!(
        r#"{{"history":[{}],"historyId":"{history_id}"}}"#,
        records.join(",")
    ))
}

/// An empty history page pointing to the given next page.
fn page(next_page_token: &str) -> HttpResponse {
    ok(&format!(
        r#"{{"nextPageToken":"{next_page_token}","historyId":"200"}}"#
    ))
}

fn message(id: &str) -> HttpResponse {
    ok(&format!(r#"{{"id":"{id}","threadId":"{id}"}}"#))
}

/// The request line of the `i`th of `requests`.
fn line(requests: &[&HttpRequest], i: usize) -> String {
    let wire = wire(requests[i]);
    wire.lines().next().unwrap().to_owned()
}

#[test]
fn starts_from_the_profile() {
    let run = round(None, vec![profile("100")]);
    let event = run.output.as_ref().unwrap();

    assert!(
        matches!(&event, GmailHistoryPollEvent::Started(history_id) if history_id == "100"),
        "got: {event:?}"
    );
    assert_eq!(event.history_id(), "100");
    assert_eq!(
        line(&run.requests(), 0),
        "GET /gmail/v1/users/me/profile HTTP/1.1"
    );
}

#[test]
fn reports_an_expired_cursor() {
    let run = round(None, vec![profile("100")]);
    let cursor = run.output.unwrap().history_id().to_owned();

    let run = round(Some(&cursor), vec![error(404), profile("300")]);
    let event = run.output.as_ref().unwrap();

    assert!(
        matches!(&event, GmailHistoryPollEvent::Expired(history_id) if history_id == "300"),
        "got: {event:?}"
    );
    assert_eq!(event.history_id(), "300");
    assert_eq!(run.requests().len(), 2);
    assert!(line(&run.requests(), 0).contains("startHistoryId=100"));
    assert_eq!(
        line(&run.requests(), 1),
        "GET /gmail/v1/users/me/profile HTTP/1.1"
    );
}

#[test]
fn skips_a_message_gone_since_it_was_listed() {
    let responses = vec![added(&["m1", "m2"], "200"), error(404), message("m2")];
    let run = round(Some("100"), responses);

    let Ok(GmailHistoryPollEvent::Diff(diff)) = &run.output else {
        panic!("the round reported no diff: {:?}", run.output);
    };

    assert_eq!(diff.history_id, "200");
    assert_eq!(diff.added.len(), 1);
    assert_eq!(diff.added[0].id, "m2");
    assert!(
        line(&run.requests(), 1).starts_with("GET /gmail/v1/users/me/messages/m1?format=METADATA ")
    );
}

#[test]
fn stops_on_a_failed_message_fetch() {
    let responses = vec![added(&["m1", "m2"], "200"), error(429)];
    let run = round(Some("100"), responses);

    let Err(GmailHistoryPollError::Send(err)) = &run.output else {
        panic!("the round went on past the failed fetch: {:?}", run.output);
    };

    assert!(err.is_rate_limited());
    assert_eq!(run.requests().len(), 2);
}

#[test]
fn stops_on_a_profile_without_history_id() {
    let run = round(None, vec![ok(r#"{"emailAddress":"me@example.com"}"#)]);

    assert!(
        matches!(run.output, Err(GmailHistoryPollError::MissingHistoryId)),
        "got: {:?}",
        run.output
    );
    assert_eq!(run.requests().len(), 1);
}

#[test]
fn stops_on_a_repeated_page_token() {
    let run = round(Some("100"), vec![page("p1"), page("p1")]);

    assert!(
        matches!(run.output, Err(GmailHistoryPollError::RepeatedPageToken)),
        "got: {:?}",
        run.output
    );
    assert_eq!(run.requests().len(), 2);
}

#[test]
fn stops_past_the_page_limit() {
    let pages = (0..GMAIL_HISTORY_POLL_MAX_PAGES).map(|n| page(&format!("p{n}")));
    let run = round(Some("100"), pages.collect());

    assert!(
        matches!(run.output, Err(GmailHistoryPollError::TooManyPages)),
        "got: {:?}",
        run.output
    );
    assert_eq!(run.requests().len(), GMAIL_HISTORY_POLL_MAX_PAGES);
}

#[test]
fn resumes_from_a_stored_cursor() {
    let run = round(Some("100"), vec![added(&[], "200")]);

    let Ok(GmailHistoryPollEvent::Diff(diff)) = &run.output else {
        panic!("the first round reported no diff: {:?}", run.output);
    };

    assert_eq!(diff.history_id, "200");
    assert_eq!(run.requests().len(), 1);
    assert_eq!(
        line(&run.requests(), 0),
        "GET /gmail/v1/users/me/history?startHistoryId=100&labelId=INBOX HTTP/1.1"
    );
}

/// A listing naming no cursor leaves the one given, so that the next
/// round starts where this one did.
#[test]
fn keeps_the_cursor_when_the_listing_names_none() {
    let run = round(Some("100"), vec![ok("{}")]);

    let Ok(event) = run.output else {
        panic!("the round failed: {:?}", run.output);
    };

    assert_eq!(event.history_id(), "100");
}

#[test]
fn refuses_to_resume_from_an_empty_cursor() {
    let auth = auth();
    let result = refused(gmail_history_poll(IO, &auth, "me", "INBOX", Some("")));

    assert!(matches!(
        result,
        Some(Err(GmailHistoryPollError::MissingHistoryId))
    ));
}

#[test]
fn takes_a_new_token_between_ticks() {
    let run = round(Some("100"), vec![added(&[], "200")]);
    let cursor = run.output.unwrap().history_id().to_owned();

    let auth = SecretString::from("Bearer next-token");
    let coroutine = gmail_history_poll(IO, &auth, "me", "INBOX", Some(&cursor));
    let run = script(coroutine, vec![HttpOutput::Send(Ok(added(&[], "300")))]);

    assert!(matches!(run.output, Ok(GmailHistoryPollEvent::Diff(_))));

    let request = wire(run.requests()[0]).to_ascii_lowercase();
    assert!(request.contains("starthistoryid=200"), "got: {request}");
    assert!(
        request.contains("authorization: bearer next-token\r\n"),
        "got: {request}"
    );
}

/// The scripted host fails a round that leaves a canned response unasked,
/// so that a test never passes on a round asking less than it meant.
#[test]
#[should_panic(expected = "never asked")]
fn a_response_never_asked_fails_the_script() {
    round(Some("100"), vec![added(&[], "200"), added(&[], "300")]);
}
