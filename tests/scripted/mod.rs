//! # Scripted hosts
//!
//! Hosts running a coroutine against canned answers, and canned HTTP
//! response builders, so no test needs a network.
//!
//! [`run`] runs a coroutine inside io-http's real layer over canned
//! response bytes, giving the bytes it wrote; [`script`] answers each
//! request with the next canned reply of its kind, keeping the requests
//! asked, in the shape every HTTP crate of the family shares.

#![allow(dead_code)]

use std::{future::Future, pin::pin};

use io_free::{
    buffer::{HostBuffers, ReadBufferNone, ReadBuffers},
    io::Io,
    net::{Handle, Net, NetOutput, NetYield},
    pump::{Pump, PumpState},
};
use io_http::{
    coroutine::{Http, HttpOutput, HttpSendError, HttpYield},
    layer::{HttpLayer, http_layer},
    rfc9110::{request::HttpRequest, response::HttpResponse, status::HttpStatusCode},
};

/// The vocabulary token the tests run the coroutines with.
pub const IO: Io<Http> = Io::new();

/// The handle every connection of [`layered`] gets.
const HANDLE: Handle = Handle(0);

/// Runs the coroutine to completion inside io-http's layer against one
/// canned response, returning its output and everything it wrote.
pub fn run<F: Future>(coroutine: F, response: &[u8]) -> (F::Output, Vec<u8>) {
    layered(coroutine, &[response])
}

/// Runs `coroutine` inside io-http's layer, over a network host handing
/// the canned `reads` in order, then the end of the stream; gives the
/// output and the bytes written.
///
/// Every connection gets the same handle, and the layer probes no idle
/// connection, so the reads go to whichever exchange asks next.
pub fn layered<F: Future>(coroutine: F, reads: &[&[u8]]) -> (F::Output, Vec<u8>) {
    let inner = pin!(coroutine);
    let mut layer = HttpLayer::default();
    layer.probe = false;
    let outer = pin!(http_layer(Io::<Net>::new(), inner, &mut layer));
    let mut buffers = ReadBuffers::new(64, 64 * 1024 * 1024);
    let mut pump = Pump::<Net, _, _>::new(outer, &mut buffers);
    let mut reads = reads.iter();
    let mut written = Vec::new();

    let output = loop {
        let (request, mut answer) = match pump.resume() {
            PumpState::Yielded { request, answer } => (request, answer),
            PumpState::Complete(output) => break output,
        };

        match request {
            NetYield::Connect(_) => answer.reply(NetOutput::Connect(Ok(HANDLE))),
            NetYield::TlsUpgrade(_) => answer.reply(NetOutput::TlsUpgrade(Ok(()))),
            NetYield::Write((_, bytes)) => {
                written.extend_from_slice(&bytes);
                answer.reply(NetOutput::Write(Ok(())));
            }
            NetYield::Close(handle) => {
                answer.buffers().remove(handle);
                answer.reply(NetOutput::Close(Ok(())));
            }
            NetYield::Read((handle, _)) => {
                let mut rest = reads.next().copied().unwrap_or_default();

                loop {
                    let spare = answer.spare(handle).expect("read buffer full");
                    let n = spare.len().min(rest.len());
                    spare[..n].copy_from_slice(&rest[..n]);
                    rest = &rest[n..];

                    if rest.is_empty() {
                        answer.filled(handle, n);
                        break;
                    }

                    answer.buffers().filled(handle, n);
                }
            }
        }
    };

    (output, written)
}

/// What a scripted run gave.
pub struct Run<T> {
    /// The output of the coroutine.
    pub output: T,
    /// The requests the coroutine asked, in order.
    pub asked: Vec<HttpYield>,
}

impl<T> Run<T> {
    /// The requests sent with `HttpSend` or `HttpStreamOpen`, in order.
    pub fn requests(&self) -> Vec<&HttpRequest> {
        self.asked
            .iter()
            .filter_map(|ask| match ask {
                HttpYield::Send(params) | HttpYield::StreamOpen(params) => Some(&params.request),
                _ => None,
            })
            .collect()
    }

    /// The wire bytes of the one request sent, as HTTP/1.1 writes them.
    pub fn wire(&self) -> String {
        let requests = self.requests();
        assert_eq!(requests.len(), 1, "expected one request");
        wire(requests[0])
    }
}

/// Runs `coroutine` against `replies`, each request answered with the next
/// reply, of its kind, then checks every reply was asked.
///
/// A `RedirectDecide` whose next reply is of another kind is answered with
/// what the coroutine proposed, as io-http's layer answers it, the reply
/// left for the next request: a test scripts a host's decision with a
/// `RedirectDecide` reply only when it decides otherwise.
pub fn script<F: Future>(coroutine: F, replies: Vec<HttpOutput<'static>>) -> Run<F::Output> {
    let coroutine = pin!(coroutine);
    let mut pump = Pump::<Http, _, _>::new(coroutine, ReadBufferNone::default());
    let mut replies = replies.into_iter().peekable();
    let mut asked = Vec::new();

    let output = loop {
        match pump.resume() {
            PumpState::Yielded { request, answer } => {
                let reply = match (&request, replies.peek()) {
                    (HttpYield::RedirectDecide(_), Some(HttpOutput::RedirectDecide(_))) => {
                        replies.next()
                    }
                    (HttpYield::RedirectDecide(params), _) => {
                        Some(HttpOutput::RedirectDecide(params.proposed))
                    }
                    _ => replies.next(),
                };

                let reply = match (&request, reply) {
                    (HttpYield::Send(_), Some(reply @ HttpOutput::Send(_)))
                    | (HttpYield::StreamOpen(_), Some(reply @ HttpOutput::StreamOpen(_)))
                    | (HttpYield::StreamRead(_), Some(reply @ HttpOutput::StreamRead(_)))
                    | (HttpYield::StreamClose(_), Some(reply @ HttpOutput::StreamClose(_)))
                    | (HttpYield::RedirectDecide(_), Some(reply @ HttpOutput::RedirectDecide(_))) => {
                        reply
                    }
                    (ask, reply) => panic!("expected {}, got {}", kind(reply.as_ref()), name(ask)),
                };

                asked.push(request);
                answer.reply(reply);
            }
            PumpState::Complete(output) => break output,
        }
    };

    let left = replies.count();
    assert_eq!(left, 0, "{left} replies never asked");

    Run { output, asked }
}

/// The output of `coroutine` when it completes before asking anything,
/// `None` when it asks a request.
pub fn refused<F: Future>(coroutine: F) -> Option<F::Output> {
    let coroutine = pin!(coroutine);
    let mut pump = Pump::<Http, _, _>::new(coroutine, ReadBufferNone::default());

    match pump.resume() {
        PumpState::Yielded { .. } => None,
        PumpState::Complete(output) => Some(output),
    }
}

/// A reply to `HttpSend`: a response of `status` carrying `body`.
pub fn send(status: u16, body: &[u8]) -> HttpOutput<'static> {
    HttpOutput::Send(Ok(response(status, &[], body)))
}

/// A reply to `HttpSend`: a 200 carrying `body`.
pub fn ok(body: &[u8]) -> HttpOutput<'static> {
    send(200, body)
}

/// A reply to `HttpSend`: a response of `status` carrying `headers` and no
/// body.
pub fn send_with(status: u16, headers: &[(&str, &str)]) -> HttpOutput<'static> {
    HttpOutput::Send(Ok(response(status, headers, b"")))
}

/// A reply to `HttpSend`: the host failed it.
pub fn fail(err: HttpSendError) -> HttpOutput<'static> {
    HttpOutput::Send(Err(err))
}

/// A response of `status` carrying `headers` and `body`.
pub fn response(status: u16, headers: &[(&str, &str)], body: &[u8]) -> HttpResponse {
    HttpResponse {
        status: HttpStatusCode(status),
        version: "HTTP/1.1".into(),
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_lowercase(), String::from(*value)))
            .collect(),
        body: body.to_vec(),
    }
}

/// The wire bytes of `request`, as HTTP/1.1 writes them.
pub fn wire(request: &HttpRequest) -> String {
    let bytes = request.to_http_11_vec().expect("serialisable request");
    String::from_utf8(bytes).expect("UTF-8 request")
}

/// A response of `status` carrying a JSON `body`.
pub fn json(status: u16, body: &str) -> HttpResponse {
    HttpResponse {
        status: HttpStatusCode(status),
        version: "HTTP/1.1".into(),
        headers: vec![("content-type".into(), "application/json".into())],
        body: body.as_bytes().to_vec(),
    }
}

/// Builds a keep-alive HTTP response carrying a JSON body.
pub fn json_response(status_line: &str, body: &str) -> Vec<u8> {
    http_response(
        status_line,
        &[
            ("Connection", "keep-alive"),
            ("Content-Type", "application/json"),
        ],
        body.as_bytes(),
    )
}

/// Builds a bodiless HTTP response closing the connection.
pub fn empty_response(status_line: &str) -> Vec<u8> {
    http_response(status_line, &[("Connection", "close")], &[])
}

/// Builds an HTTP response with the given headers and body.
pub fn http_response(status_line: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut response = Vec::new();
    response.extend_from_slice(status_line.as_bytes());
    response.extend_from_slice(b"\r\n");

    for (name, value) in headers {
        response.extend_from_slice(name.as_bytes());
        response.extend_from_slice(b": ");
        response.extend_from_slice(value.as_bytes());
        response.extend_from_slice(b"\r\n");
    }

    response.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    response.extend_from_slice(body);
    response
}

/// Builds a keep-alive Gmail batch answer: a `multipart/mixed` body
/// under the given boundary.
pub fn batch_response(boundary: &str, body: &str) -> Vec<u8> {
    let content_type = format!("multipart/mixed; boundary={boundary}");
    http_response(
        "HTTP/1.1 200 OK",
        &[
            ("Connection", "keep-alive"),
            ("Content-Type", &content_type),
        ],
        body.as_bytes(),
    )
}

/// Builds one part of a Gmail batch answer, the way Google writes it:
/// the part headers, then the inner HTTP response with a JSON body.
pub fn batch_part(boundary: &str, id: &str, status_line: &str, json: &str) -> String {
    format!(
        "--{boundary}\r\n\
         Content-Type: application/http\r\n\
         Content-ID: <response-{id}>\r\n\
         \r\n\
         {status_line}\r\n\
         Content-Type: application/json; charset=UTF-8\r\n\
         Vary: Origin\r\n\
         Vary: X-Origin\r\n\
         Vary: Referer\r\n\
         \r\n\
         {json}\r\n"
    )
}

fn name(ask: &HttpYield) -> String {
    match ask {
        HttpYield::Send(params) => format!("Send({:?})", params.request),
        HttpYield::StreamOpen(params) => format!("StreamOpen({:?})", params.request),
        HttpYield::StreamRead(stream) => format!("StreamRead({stream:?})"),
        HttpYield::StreamClose(stream) => format!("StreamClose({stream:?})"),
        HttpYield::RedirectDecide(params) => format!("RedirectDecide({params:?})"),
    }
}

fn kind(reply: Option<&HttpOutput<'static>>) -> &'static str {
    match reply {
        Some(HttpOutput::Send(_)) => "Send",
        Some(HttpOutput::StreamOpen(_)) => "StreamOpen",
        Some(HttpOutput::StreamRead(_)) => "StreamRead",
        Some(HttpOutput::StreamClose(_)) => "StreamClose",
        Some(HttpOutput::RedirectDecide(_)) => "RedirectDecide",
        _ => "nothing",
    }
}
