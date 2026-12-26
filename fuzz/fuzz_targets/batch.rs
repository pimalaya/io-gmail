#![no_main]

//! Coverage-guided fuzz target for the batch answer parser. The oracle:
//! whatever multipart body a server sends, under whatever boundary, the
//! batch coroutine answers every call exactly once, in the order of the
//! calls, never panics and asks nothing past its one exchange.

use std::pin::pin;

use arbitrary::Arbitrary;
use io_free::{
    buffer::ReadBufferNone,
    io::Io,
    pump::{Pump, PumpState},
};
use io_gmail::v1::batch::{GmailBatchRequest, GmailBatchResponseError, gmail_batch};
use io_http::{
    coroutine::{Http, HttpOutput, HttpYield},
    rfc9110::{response::HttpResponse, status::HttpStatusCode},
};
use secrecy::SecretString;
use libfuzzer_sys::fuzz_target;
use serde_json::Value;

/// How many calls a batch holds at most, and how many ids a part names.
const MAX_REQUESTS: u8 = 8;

#[derive(Arbitrary, Debug)]
struct Input {
    requests: u8,
    boundary: Vec<u8>,
    body: Vec<Token>,
}

/// One piece of the answered body: the building blocks of a multipart
/// document, so the fuzzer reaches past the delimiter scan, or raw bytes.
#[derive(Arbitrary, Debug)]
enum Token {
    Bytes(Vec<u8>),
    Delimiter,
    Close,
    ContentId(u8),
    Status(u16),
    Crlf,
    Lf,
}

fuzz_target!(|input: Input| {
    let requests: Vec<_> = (0..1 + input.requests % MAX_REQUESTS)
        .map(|i| GmailBatchRequest {
            id: format!("{i}"),
            path: format!("/gmail/v1/users/me/messages/{i}"),
            ..Default::default()
        })
        .collect();

    let boundary: String = input
        .boundary
        .iter()
        .filter(|b| b.is_ascii_graphic())
        .map(|b| char::from(*b))
        .collect();

    let mut body = Vec::new();

    for token in &input.body {
        match token {
            Token::Bytes(bytes) => body.extend_from_slice(bytes),
            Token::Delimiter => body.extend_from_slice(format!("--{boundary}").as_bytes()),
            Token::Close => body.extend_from_slice(format!("--{boundary}--").as_bytes()),
            Token::ContentId(i) => {
                let id = i % (MAX_REQUESTS + 1);
                body.extend_from_slice(format!("Content-ID: <response-{id}>").as_bytes());
            }
            Token::Status(status) => {
                body.extend_from_slice(format!("HTTP/1.1 {status} X").as_bytes());
            }
            Token::Crlf => body.extend_from_slice(b"\r\n"),
            Token::Lf => body.push(b'\n'),
        }
    }

    let mut response = Some(HttpResponse {
        status: HttpStatusCode(200),
        version: "HTTP/1.1".into(),
        headers: vec![(
            "content-type".into(),
            format!("multipart/mixed; boundary={boundary}"),
        )],
        body,
    });

    let auth = SecretString::from("Bearer token");
    let batch = pin!(gmail_batch::<_, Value>(Io::<Http>::new(), &auth, &requests));
    let mut pump = Pump::<Http, _, _>::new(batch, ReadBufferNone::default());

    let responses = loop {
        match pump.resume() {
            PumpState::Yielded {
                request: HttpYield::Send(_),
                answer,
            } => {
                let response = response.take().expect("asks a second exchange");
                answer.reply(HttpOutput::Send(Ok(response)));
            }
            PumpState::Yielded { .. } => panic!("asks a stream"),
            PumpState::Complete(Ok(responses)) => break responses,
            PumpState::Complete(Err(_)) => return,
        }
    };

    assert_eq!(responses.len(), requests.len());

    for (request, response) in requests.iter().zip(&responses) {
        let missing = matches!(response.result, Err(GmailBatchResponseError::Missing));

        assert_eq!(response.id, request.id);
        assert_eq!(response.status.is_none(), missing);
    }
});
