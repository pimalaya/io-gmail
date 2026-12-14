//! # Commands
//!
//! The session the commands are lent, driven by hand over io-net's
//! vocabulary: each yield answered in process, up to the first read, so
//! that what it connects with and writes is read back without a network.
//! Also the bounds of the async commands and the failures of the
//! coroutines as a host reports them.

mod scripted;

use std::{future::Future, pin::pin};

use io_free::{
    buffer::{Handle, ReadBuffers},
    io::Io,
    pump::{Pump, PumpState},
    vocab::Yields,
};
use io_gmail::v1::{
    batch::{GmailBatchRequest, gmail_batch},
    client::{GmailRunAsync, GmailSession},
    history_poll::gmail_history_poll,
    rest::{
        labels::list::gmail_label_list,
        messages::{GmailMessageFormat, get::gmail_message_get},
    },
    send::GmailSendError,
};
use io_http::{coroutine::HttpSendError, rfc9112::send::Http11SendError};
use io_net::{
    Net, NetClose, NetError, NetWrite, NetYield,
    connect::{NetConnect, NetProfile},
    tls::NetTlsUpgrade,
};
use secrecy::SecretString;
use serde_json::Value;

use crate::scripted::{IO, fail, script, send};

fn session(user_id: &str) -> GmailSession {
    let mut session = GmailSession::new(SecretString::from("Bearer fake-token"));
    session.user_id = user_id.into();
    session
}

/// What a run over io-net's vocabulary asked before its first read.
struct Driven<T> {
    /// The output, when the run completed before any read.
    output: Option<T>,
    /// The profile of each connection opened.
    profiles: Vec<NetProfile>,
    /// Every byte written.
    written: Vec<u8>,
}

/// Drives `coroutine` over io-net's vocabulary by hand: each connection
/// opens, each TLS upgrade and write succeeds, and the run stops at its
/// first read.
fn drive<F: Future>(coroutine: F) -> Driven<F::Output> {
    let coroutine = pin!(coroutine);
    let mut pump = Pump::<Net, _, _>::new(coroutine, ReadBuffers::new(64, 64 * 1024));
    let mut driven = Driven {
        output: None,
        profiles: Vec::new(),
        written: Vec::new(),
    };

    loop {
        match pump.resume() {
            PumpState::Yielded { request, answer } => match request {
                NetYield::Connect(to) => {
                    let handle = Handle(driven.profiles.len() as u32);
                    driven.profiles.push(to.profile);
                    answer.reply(<Net as Yields<NetConnect>>::reply(Ok(handle)));
                }
                NetYield::TlsUpgrade(_) => {
                    answer.reply(<Net as Yields<NetTlsUpgrade>>::reply(Ok(())));
                }
                NetYield::Write(params) => {
                    driven.written.extend_from_slice(&params.bytes);
                    answer.reply(<Net as Yields<NetWrite>>::reply(Ok(())));
                }
                NetYield::Close(_) => {
                    answer.reply(<Net as Yields<NetClose>>::reply(Ok(())));
                }
                NetYield::Read(_) => break driven,
                _ => panic!("unexpected network request"),
            },
            PumpState::Complete(output) => {
                driven.output = Some(output);
                break driven;
            }
        }
    }
}

/// A command addresses the mailbox owner of the session, with its
/// credential: the session lends both to the coroutine it runs.
#[test]
fn a_command_addresses_the_mailbox_owner_with_the_credential() {
    let mut session = session("alice@example.org");
    let run = session.run(Io::<Net>::new(), async |http, auth, user_id| {
        gmail_message_get(http, auth, user_id, "m1", GmailMessageFormat::Minimal, &[]).await
    });
    let driven = drive(run);

    let written = String::from_utf8(driven.written).unwrap();
    let head = "GET /gmail/v1/users/alice@example.org/messages/m1?format=MINIMAL HTTP/1.1\r\n";
    assert!(written.starts_with(head), "{written}");
    assert!(
        written.contains("Authorization: Bearer fake-token\r\n"),
        "{written}"
    );
}

/// Every request connects with the session's profile, whatever profile
/// its coroutine asked.
#[test]
fn a_command_connects_with_the_session_profile() {
    let mut session = session("me");
    session.profile = NetProfile(3);
    let run = session.run(Io::<Net>::new(), async |http, auth, user_id| {
        gmail_label_list(http, auth, user_id).await
    });
    let driven = drive(run);

    assert_eq!(driven.profiles, [NetProfile(3)]);
}

#[test]
fn a_refused_argument_opens_nothing() {
    let mut session = session("..");
    let run = session.run(Io::<Net>::new(), async |http, auth, user_id| {
        gmail_label_list(http, auth, user_id).await
    });
    let driven = drive(run);

    let err = driven.output.expect("a completed run").unwrap_err();
    assert!(matches!(err, GmailSendError::InvalidRequest(_)), "{err:?}");
    assert!(driven.profiles.is_empty());
    assert!(driven.written.is_empty());
}

/// The futures of the async commands move onto a spawned task, whatever
/// the catalogue they run on: checked when the test compiles, over any
/// runner, each future coerced to `dyn Send`.
#[test]
fn async_commands_are_send() {
    fn _check<R: GmailRunAsync>(app: &mut R, session: &mut GmailSession) {
        let send = |_: &dyn Send| {};

        send(&app.gmail_profile_get(session));
        send(&app.gmail_message_list(session, &Default::default()));
        send(&app.gmail_message_get(session, "m1", GmailMessageFormat::Raw, &["Subject"]));
        send(&app.gmail_history_poll(session, "INBOX", Some("100")));
    }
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
    let batch = gmail_batch::<_, Value>(IO, &auth, &requests);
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
