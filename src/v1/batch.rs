//! # Gmail batch
//!
//! Combine several Gmail calls into one HTTP request (`POST
//! /batch/gmail/v1`).
//!
//! The request body is a `multipart/mixed` document holding one
//! `application/http` part per inner call, each tagged with a
//! `Content-ID`; the answer is another `multipart/mixed` document whose
//! parts carry each inner HTTP response, tagged `response-<id>`, in no
//! guaranteed order. [`gmail_batch`] writes the former, sends it with one
//! `HttpSend`, and parses the latter back into one [`GmailBatchResponse`]
//! per inner call, in the order of the requests.
//!
//! A batch saves round trips, not quota: Google bills every inner call
//! its own units, and answers each one on its own. Some may succeed
//! while others are rate limited (429, or 403 `rateLimitExceeded`) or
//! gone (404), so the caller retries or drops them one by one
//! ([`GmailBatchResponseError::is_retryable`],
//! [`GmailBatchResponseError::is_not_found`]).
//!
//! Inner calls are requests on the Gmail API: a `GET` on any URL built
//! under [`GMAIL_API_BASE`](crate::v1::send::GMAIL_API_BASE)
//! ([`GmailBatchRequest::get`]), the batched form of a message call such as
//! `users.messages.get` ([`GmailBatchRequest::message_get`]) or
//! `users.messages.modify` ([`GmailBatchRequest::message_modify`]), or any
//! method, path and JSON body. The outer request carries the
//! `Authorization` header value; inner calls inherit it.
//!
//! <https://developers.google.com/gmail/api/guides/batch>
//!
//! ## Example
//!
//! Reading the metadata of a page of listed messages, then sorting the
//! answers into read, gone and to retry:
//!
//! ```rust,ignore
//! use io_free::run::Run;
//! use io_gmail::v1::{
//!     batch::{GmailBatchRequest, gmail_batch},
//!     client::GmailSession,
//!     rest::messages::{GmailMessage, GmailMessageFormat},
//! };
//! use secrecy::SecretString;
//!
//! let mut session = GmailSession::new(SecretString::from("Bearer token"));
//! let ids = ["18c2f0a1b2c3d4e5", "18c2f0a1b2c3d4e6"];
//! let requests = ids
//!     .iter()
//!     .map(|id| {
//!         let headers = ["From", "Subject", "Date"];
//!         let format = GmailMessageFormat::Metadata;
//!         GmailBatchRequest::message_get(*id, "me", id, format, &headers)
//!     })
//!     .collect::<Result<Vec<_>, _>>()?;
//!
//! let responses = app.run(|io| {
//!     session.run(io, async move |http, auth, _| {
//!         gmail_batch::<_, GmailMessage>(http, auth, &requests).await
//!     })
//! })?;
//!
//! for response in responses {
//!     match response.result {
//!         Ok(message) => println!("{}: {:?}", response.id, message.label_ids),
//!         Err(err) if err.is_not_found() => println!("{}: gone", response.id),
//!         Err(err) if err.is_retryable() => {
//!             println!("{}: retry alone", response.id)
//!         }
//!         Err(err) => println!("{}: {err}", response.id),
//!     }
//! }
//! ```

use core::{fmt, iter, time::Duration};

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc3986::redact::HttpUrlLog, rfc9110::request::HttpRequest};
use log::{debug, trace};
use secrecy::SecretString;
use serde::de::DeserializeOwned;
use url::{Position, Url};

use crate::v1::{
    rest::messages::{
        GmailMessageFormat,
        delete::gmail_message_delete_url,
        get::gmail_message_get_url,
        modify::{GmailMessageModifyRequest, gmail_message_modify_url},
        trash::gmail_message_trash_url,
        untrash::gmail_message_untrash_url,
    },
    send::{GmailApiError, GmailSendError, gmail_authorization, gmail_exchange, parse_delay},
};

/// URL of the Gmail batch endpoint, as documented by Google.
pub const GMAIL_BATCH_URL: &str = "https://www.googleapis.com/batch/gmail/v1";

/// Maximum number of inner calls Google accepts in one batch.
///
/// Google advises 50 or fewer for Gmail: larger batches are more likely
/// to have parts answered with a rate limit error.
pub const GMAIL_BATCH_MAX_REQUESTS: usize = 100;

/// Boundary separating the parts of the request body.
const BOUNDARY: &str = "io_gmail_batch_5f0c2b8e7d4a";

/// Prefix Google puts before the `Content-ID` of each answered part.
const RESPONSE_ID_PREFIX: &str = "response-";

/// Number of answered parts read per inner call before giving up.
const MAX_PARTS_PER_REQUEST: usize = 2;

/// Error of one inner call of a batch.
#[derive(Debug)]
pub enum GmailBatchResponseError {
    /// Gmail answered the call with a non-2xx status.
    Api(GmailApiError),
    /// The 2xx body could not be parsed as JSON.
    ParseResponse(serde_json::Error),
    /// The batch answer holds no part for the call, or one without a
    /// readable HTTP status line.
    Missing,
}

impl GmailBatchResponseError {
    /// Returns the API error when Gmail answered the call with a
    /// non-2xx status.
    pub fn api(&self) -> Option<&GmailApiError> {
        match self {
            Self::Api(err) => Some(err),
            _ => None,
        }
    }

    /// Returns the HTTP status code when the error is an API error.
    pub fn status(&self) -> Option<u16> {
        self.api().map(|err| err.status)
    }

    /// Returns how long the server asked to wait before a retry
    /// ([`GmailApiError::retry_after`]).
    pub fn retry_after(&self) -> Option<Duration> {
        self.api().and_then(|err| err.retry_after)
    }

    /// Whether Google throttled the call
    /// ([`GmailApiError::is_rate_limited`]).
    pub fn is_rate_limited(&self) -> bool {
        self.api().is_some_and(GmailApiError::is_rate_limited)
    }

    /// Whether the call is worth sending again on its own: rate
    /// limited whatever its method, a transient 5xx to a safe method
    /// ([`GmailApiError::is_retryable`], which knows the method of its
    /// call), or left unanswered by the batch.
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Missing) || self.api().is_some_and(GmailApiError::is_retryable)
    }

    /// Whether the target of the call does not exist (404), such as a
    /// message deleted since it was listed.
    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }
}

impl fmt::Display for GmailBatchResponseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Api(err) => fmt::Display::fmt(err, f),
            Self::ParseResponse(_) => write!(f, "Gmail batch response parsing failed"),
            Self::Missing => write!(f, "Gmail batch answer holds no response for this call"),
        }
    }
}

impl core::error::Error for GmailBatchResponseError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Api(err) => err.source(),
            Self::ParseResponse(err) => Some(err),
            Self::Missing => None,
        }
    }
}

/// One inner call of a batch: a request on the Gmail API.
///
/// Its [`Debug`](fmt::Debug) shows the length of its body, never the body.
#[derive(Clone, Eq, PartialEq)]
pub struct GmailBatchRequest {
    /// The id correlating the call with its answer, unique within the
    /// batch; sent as the part's `Content-ID`.
    pub id: String,
    /// The HTTP method of the call: `GET`, `POST`, `PUT`, `PATCH` or
    /// `DELETE`.
    pub method: String,
    /// The absolute path and query of the call, such as
    /// `/gmail/v1/users/me/messages/abc?format=metadata`.
    pub path: String,
    /// The JSON body of the call, refused on a `GET`.
    pub body: Option<Vec<u8>>,
}

impl GmailBatchRequest {
    /// Builds a `GET` call on the given Gmail API URL, keeping its path
    /// and query.
    pub fn get(id: impl ToString, url: &Url) -> Self {
        Self {
            id: id.to_string(),
            method: String::from("GET"),
            path: url[Position::BeforePath..Position::AfterQuery].to_string(),
            body: None,
        }
    }

    /// Builds a `users.messages.get` call, the batched form of
    /// `gmail_message_get`.
    ///
    /// `metadata_headers` filters the returned headers, and only
    /// applies when the format is [`GmailMessageFormat::Metadata`].
    pub fn message_get(
        id: impl ToString,
        user_id: &str,
        message_id: &str,
        format: GmailMessageFormat,
        metadata_headers: &[&str],
    ) -> Result<Self, GmailSendError> {
        let url = gmail_message_get_url(user_id, message_id, format, metadata_headers)?;
        Ok(Self::get(id, &url))
    }

    /// Builds a `users.messages.modify` call, the batched form of
    /// `gmail_message_modify`.
    ///
    /// Fails with [`GmailSendError::InvalidRequest`] when both label
    /// lists are empty.
    pub fn message_modify(
        id: impl ToString,
        user_id: &str,
        message_id: &str,
        add_label_ids: &[String],
        remove_label_ids: &[String],
    ) -> Result<Self, GmailSendError> {
        let url = gmail_message_modify_url(user_id, message_id)?;
        let body = GmailMessageModifyRequest::new(add_label_ids, remove_label_ids)?;
        let body = serde_json::to_vec(&body).map_err(GmailSendError::SerializeRequest)?;

        Ok(Self {
            method: String::from("POST"),
            body: Some(body),
            ..Self::get(id, &url)
        })
    }

    /// Builds a `users.messages.trash` call, the batched form of
    /// `gmail_message_trash`.
    pub fn message_trash(
        id: impl ToString,
        user_id: &str,
        message_id: &str,
    ) -> Result<Self, GmailSendError> {
        let url = gmail_message_trash_url(user_id, message_id)?;

        Ok(Self {
            method: String::from("POST"),
            ..Self::get(id, &url)
        })
    }

    /// Builds a `users.messages.untrash` call, the batched form of
    /// `gmail_message_untrash`.
    pub fn message_untrash(
        id: impl ToString,
        user_id: &str,
        message_id: &str,
    ) -> Result<Self, GmailSendError> {
        let url = gmail_message_untrash_url(user_id, message_id)?;

        Ok(Self {
            method: String::from("POST"),
            ..Self::get(id, &url)
        })
    }

    /// Builds a `users.messages.delete` call, the batched form of
    /// `gmail_message_delete`.
    pub fn message_delete(
        id: impl ToString,
        user_id: &str,
        message_id: &str,
    ) -> Result<Self, GmailSendError> {
        let url = gmail_message_delete_url(user_id, message_id)?;

        Ok(Self {
            method: String::from("DELETE"),
            ..Self::get(id, &url)
        })
    }
}

impl fmt::Debug for GmailBatchRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let body = self
            .body
            .as_ref()
            .map(|body| format!("{} bytes", body.len()));

        f.debug_struct("GmailBatchRequest")
            .field("id", &self.id)
            .field("method", &self.method)
            .field("path", &self.path)
            .field("body", &body)
            .finish()
    }
}

impl Default for GmailBatchRequest {
    fn default() -> Self {
        Self {
            id: String::new(),
            method: String::from("GET"),
            path: String::new(),
            body: None,
        }
    }
}

/// The answer to one inner call of a batch.
#[derive(Debug)]
pub struct GmailBatchResponse<T> {
    /// The id of the call this answers.
    pub id: String,
    /// The HTTP status of the inner response; `None` when the batch
    /// answer holds no readable part for the call.
    pub status: Option<u16>,
    /// The parsed 2xx body, or the error of the inner call.
    pub result: Result<T, GmailBatchResponseError>,
}

/// Sends `requests` to [`GMAIL_BATCH_URL`], between 1 and
/// [`GMAIL_BATCH_MAX_REQUESTS`] with unique ids, and parses each inner
/// answer into `T`.
///
/// Every inner call shares the response type `T`; batch calls of
/// different kinds with `serde_json::Value`. An empty 2xx answer, such
/// as the one of `users.messages.delete`, reads as `{}`.
///
/// An invalid batch fails with [`GmailSendError::InvalidRequest`] before
/// anything is asked.
pub async fn gmail_batch<V, T>(
    io: Io<V>,
    http_auth: &SecretString,
    requests: &[GmailBatchRequest],
) -> Result<Vec<GmailBatchResponse<T>>, GmailSendError>
where
    V: Yields<HttpSend>,
    T: DeserializeOwned,
{
    let url = Url::parse(GMAIL_BATCH_URL)?;
    gmail_batch_with_url(io, http_auth, url, requests).await
}

/// Same as [`gmail_batch`], against another batch endpoint URL.
///
/// Google documents [`GMAIL_BATCH_URL`]; this lets a caller target the
/// same path on another host, or a test server.
pub async fn gmail_batch_with_url<V, T>(
    io: Io<V>,
    http_auth: &SecretString,
    url: Url,
    requests: &[GmailBatchRequest],
) -> Result<Vec<GmailBatchResponse<T>>, GmailSendError>
where
    V: Yields<HttpSend>,
    T: DeserializeOwned,
{
    debug!("prepare gmail batch");
    trace!("url: {}", HttpUrlLog(url.as_str()));
    trace!(
        "requests: {:?}",
        requests
            .iter()
            .map(|request| {
                let len = request.body.as_ref().map_or(0, Vec::len);
                (&request.id, &request.method, len)
            })
            .collect::<Vec<_>>()
    );

    let request = gmail_batch_request(http_auth, url, requests)?;
    let response = gmail_exchange(io, request).await?;

    let Some(boundary) = response.header("content-type").and_then(multipart_boundary) else {
        return Err(invalid_response(
            "Gmail batch answer is not multipart/mixed",
        ));
    };

    let responses = parse_responses(requests, &response.body, boundary);

    debug!("batch sent");
    trace!(
        "out: {:?}",
        responses
            .iter()
            .map(|response| (&response.id, response.status))
            .collect::<Vec<_>>()
    );

    Ok(responses)
}

/// The outer request of a batch: the `multipart/mixed` body holding one
/// `application/http` part per call, posted to `url` with the token.
///
/// Each call but a `GET` carries its `Content-Length`, 0 when bodiless, as
/// io-http writes a single call: Google answers a bodiless `POST` without
/// one with a 411.
fn gmail_batch_request(
    http_auth: &SecretString,
    url: Url,
    requests: &[GmailBatchRequest],
) -> Result<HttpRequest, GmailSendError> {
    validate(requests)?;

    let mut body = Vec::new();

    for request in requests {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Type: application/http\r\n");
        body.extend_from_slice(format!("Content-ID: <{}>\r\n\r\n", request.id).as_bytes());
        body.extend_from_slice(
            format!("{} {} HTTP/1.1\r\n", request.method, request.path).as_bytes(),
        );

        if request.body.is_some() {
            body.extend_from_slice(b"Content-Type: application/json\r\n");
        }

        if request.method != "GET" {
            let len = request.body.as_ref().map_or(0, Vec::len);
            body.extend_from_slice(format!("Content-Length: {len}\r\n").as_bytes());
        }

        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(request.body.as_deref().unwrap_or_default());
        body.extend_from_slice(b"\r\n");
    }

    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());

    let authorization = gmail_authorization(http_auth)?;
    let content_type = format!("multipart/mixed; boundary={BOUNDARY}");

    let mut request = HttpRequest::get(url)
        .header("Authorization", authorization)
        .header("Content-Type", content_type)
        .body(body);

    request.method = "POST".into();

    Ok(request)
}

/// The inner HTTP response of an answered part.
struct InnerResponse<'a> {
    status: u16,
    retry_after: Option<Duration>,
    body: &'a [u8],
}

/// Refuses an empty or oversized batch, duplicate ids, unknown methods, a
/// body on a `GET`, and ids, paths or bodies that would break the
/// multipart body.
fn validate(requests: &[GmailBatchRequest]) -> Result<(), GmailSendError> {
    if requests.is_empty() || requests.len() > GMAIL_BATCH_MAX_REQUESTS {
        return Err(GmailSendError::InvalidRequest(format!(
            "Batch must hold between 1 and {GMAIL_BATCH_MAX_REQUESTS} requests"
        )));
    }

    for (i, request) in requests.iter().enumerate() {
        let id = &request.id;

        if id.is_empty()
            || id.contains(BOUNDARY)
            || id
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '<' || c == '>')
        {
            return Err(GmailSendError::InvalidRequest(format!(
                "Batch request id `{id}` is not a valid Content-ID"
            )));
        }

        if requests[..i].iter().any(|prev| prev.id == *id) {
            return Err(GmailSendError::InvalidRequest(format!(
                "Batch request id `{id}` is not unique"
            )));
        }

        let path = &request.path;

        if !path.starts_with('/')
            || path.contains(BOUNDARY)
            || path
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '#')
        {
            return Err(GmailSendError::InvalidRequest(format!(
                "Batch request path `{path}` is not a valid request target"
            )));
        }

        let method = &request.method;

        if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
            return Err(GmailSendError::InvalidRequest(format!(
                "Batch request method `{method}` is not supported"
            )));
        }

        let Some(json) = &request.body else {
            continue;
        };

        if method == "GET" {
            return Err(GmailSendError::InvalidRequest(format!(
                "Batch request `{id}` cannot carry a body on a GET"
            )));
        }

        if json
            .windows(BOUNDARY.len())
            .any(|window| window == BOUNDARY.as_bytes())
        {
            return Err(GmailSendError::InvalidRequest(format!(
                "Batch request `{id}` body holds the multipart boundary"
            )));
        }
    }

    Ok(())
}

/// Builds a response parsing error out of a plain message.
fn invalid_response(message: &str) -> GmailSendError {
    GmailSendError::ParseResponse(<serde_json::Error as serde::de::Error>::custom(message))
}

/// Reads the boundary of a `multipart/mixed` content type.
fn multipart_boundary(content_type: &str) -> Option<&str> {
    let mut params = content_type.split(';');

    let mime = params.next()?.trim();
    if !mime.eq_ignore_ascii_case("multipart/mixed") {
        return None;
    }

    params
        .filter_map(|param| param.split_once('='))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("boundary"))
        .map(|(_, value)| value.trim().trim_matches('"'))
        .filter(|boundary| !boundary.is_empty())
}

/// Matches the answered parts back to `requests` by `Content-ID`,
/// answering in their order, an error answer carrying the method of its
/// call.
///
/// Reading stops once every id has its answer, or after
/// [`MAX_PARTS_PER_REQUEST`] parts per id. A 2xx answer whose body is
/// empty or blank reads as `{}`, as [`gmail_send`] reads one.
///
/// [`gmail_send`]: crate::v1::send::gmail_send
fn parse_responses<T: DeserializeOwned>(
    requests: &[GmailBatchRequest],
    body: &[u8],
    boundary: &str,
) -> Vec<GmailBatchResponse<T>> {
    let ids: Vec<&str> = requests.iter().map(|request| request.id.as_str()).collect();
    let mut answers: Vec<Option<InnerResponse>> = ids.iter().map(|_| None).collect();
    let mut unanswered = ids.len();

    let delimiter = format!("--{boundary}");
    let max_parts = ids.len() * MAX_PARTS_PER_REQUEST;

    for part in split_parts(body, delimiter.as_bytes()).take(max_parts) {
        let (head, rest) = split_head(part);

        let Some(content_id) = header(head, "content-id") else {
            trace!("skip batch part without Content-ID");
            continue;
        };

        let content_id = content_id
            .trim()
            .trim_start_matches('<')
            .trim_end_matches('>');
        let content_id = content_id
            .strip_prefix(RESPONSE_ID_PREFIX)
            .unwrap_or(content_id);

        let Some(i) = ids.iter().position(|id| *id == content_id) else {
            trace!("skip batch part for unknown Content-ID {content_id:?}");
            continue;
        };

        if answers[i].is_some() {
            trace!("skip duplicate batch part for Content-ID {content_id:?}");
            continue;
        }

        let Some(answer) = parse_inner_response(rest) else {
            trace!("skip batch part without HTTP status line for {content_id:?}");
            continue;
        };

        answers[i] = Some(answer);
        unanswered -= 1;

        if unanswered == 0 {
            break;
        }
    }

    requests
        .iter()
        .zip(answers)
        .map(|(request, answer)| {
            let Some(answer) = answer else {
                return GmailBatchResponse {
                    id: request.id.clone(),
                    status: None,
                    result: Err(GmailBatchResponseError::Missing),
                };
            };

            let InnerResponse {
                status,
                retry_after,
                body,
            } = answer;

            let result = if (200..300).contains(&status) {
                let body = if body.iter().all(u8::is_ascii_whitespace) {
                    b"{}".as_slice()
                } else {
                    body
                };

                serde_json::from_slice(body).map_err(GmailBatchResponseError::ParseResponse)
            } else {
                let mut err = GmailApiError::parse(status, body);
                err.retry_after = retry_after.or(err.retry_after);
                err.method = request.method.clone();
                Err(GmailBatchResponseError::Api(err))
            };

            GmailBatchResponse {
                id: request.id.clone(),
                status: Some(status),
                result,
            }
        })
        .collect()
}

/// Reads the status code, the `Retry-After` delay and the body of an
/// inner HTTP response.
fn parse_inner_response(bytes: &[u8]) -> Option<InnerResponse<'_>> {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace())?;
    let (head, body) = split_head(&bytes[start..]);

    let status_line = lines(head).next()?;
    let mut tokens = status_line.split_ascii_whitespace();

    if !tokens.next()?.starts_with("HTTP/") {
        return None;
    }

    let status = tokens.next()?.parse().ok()?;
    let retry_after = header(head, "retry-after").and_then(parse_delay);

    Some(InnerResponse {
        status,
        retry_after,
        body,
    })
}

/// Iterates the contents of the parts of a multipart body, one
/// delimiter at a time.
///
/// Delimiters are only recognised at the start of a line, the line
/// break before each one belongs to it (RFC 2046 §5.1.1), and both CRLF
/// and bare LF line breaks are accepted. A body missing its close
/// delimiter ends its last part at the end of the body.
fn split_parts<'a>(body: &'a [u8], delimiter: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
    let mut next = find_delimiter(body, delimiter, 0);

    iter::from_fn(move || {
        let after = next.take()? + delimiter.len();

        if body[after..].starts_with(b"--") {
            return None;
        }

        let offset = body[after..].iter().position(|&b| b == b'\n')?;
        let content_start = after + offset + 1;

        next = find_delimiter(body, delimiter, content_start);

        let content_end = match next {
            None => body.len(),
            Some(next) => {
                let mut end = next - 1;
                if end > 0 && body[end - 1] == b'\r' {
                    end -= 1;
                }
                end
            }
        };

        Some(&body[content_start..content_end.max(content_start)])
    })
}

/// Finds the first line opening with `delimiter`, from the line
/// starting at `from`.
fn find_delimiter(body: &[u8], delimiter: &[u8], mut from: usize) -> Option<usize> {
    loop {
        if body[from..].starts_with(delimiter) {
            return Some(from);
        }

        from += body[from..].iter().position(|&b| b == b'\n')? + 1;
    }
}

/// Splits a header block from what follows the first empty line.
fn split_head(bytes: &[u8]) -> (&[u8], &[u8]) {
    let mut pos = 0;

    while let Some(offset) = bytes[pos..].iter().position(|&b| b == b'\n') {
        let end = pos + offset;
        let line = &bytes[pos..end];

        if line.is_empty() || line == b"\r" {
            return (&bytes[..pos], &bytes[end + 1..]);
        }

        pos = end + 1;
    }

    (bytes, &[])
}

/// Iterates the lines of a header block, line breaks stripped.
fn lines(head: &[u8]) -> impl Iterator<Item = &str> {
    head.split(|&b| b == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter_map(|line| core::str::from_utf8(line).ok())
}

/// Returns the value of the first header matching `name`
/// (case-insensitive).
fn header<'a>(head: &'a [u8], name: &str) -> Option<&'a str> {
    lines(head)
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
}
