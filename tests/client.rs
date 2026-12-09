//! # Commands
//!
//! The commands of `GmailRun` and `GmailRunAsync` on test catalogues over
//! a canned net module: what they write, the session lent from command to
//! command, and how their errors read.

mod scripted;

use std::{
    error::Error,
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

use io_free::{
    net::{NetError, connect::NetProfile},
    run::Run,
};
use io_gmail::v1::{
    batch::{GmailBatchRequest, GmailBatchResponseError, gmail_batch},
    client::{GmailRun, GmailRunAsync, GmailSession},
    history_poll::{GmailHistoryPollError, gmail_history_poll},
    rest::{labels::list::gmail_label_list, messages::GmailMessageFormat},
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};
use io_http::{coroutine::HttpSendError, rfc9112::send::Http11SendError};
use secrecy::SecretString;

use crate::scripted::{
    IO, batch_part, batch_response, blocking, fail, futures, json_response, script, send,
};

const MESSAGE: &str = r#"{"id":"m1"}"#;

fn session(user_id: &str) -> GmailSession {
    let mut session = GmailSession::new(SecretString::from("Bearer fake-token"));
    session.user_id = user_id.into();
    session.layer.probe = false;
    session
}

fn ok(body: &str) -> Vec<u8> {
    json_response("HTTP/1.1 200 OK", body)
}

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());

    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
    }
}

fn assert_send<T: Send>(_: T) {}

/// A command addresses the mailbox owner of the session, with its
/// credential.
#[test]
fn a_command_addresses_the_mailbox_owner_with_the_credential() {
    let mut app = blocking::App::new(&());
    app.modules.net.responses.push_back(ok(MESSAGE));
    let mut session = session("alice@example.org");

    let message = app.gmail_message_get(&mut session, "m1", GmailMessageFormat::Minimal, &[]);
    assert_eq!(message.unwrap().id, "m1");

    let written = String::from_utf8(app.modules.net.written).unwrap();
    let head = "GET /gmail/v1/users/alice@example.org/messages/m1?format=MINIMAL HTTP/1.1\r\n";
    assert!(written.starts_with(head), "{written}");
    assert!(
        written.contains("Authorization: Bearer fake-token\r\n"),
        "{written}"
    );
}

/// The session keeps its connection alive from command to command.
#[test]
fn commands_lent_one_session_share_its_connection() {
    let mut app = blocking::App::new(&());
    app.modules
        .net
        .responses
        .extend([ok(r#"{"labels":[]}"#), ok(MESSAGE)]);
    let mut session = session("me");

    app.gmail_label_list(&mut session).unwrap();
    app.gmail_message_get(&mut session, "m1", GmailMessageFormat::Minimal, &[])
        .unwrap();

    assert_eq!(app.modules.net.connects.len(), 1);
}

/// Every request connects with the session's profile, whatever profile
/// its coroutine asked.
#[test]
fn a_command_connects_with_the_session_profile() {
    let mut app = blocking::App::new(&());
    app.modules.net.responses.push_back(ok(r#"{"labels":[]}"#));
    let mut session = session("me");
    session.profile = NetProfile(3);

    app.gmail_label_list(&mut session).unwrap();

    let [connect] = app.modules.net.connects.try_into().unwrap();
    assert_eq!(connect.profile, NetProfile(3));
}

#[test]
fn a_refused_argument_opens_nothing() {
    let mut app = blocking::App::new(&());
    let mut session = session("..");

    let err = app.gmail_label_list(&mut session).unwrap_err();

    assert!(matches!(err, GmailSendError::InvalidRequest(_)), "{err:?}");
    assert!(app.modules.net.connects.is_empty());
}

/// A network failing under the history poll reads as an exchange
/// failure of the round.
#[test]
fn a_history_poll_round_surfaces_a_stream_failure() {
    let mut app = blocking::App::new(&());
    app.modules.net.failing = true;
    let mut session = session("me");

    let err = app
        .gmail_history_poll(&mut session, "INBOX", Some("100"))
        .unwrap_err();

    assert!(matches!(err, GmailHistoryPollError::Send(_)), "{err:?}");
    assert!(
        matches!(err.http_send_error(), Some(HttpSendError::Net(_))),
        "{err:?}"
    );
}

/// A coroutine generic over its response, a request of the caller's or
/// a batch, runs through the session, as the commands do.
#[test]
fn generic_coroutines_run_through_the_session() {
    let mut app = blocking::App::new(&());
    let part = batch_part("b", "d1", "HTTP/1.1 204 No Content", "");
    app.modules
        .net
        .responses
        .extend([ok(r#"{"labels":[]}"#), batch_response("b", &part)]);
    let mut session = session("me");
    let url = gmail_api_url(&["users", "me", "labels"]).unwrap();
    let requests = [GmailBatchRequest::message_delete("d1", "me", "m1").unwrap()];

    let labels = app.run(|io| {
        session.run(io, async move |http, auth, _| {
            let request = gmail_request(auth, "GET", url)?;
            gmail_send::<_, serde_json::Value>(http, request).await
        })
    });
    assert_eq!(labels.unwrap(), serde_json::json!({ "labels": [] }));

    let answers = app.run(|io| {
        session.run(io, async |http, auth, _| {
            gmail_batch::<_, serde_json::Value>(http, auth, &requests).await
        })
    });
    let [answer] = answers.unwrap().try_into().unwrap();
    assert_eq!(answer.id, "d1");

    let written = String::from_utf8(app.modules.net.written).unwrap();
    let head = "GET /gmail/v1/users/me/labels HTTP/1.1\r\n";
    assert!(written.starts_with(head), "{written}");
    assert!(
        written.contains("POST /batch/gmail/v1 HTTP/1.1\r\n"),
        "{written}"
    );
}

#[test]
fn a_command_runs_on_an_async_catalogue() {
    let mut app = futures::App::new(&());
    app.modules.net.responses.push_back(ok(MESSAGE));
    let mut session = session("me");

    let message = app.gmail_message_get(&mut session, "m1", GmailMessageFormat::Minimal, &[]);
    let message = block_on(message).unwrap();

    assert_eq!(message.id, "m1");
}

/// The futures of the async commands move onto a spawned task.
#[test]
fn async_commands_are_send() {
    let mut app = futures::App::new(&());
    let mut session = session("me");

    assert_send(app.gmail_profile_get(&mut session));
    assert_send(app.gmail_message_list(&mut session, &Default::default()));
    assert_send(app.gmail_message_get(&mut session, "m1", GmailMessageFormat::Raw, &["Subject"]));
    assert_send(app.gmail_history_poll(&mut session, "INBOX", Some("100")));
}

/// The `Debug` of a session shows no credential.
#[test]
fn session_debug_hides_its_credential() {
    let debug = format!("{:?}", session("me"));

    assert!(debug.contains("GmailSession"), "got: {debug}");
    assert!(!debug.contains("fake-token"), "got: {debug}");
    assert!(debug.contains("\"me\""), "got: {debug}");
}

/// The same network failure reads the same whatever the coroutine, and a
/// failure of Gmail's own reads as none.
#[test]
fn http_send_error_tells_the_network_from_a_refusal() {
    let auth = SecretString::from("Bearer fake-token");

    let connect = fail(HttpSendError::Connect(NetError::TimedOut));
    let list = gmail_label_list(IO, &auth, "me");
    let err = script(list, vec![connect]).output.unwrap_err();
    assert!(
        matches!(err.http_send_error(), Some(HttpSendError::Connect(_))),
        "{err:?}"
    );

    let lost = fail(HttpSendError::Net(NetError::Eof));
    let poll = gmail_history_poll(IO, &auth, "me", "INBOX", Some("100"));
    let err = script(poll, vec![lost]).output.unwrap_err();
    assert!(
        matches!(err.http_send_error(), Some(HttpSendError::Net(_))),
        "{err:?}"
    );

    let cut = fail(HttpSendError::Send(Http11SendError::Eof));
    let requests = [GmailBatchRequest::message_delete("d1", "me", "m1").unwrap()];
    let batch = gmail_batch::<_, serde_json::Value>(IO, &auth, &requests);
    let err = script(batch, vec![cut]).output.unwrap_err();
    assert!(
        matches!(err.http_send_error(), Some(HttpSendError::Send(_))),
        "{err:?}"
    );

    let list = gmail_label_list(IO, &auth, "me");
    let err = script(list, vec![send(403, b"")]).output.unwrap_err();
    assert!(err.http_send_error().is_none(), "{err:?}");
    assert_eq!(err.api().map(|err| err.status), Some(403), "{err:?}");
}

/// Each message of an error's chain says its own level only: none
/// repeats the message of a source below it, which a caller prints
/// by walking `source()`.
#[test]
fn no_error_message_repeats_its_source() {
    let json = || serde_json::from_str::<u8>("x").unwrap_err();
    let lost = || HttpSendError::Connect(NetError::Eof);
    let url = || url::Url::parse("no scheme").unwrap_err();

    let errors: Vec<Box<dyn Error>> = vec![
        Box::new(GmailSendError::Send(lost())),
        Box::new(GmailSendError::SerializeRequest(json())),
        Box::new(GmailSendError::ParseResponse(json())),
        Box::new(GmailSendError::ParseUrl(url())),
        Box::new(GmailBatchResponseError::ParseResponse(json())),
        Box::new(GmailHistoryPollError::from(GmailSendError::Send(lost()))),
    ];

    for err in errors {
        let top = err.to_string();
        let mut cur = err.source();

        while let Some(source) = cur {
            assert!(
                !top.contains(&source.to_string()),
                "{top:?} repeats {source}"
            );
            cur = source.source();
        }
    }
}
