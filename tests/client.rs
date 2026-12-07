//! # Client surfaces
//!
//! The trait pair run over a scripted implementor: what a method asks, how
//! a failure reads whatever the method, and the std client's ALPN.

mod scripted;

use std::{error::Error, future::Future, mem};

use io_free::net::NetError;
use io_gmail::v1::{
    batch::{GmailBatchRequest, GmailBatchResponseError},
    client::{GmailClient, GmailClientAsync, error::GmailClientError},
    history_poll::GmailHistoryPollError,
    rest::messages::GmailMessageFormat,
    send::{GmailSendError, gmail_api_url, gmail_request},
};
use io_http::{
    client::HttpClientError,
    coroutine::{HttpOutput, HttpSendError},
    rfc9112::send::Http11SendError,
};
use secrecy::SecretString;

use crate::scripted::{fail, ok, script, send};

/// A client answering each request with the next canned reply, and
/// keeping the request lines it was asked.
struct Scripted {
    replies: Vec<HttpOutput<'static>>,
    lines: Vec<String>,
    http_auth: SecretString,
}

impl Scripted {
    fn new(replies: Vec<HttpOutput<'static>>) -> Self {
        Self {
            replies,
            lines: Vec::new(),
            http_auth: SecretString::from("Bearer fake-token"),
        }
    }
}

impl GmailClient for Scripted {
    fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, GmailClientError>
    where
        F: Future<Output = Result<T, E>>,
        GmailClientError: From<E>,
    {
        let run = script(coroutine, mem::take(&mut self.replies));

        for request in run.requests() {
            let wire = request.to_http_11_vec().unwrap();
            let wire = String::from_utf8(wire).unwrap();
            self.lines.extend(wire.lines().next().map(str::to_owned));
        }

        Ok(run.output?)
    }

    fn http_auth(&self) -> &SecretString {
        &self.http_auth
    }

    fn user_id(&self) -> &str {
        "me"
    }
}

/// An async client whose transport is never reached.
struct Detached {
    http_auth: SecretString,
}

impl GmailClientAsync for Detached {
    async fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, GmailClientError>
    where
        F: Future<Output = Result<T, E>> + Send,
        T: Send,
        E: Send,
        GmailClientError: From<E>,
    {
        drop(coroutine);
        let err = GmailSendError::InvalidRequest("detached".into());
        Err(GmailClientError::Send(err))
    }

    fn http_auth(&self) -> &SecretString {
        &self.http_auth
    }

    fn user_id(&self) -> &str {
        "me"
    }
}

fn assert_send<T: Send>(_: T) {}

/// A method addresses the mailbox owner of the client.
#[test]
fn a_method_runs_over_the_implementor() {
    let mut client = Scripted::new(vec![ok(br#"{"id":"m1"}"#)]);
    let message = client.message_get("m1", GmailMessageFormat::Minimal, &[]);

    assert_eq!(message.unwrap().id, "m1");
    assert_eq!(
        client.lines,
        ["GET /gmail/v1/users/me/messages/m1?format=MINIMAL HTTP/1.1"]
    );
}

/// The futures of the async twin move onto a spawned task.
#[test]
fn async_methods_are_send() {
    let mut client = Detached {
        http_auth: SecretString::from("Bearer fake-token"),
    };
    let requests: [GmailBatchRequest; 0] = [];

    assert_send(client.profile_get());
    assert_send(client.message_list(&Default::default()));
    assert_send(client.message_get("m1", GmailMessageFormat::Raw, &["Subject"]));
    assert_send(client.batch::<serde_json::Value>(&requests));
    assert_send(client.history_poll("INBOX", Some("100")));
}

/// The same network failure reads the same whatever the method, and a
/// failure of Gmail's own reads as none.
#[test]
fn http_send_error_tells_the_network_from_a_refusal() {
    let connect = fail(HttpSendError::Connect(NetError::TimedOut));
    let mut client = Scripted::new(vec![connect]);
    let err = client.label_list().unwrap_err();
    assert!(
        matches!(err.http_send_error(), Some(HttpSendError::Connect(_))),
        "{err:?}"
    );

    let lost = fail(HttpSendError::Net(NetError::Eof));
    let mut client = Scripted::new(vec![lost]);
    let err = client.history_poll("INBOX", Some("100")).unwrap_err();
    assert!(
        matches!(
            &err,
            GmailClientError::HistoryPoll(GmailHistoryPollError::Send(_))
        ),
        "{err:?}"
    );
    assert!(
        matches!(err.http_send_error(), Some(HttpSendError::Net(_))),
        "{err:?}"
    );

    let cut = fail(HttpSendError::Send(Http11SendError::Eof));
    let mut client = Scripted::new(vec![cut]);
    let requests = [GmailBatchRequest::message_delete("d1", "me", "m1").unwrap()];
    let err = client.batch::<serde_json::Value>(&requests).unwrap_err();
    assert!(
        matches!(err.http_send_error(), Some(HttpSendError::Send(_))),
        "{err:?}"
    );

    let mut client = Scripted::new(vec![send(403, b"")]);
    let err = client.label_list().unwrap_err();
    assert!(err.http_send_error().is_none(), "{err:?}");
    assert!(
        matches!(&err, GmailClientError::Send(err) if err.api().map(|err| err.status) == Some(403)),
        "{err:?}"
    );

    let transport = HttpClientError::Send(HttpSendError::Net(NetError::Interrupted));
    let err = GmailClientError::Transport(Box::new(transport));
    assert!(matches!(
        err.http_send_error(),
        Some(HttpSendError::Net(NetError::Interrupted))
    ));
}

/// The passthrough sends the request as it is, its credential the one
/// the caller put in it.
#[test]
fn raw_sends_the_request_as_it_is() {
    let mut client = Scripted::new(vec![ok(br#"{"labels":[]}"#)]);
    let url = gmail_api_url(&["users", "me", "labels"]).unwrap();
    let request = gmail_request(client.http_auth(), "GET", url).unwrap();
    let labels: serde_json::Value = client.raw(request).unwrap();

    assert_eq!(labels, serde_json::json!({ "labels": [] }));
    assert_eq!(client.lines, ["GET /gmail/v1/users/me/labels HTTP/1.1"]);
}

/// The std client offers `http/1.1` through ALPN unless the options
/// name protocols of their own, which replace it.
#[cfg(feature = "std")]
#[test]
fn std_client_offers_http11_unless_the_options_name_protocols() {
    use io_gmail::v1::client::{connect::GmailClientOptions, std::GmailClientStd};

    let auth = SecretString::from("Bearer t");
    let mut client = GmailClientStd::new(auth.clone(), Default::default());
    assert_eq!(client.http().layer().alpn, ["http/1.1"]);

    let mut opts = GmailClientOptions::default();
    opts.tls.rustls.alpn = vec!["h2".to_string()];
    let mut client = GmailClientStd::new(auth, opts);
    assert_eq!(client.http().layer().alpn, ["h2"]);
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
        Box::new(GmailClientError::from(GmailSendError::Send(lost()))),
        Box::new(GmailClientError::from(GmailHistoryPollError::from(
            GmailSendError::Send(lost()),
        ))),
        Box::new(GmailClientError::Transport(Box::new(
            HttpClientError::Send(lost()),
        ))),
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
