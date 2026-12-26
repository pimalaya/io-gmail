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

#[cfg(test)]
mod tests {
    use core::{error::Error, time::Duration};

    use alloc::{
        format,
        string::{String, ToString},
        vec::Vec,
    };

    use secrecy::SecretString;
    use serde_json::{Value, from_str, json};
    use url::Url;

    use crate::v1::{
        batch::{
            BOUNDARY, GMAIL_BATCH_URL, GmailBatchRequest, GmailBatchResponse,
            GmailBatchResponseError, gmail_batch_request, multipart_boundary, parse_responses,
        },
        rest::messages::{GmailMessage, GmailMessageFormat},
        send::GMAIL_API_BASE,
    };

    /// The boundary of the answers, chosen by the server.
    const ANSWER: &str = "batch_7Tq1kZ0yAAQ_ABrG3kyLhb0AAAA";

    const HEADERS: [&str; 3] = ["From", "Subject", "Date"];

    fn metadata_get(id: &str) -> GmailBatchRequest {
        GmailBatchRequest::message_get(id, "me", id, GmailMessageFormat::Metadata, &HEADERS)
            .unwrap()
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

    /// One part of a Gmail batch answer, the way Google writes it: the
    /// part headers, then the inner HTTP response with a JSON body.
    fn part(id: &str, status_line: &str, json: &str) -> String {
        format!(
            "--{ANSWER}\r\n\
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

    fn close() -> String {
        format!("--{ANSWER}--\r\n")
    }

    fn read(requests: &[GmailBatchRequest], body: &str) -> Vec<GmailBatchResponse<GmailMessage>> {
        parse_responses(requests, body.as_bytes(), ANSWER)
    }

    /// The wire bytes of the outer request of `requests`.
    fn written(requests: &[GmailBatchRequest]) -> String {
        let auth = SecretString::from("Bearer fake-token");
        let url = Url::parse(GMAIL_BATCH_URL).unwrap();
        let request = gmail_batch_request(&auth, url, requests).unwrap();
        String::from_utf8(request.to_http_11_vec().unwrap()).unwrap()
    }

    /// The body of a written batch, after checking its boundary.
    fn body(written: &str) -> &str {
        let (head, body) = written.split_once("\r\n\r\n").unwrap();
        let content_type = format!("content-type: multipart/mixed; boundary={BOUNDARY}\r\n");
        assert!(
            head.to_ascii_lowercase().contains(&content_type),
            "got: {head}"
        );
        body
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
    fn writes_one_http_part_per_call() {
        let written = written(&[metadata_get("18c2f0a1"), metadata_get("18c2f0a2")]);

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

        let expected = format!(
            "--{BOUNDARY}\r\n\
             Content-Type: application/http\r\n\
             Content-ID: <18c2f0a1>\r\n\
             \r\n\
             GET /gmail/v1/users/me/messages/18c2f0a1?format=METADATA&metadataHeaders=From&metadataHeaders=Subject&metadataHeaders=Date HTTP/1.1\r\n\
             \r\n\
             \r\n\
             --{BOUNDARY}\r\n\
             Content-Type: application/http\r\n\
             Content-ID: <18c2f0a2>\r\n\
             \r\n\
             GET /gmail/v1/users/me/messages/18c2f0a2?format=METADATA&metadataHeaders=From&metadataHeaders=Subject&metadataHeaders=Date HTTP/1.1\r\n\
             \r\n\
             \r\n\
             --{BOUNDARY}--\r\n"
        );
        assert_eq!(body(&written), expected);
    }

    #[test]
    fn reads_every_answer() {
        let requests = [metadata_get("a1"), metadata_get("a2"), metadata_get("a3")];
        let body = [
            part(
                "a1",
                "HTTP/1.1 200 OK",
                &message_json("a1", r#""INBOX","UNREAD""#),
            ),
            part("a2", "HTTP/1.1 200 OK", &message_json("a2", r#""SENT""#)),
            part("a3", "HTTP/1.1 200 OK", &message_json("a3", r#""INBOX""#)),
            close(),
        ]
        .concat();
        let responses = read(&requests, &body);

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
            part("b3", "HTTP/1.1 200 OK", &message_json("b3", "")),
            part("b1", "HTTP/1.1 200 OK", &message_json("b1", "")),
            part("b2", "HTTP/1.1 200 OK", &message_json("b2", "")),
            close(),
        ]
        .concat();
        let responses = read(&requests, &body);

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
            part("c1", "HTTP/1.1 200 OK", &message_json("c1", "")),
            part(
                "c2",
                "HTTP/1.1 404 Not Found",
                &error_json(
                    404,
                    "Requested entity was not found.",
                    "notFound",
                    "NOT_FOUND",
                ),
            ),
            part(
                "c3",
                "HTTP/1.1 429 Too Many Requests",
                &error_json(
                    429,
                    "Too many concurrent requests for user",
                    "rateLimitExceeded",
                    "RESOURCE_EXHAUSTED",
                ),
            ),
            part(
                "c4",
                "HTTP/1.1 403 Forbidden",
                &error_json(
                    403,
                    "Rate Limit Exceeded",
                    "rateLimitExceeded",
                    "PERMISSION_DENIED",
                ),
            ),
            part(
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
        let responses = read(&requests, &body);

        assert_eq!(responses.len(), 6);
        assert!(responses[0].result.is_ok());

        let err =
            |i: usize| -> &GmailBatchResponseError { responses[i].result.as_ref().unwrap_err() };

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
    /// answered 503 is worth sending again, a delete or a modify part
    /// answered 503 is not, since it may have landed.
    #[test]
    fn a_5xx_part_is_worth_sending_again_only_to_a_safe_method() {
        let starred = ["STARRED".to_string()];
        let requests = [
            metadata_get("c1"),
            GmailBatchRequest::message_delete("c2", "me", "m2").unwrap(),
            GmailBatchRequest::message_modify("c3", "me", "m3", &starred, &[]).unwrap(),
        ];
        let unavailable = error_json(503, "Backend Error", "backendError", "UNAVAILABLE");
        let status = "HTTP/1.1 503 Service Unavailable";
        let body = [
            part("c1", status, &unavailable),
            part("c2", status, &unavailable),
            part("c3", status, &unavailable),
            close(),
        ]
        .concat();
        let responses = read(&requests, &body);

        let err =
            |i: usize| -> &GmailBatchResponseError { responses[i].result.as_ref().unwrap_err() };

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
            part("d2", "HTTP/1.1 200 OK", &message_json("d2", "")),
            part(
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
        let responses = read(&requests, &body);

        assert!(responses[0].result.as_ref().unwrap_err().is_not_found());
        assert_eq!(responses[1].result.as_ref().unwrap().id, "d2");
    }

    #[test]
    fn reads_quoted_boundary_and_preamble() {
        let requests = [metadata_get("e1")];
        let body = [
            "This is a preamble.\r\n".to_string(),
            part("e1", "HTTP/1.1 200 OK", &message_json("e1", "")),
            close(),
            "an epilogue\r\n".to_string(),
        ]
        .concat();

        let content_type = format!("multipart/mixed; boundary=\"{ANSWER}\"");
        let boundary = multipart_boundary(&content_type).unwrap();
        let responses: Vec<GmailBatchResponse<GmailMessage>> =
            parse_responses(&requests, body.as_bytes(), boundary);

        assert_eq!(boundary, ANSWER);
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
            part(
                "label",
                "HTTP/1.1 200 OK",
                r#"{"id":"INBOX","name":"INBOX","type":"system","messagesTotal":12}"#,
            ),
            close(),
        ]
        .concat();

        let written = written(&requests);
        let responses: Vec<GmailBatchResponse<Value>> =
            parse_responses(&requests, body.as_bytes(), ANSWER);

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
        let stray = |id| part(id, "HTTP/1.1 200 OK", "{}");
        let answer = part("j1", "HTTP/1.1 200 OK", &message_json("j1", ""));

        let body = [stray("x1"), answer.clone(), close()].concat();
        let responses = read(&requests, &body);

        assert_eq!(responses[0].result.as_ref().unwrap().id, "j1");

        let body = [stray("x1"), stray("x2"), answer, close()].concat();
        let responses = read(&requests, &body);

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
            part(
                "n1",
                "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 30",
                &throttled,
            ),
            part("n2", "HTTP/1.1 429 Too Many Requests", &throttled),
            close(),
        ]
        .concat();
        let responses = read(&requests, &body);
        let retry_after = |i: usize| responses[i].result.as_ref().unwrap_err().retry_after();

        assert_eq!(retry_after(0), Some(Duration::from_secs(30)));
        assert_eq!(retry_after(1), None);
    }

    #[test]
    fn writes_message_writes() {
        let json = r#"{"addLabelIds":["STARRED"],"removeLabelIds":[]}"#;
        let len = json.len();
        let expected = format!(
            "--{BOUNDARY}\r\n\
             Content-Type: application/http\r\n\
             Content-ID: <m1>\r\n\
             \r\n\
             POST /gmail/v1/users/me/messages/m1/modify HTTP/1.1\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {len}\r\n\
             \r\n\
             {json}\r\n\
             --{BOUNDARY}\r\n\
             Content-Type: application/http\r\n\
             Content-ID: <m2>\r\n\
             \r\n\
             DELETE /gmail/v1/users/me/messages/m2 HTTP/1.1\r\n\
             Content-Length: 0\r\n\
             \r\n\
             \r\n\
             --{BOUNDARY}\r\n\
             Content-Type: application/http\r\n\
             Content-ID: <m3>\r\n\
             \r\n\
             DELETE /gmail/v1/users/me/messages/m3 HTTP/1.1\r\n\
             Content-Length: 0\r\n\
             \r\n\
             \r\n\
             --{BOUNDARY}\r\n\
             Content-Type: application/http\r\n\
             Content-ID: <m4>\r\n\
             \r\n\
             POST /gmail/v1/users/me/messages/m4/trash HTTP/1.1\r\n\
             Content-Length: 0\r\n\
             \r\n\
             \r\n\
             --{BOUNDARY}\r\n\
             Content-Type: application/http\r\n\
             Content-ID: <m5>\r\n\
             \r\n\
             POST /gmail/v1/users/me/messages/m5/untrash HTTP/1.1\r\n\
             Content-Length: 0\r\n\
             \r\n\
             \r\n\
             --{BOUNDARY}--\r\n"
        );

        assert_eq!(body(&written(&message_writes())), expected);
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
            part(
                "m1",
                "HTTP/1.1 200 OK",
                &message_json("m1", r#""INBOX","STARRED""#),
            ),
            part("m2", "HTTP/1.1 404 Not Found", &not_found),
            format!(
                "--{ANSWER}\r\n\
                 Content-Type: application/http\r\n\
                 Content-ID: <response-m3>\r\n\
                 \r\n\
                 HTTP/1.1 204 No Content\r\n\
                 \r\n\
                 \r\n"
            ),
            part("m4", "HTTP/1.1 200 OK", &message_json("m4", r#""TRASH""#)),
            part("m5", "HTTP/1.1 200 OK", &message_json("m5", r#""INBOX""#)),
            close(),
        ]
        .concat();
        let responses: Vec<GmailBatchResponse<Value>> =
            parse_responses(&message_writes(), body.as_bytes(), ANSWER);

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

    /// The `Debug` of a batch call shows the length of its body, never
    /// the body, which may carry a whole message.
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

    /// The message of a call's error says its own level only, never the
    /// message of its source.
    #[test]
    fn no_error_message_repeats_its_source() {
        let json = from_str::<u8>("x").unwrap_err();
        let err = GmailBatchResponseError::ParseResponse(json);
        let top = err.to_string();
        let source = err.source().unwrap();

        assert!(
            !top.contains(&source.to_string()),
            "{top:?} repeats {source}"
        );
    }
}
