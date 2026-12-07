//! The exchange every Gmail coroutine runs.
//!
//! [`gmail_request`], [`gmail_request_json`] and [`gmail_request_with`]
//! build the authorized request (the `Authorization` header value, JSON
//! in and out);
//! [`gmail_send`] asks it with one [`HttpSend`] and parses either the 2xx
//! body or Gmail's error envelope into [`GmailSendError`]. A 3xx fails
//! with [`GmailSendError::UnexpectedRedirect`]: Gmail calls follow no
//! redirect.
//!
//! Gmail API reference: <https://developers.google.com/gmail/api/reference/rest>.
//!
//! # Example
//!
//! A raw call, as a passthrough command would send one:
//!
//! ```rust,no_run
//! use io_gmail::v1::{
//!     client::{GmailClient, GmailClientStd, IO},
//!     send::{gmail_api_url, gmail_request, gmail_send},
//! };
//! use secrecy::SecretString;
//! use serde_json::Value;
//!
//! let http_auth = SecretString::from("Bearer token");
//! let mut client = GmailClientStd::new(http_auth.clone(), Default::default());
//! let url = gmail_api_url(&["users", "me", "labels"]).unwrap();
//! let request = gmail_request(&http_auth, "GET", url).unwrap();
//! let labels: Value = client.run(gmail_send(IO, request)).unwrap();
//!
//! println!("{labels}");
//! ```

use core::{fmt, time::Duration};

use alloc::{
    boxed::Box,
    format,
    string::{String, ToString},
    vec::Vec,
};

use io_free::{io::Io, vocab::Yields};
use io_http::{
    coroutine::{HttpSend, HttpSendError, HttpSendParams, http_send},
    rfc3986::{
        path::{HttpUrlBuildError, http_url_build},
        query::HttpQuerySerializeError,
        redact::HttpUrlLog,
    },
    rfc9110::{request::HttpRequest, response::HttpResponse, send::HttpRedirect},
};
use log::{debug, trace};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;
use url::Url;

/// Base URL of the Gmail REST API v1.
pub const GMAIL_API_BASE: &str = "https://gmail.googleapis.com/gmail/v1/";

/// The Gmail API URL of `segments` under [`GMAIL_API_BASE`], each one
/// percent-encoded as a single path segment, so an id holding `/`, `?` or
/// `#` cannot reach another resource.
///
/// A segment the URL would drop or resolve names no resource and is
/// refused: an empty one, `.`, `..`, or one holding a tab or a line
/// break.
pub fn gmail_api_url(segments: &[&str]) -> Result<Url, GmailSendError> {
    http_url_build(GMAIL_API_BASE, segments).map_err(|err| match err {
        HttpUrlBuildError::InvalidBaseUrl(err, _) => GmailSendError::ParseUrl(err),
        HttpUrlBuildError::InvalidSegment(_) => GmailSendError::InvalidRequest(err.to_string()),
    })
}

/// Unit marker deserialized from empty 2xx bodies (DELETE, batch
/// operations, stop).
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub struct GmailNoResponse;

impl<'de> Deserialize<'de> for GmailNoResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let _ = serde::de::IgnoredAny::deserialize(deserializer)?;
        Ok(Self)
    }
}

/// Errors that can occur during a Gmail exchange.
pub enum GmailSendError {
    /// The HTTP exchange failed: the connection could not open
    /// ([`HttpSendError::Connect`]), was lost
    /// ([`HttpSendError::Net`]), or the response could not be read; or
    /// the request was refused before any byte of it was sent
    /// ([`HttpSendError::is_refused`]).
    Send(HttpSendError),
    /// The request body could not be serialized to JSON.
    SerializeRequest(serde_json::Error),
    /// The 2xx response body could not be parsed as JSON.
    ParseResponse(serde_json::Error),
    /// The request URL could not be built.
    ParseUrl(url::ParseError),
    /// The request was rejected before being sent.
    InvalidRequest(String),
    /// Gmail returned a non-2xx status with its error envelope.
    Api(Box<GmailApiError>),
    /// The server answered with a redirect, to this URL, which is never
    /// followed.
    UnexpectedRedirect(Url),
}

impl fmt::Display for GmailSendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send(_) => write!(f, "Gmail HTTP request failed"),
            Self::SerializeRequest(_) => write!(f, "Gmail request serialization failed"),
            Self::ParseResponse(_) => write!(f, "Gmail response parsing failed"),
            Self::ParseUrl(_) => write!(f, "Gmail URL parsing failed"),
            Self::InvalidRequest(reason) => write!(f, "Invalid Gmail request: {reason}"),
            Self::Api(err) => fmt::Display::fmt(err, f),
            Self::UnexpectedRedirect(url) => {
                let url = HttpUrlLog(url.as_str());
                write!(f, "Gmail server returned an unexpected redirect to {url}")
            }
        }
    }
}

impl core::error::Error for GmailSendError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Send(err) => Some(err),
            Self::SerializeRequest(err) | Self::ParseResponse(err) => Some(err),
            Self::ParseUrl(err) => Some(err),
            Self::Api(err) => err.source(),
            Self::InvalidRequest(_) | Self::UnexpectedRedirect(_) => None,
        }
    }
}

impl From<HttpSendError> for GmailSendError {
    fn from(err: HttpSendError) -> Self {
        Self::Send(err)
    }
}

impl From<url::ParseError> for GmailSendError {
    fn from(err: url::ParseError) -> Self {
        Self::ParseUrl(err)
    }
}

impl fmt::Debug for GmailSendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send(err) => f.debug_tuple("Send").field(err).finish(),
            Self::SerializeRequest(err) => f.debug_tuple("SerializeRequest").field(err).finish(),
            Self::ParseResponse(err) => f.debug_tuple("ParseResponse").field(err).finish(),
            Self::ParseUrl(err) => f.debug_tuple("ParseUrl").field(err).finish(),
            Self::InvalidRequest(reason) => f.debug_tuple("InvalidRequest").field(reason).finish(),
            Self::Api(err) => f.debug_tuple("Api").field(err).finish(),
            Self::UnexpectedRedirect(url) => {
                let url = HttpUrlLog(url.as_str());
                f.debug_tuple("UnexpectedRedirect").field(&url).finish()
            }
        }
    }
}

impl GmailSendError {
    /// Returns the API error when Gmail answered with a non-2xx status.
    pub fn api(&self) -> Option<&GmailApiError> {
        match self {
            Self::Api(err) => Some(err.as_ref()),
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

    /// Whether the error is an API error worth retrying later
    /// ([`GmailApiError::is_retryable`]).
    pub fn is_retryable(&self) -> bool {
        self.api().is_some_and(GmailApiError::is_retryable)
    }

    /// Whether the error is a rate limit answer
    /// ([`GmailApiError::is_rate_limited`]).
    pub fn is_rate_limited(&self) -> bool {
        self.api().is_some_and(GmailApiError::is_rate_limited)
    }

    /// Whether the target of the request does not exist (404).
    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }

    /// Whether a `users.history.list` answer says the `startHistoryId`
    /// is too old or unknown (404): the history cursor expired, and
    /// the caller must start over from a full listing.
    ///
    /// Only meaningful on a history listing, where it is the same test
    /// as [`Self::is_not_found`].
    pub fn is_history_expired(&self) -> bool {
        self.is_not_found()
    }
}

impl From<HttpQuerySerializeError> for GmailSendError {
    fn from(err: HttpQuerySerializeError) -> Self {
        Self::InvalidRequest(err.to_string())
    }
}

/// Gmail's error envelope, read from a non-2xx answer.
///
/// Google answers errors as
/// `{"error":{"code":403,"message":"...","errors":[{"reason":"rateLimitExceeded",...}],"status":"PERMISSION_DENIED","details":[{"reason":"RATE_LIMIT_EXCEEDED",...}]}}`;
/// the reasons and statuses are kept so callers match on codes rather
/// than on the message text.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub struct GmailApiError {
    /// The effective status code: `error.code` when present, the HTTP
    /// status otherwise.
    pub status: u16,
    /// The error message, from the envelope or a summary of the raw
    /// body.
    pub message: String,
    /// The reasons of `error.errors[]`, in order, such as `notFound`,
    /// `rateLimitExceeded`, `userRateLimitExceeded`, `quotaExceeded` or
    /// `dailyLimitExceeded`.
    pub reasons: Vec<String>,
    /// The canonical status of `error.status`, such as `NOT_FOUND`,
    /// `PERMISSION_DENIED` or `RESOURCE_EXHAUSTED`.
    pub google_status: Option<String>,
    /// The reasons of `error.details[]` (`google.rpc.ErrorInfo`), such
    /// as `RATE_LIMIT_EXCEEDED`.
    pub detail_reasons: Vec<String>,
    /// How long the server asked to wait before a retry: the
    /// `Retry-After` header in its seconds form, else the delay of
    /// `error.details[]` (`google.rpc.RetryInfo`).
    pub retry_after: Option<Duration>,
    /// The method of the refused request, as sent: [`gmail_send`] and
    /// the batch fill it in, [`Self::parse`] leaves it empty.
    pub method: String,
}

impl fmt::Display for GmailApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            status, message, ..
        } = self;

        write!(f, "Gmail API returned HTTP {status}: {message}")
    }
}

impl core::error::Error for GmailApiError {}

impl GmailApiError {
    /// Reads Gmail's error envelope out of a non-2xx body, falling back
    /// to a summary of the raw body as message.
    ///
    /// The body tells neither the `Retry-After` header nor the method of
    /// the request: the exchange fills them in.
    pub fn parse(http_status: u16, body: &[u8]) -> Self {
        let (status, message) = parse_api_error(http_status, body);
        let mut err = Self {
            status,
            message,
            ..Default::default()
        };

        if let Ok(envelope) = serde_json::from_slice::<ErrorEnvelope>(body) {
            let error = envelope.error;
            err.reasons = error.errors.into_iter().filter_map(|e| e.reason).collect();
            err.google_status = error.status;
            err.retry_after = error
                .details
                .iter()
                .find_map(|d| d.retry_delay.as_ref()?.as_str().and_then(parse_delay));
            err.detail_reasons = error.details.into_iter().filter_map(|d| d.reason).collect();
        }

        err
    }

    /// Whether `reason` is one of [`Self::reasons`] or
    /// [`Self::detail_reasons`].
    pub fn has_reason(&self, reason: &str) -> bool {
        self.reasons
            .iter()
            .chain(&self.detail_reasons)
            .any(|r| r == reason)
    }

    /// Whether Google throttled the request: a 429, a
    /// `RESOURCE_EXHAUSTED` status, or a 403 whose reason is
    /// `rateLimitExceeded`, `userRateLimitExceeded`, `quotaExceeded`
    /// (per-minute quotas such as "Units per minute per user") or
    /// `RATE_LIMIT_EXCEEDED`.
    ///
    /// The daily quota (`dailyLimitExceeded`) is not a rate limit:
    /// waiting a minute does not lift it.
    pub fn is_rate_limited(&self) -> bool {
        if self.status == 429 || self.google_status.as_deref() == Some("RESOURCE_EXHAUSTED") {
            return true;
        }

        self.status == 403
            && [
                "rateLimitExceeded",
                "userRateLimitExceeded",
                "quotaExceeded",
                "RATE_LIMIT_EXCEEDED",
            ]
            .iter()
            .any(|reason| self.has_reason(reason))
    }

    /// Whether the request is worth sending again later: rate limited
    /// ([`Self::is_rate_limited`]), whatever its method, since Google
    /// took none of it; or a transient 5xx (500, 502, 503, 504) to a safe
    /// method (GET, HEAD, OPTIONS, TRACE).
    ///
    /// A write answered by a 5xx may have landed, so it is not worth
    /// sending again as it is: read the resource again first. An error
    /// whose [`Self::method`] is empty, built by [`Self::parse`], reads
    /// as a write.
    pub fn is_retryable(&self) -> bool {
        let transient = matches!(self.status, 500 | 502 | 503 | 504);
        let safe = matches!(self.method.as_str(), "GET" | "HEAD" | "OPTIONS" | "TRACE");

        self.is_rate_limited() || (transient && safe)
    }

    /// Whether the target of the request does not exist (404).
    pub fn is_not_found(&self) -> bool {
        self.status == 404
    }
}
/// Builds an authorized, bodiless Gmail request: `method` on `url`,
/// accepting JSON.
///
/// A header value holding a control character is refused.
pub fn gmail_request(
    http_auth: &SecretString,
    method: &str,
    url: Url,
) -> Result<HttpRequest, GmailSendError> {
    gmail_request_with(http_auth, method, url, None, Vec::new())
}

/// Builds an authorized Gmail request: `method` on `url` with `body` as
/// JSON.
///
/// The body is serialized first, then the header value checked as
/// [`gmail_request`] does.
pub fn gmail_request_json<B: Serialize + ?Sized>(
    http_auth: &SecretString,
    method: &str,
    url: Url,
    body: &B,
) -> Result<HttpRequest, GmailSendError> {
    let body = serde_json::to_vec(body).map_err(GmailSendError::SerializeRequest)?;
    gmail_request_with(http_auth, method, url, Some("application/json"), body)
}

/// Builds an authorized Gmail request: `method` on `url`, accepting JSON,
/// carrying `body` under `content_type` when given.
///
/// A header value holding a control character is refused.
pub fn gmail_request_with(
    http_auth: &SecretString,
    method: &str,
    url: Url,
    content_type: Option<&str>,
    body: Vec<u8>,
) -> Result<HttpRequest, GmailSendError> {
    let authorization = gmail_authorization(http_auth)?;

    debug!("prepare request to send");
    trace!("method: {method}");
    trace!("url: {}", HttpUrlLog(url.as_str()));
    trace!("body: {} bytes", body.len());

    let mut request = HttpRequest::get(url)
        .header("Accept", "application/json")
        .header("Authorization", authorization)
        .body(body);

    if let Some(content_type) = content_type {
        request = request.header("Content-Type", content_type);
    }

    request.method = method.into();

    Ok(request)
}

/// Sends `request` and parses its 2xx JSON body into `T`.
///
/// An empty 2xx body (a DELETE, or a list endpoint with an empty
/// collection such as `settings.filters.list`) reads as `{}`:
/// [`GmailNoResponse`] ignores it and struct responses fall back to their
/// `#[serde(default)]` fields, where `null` would fail every struct
/// response.
///
/// The response is held as its body alone while it is parsed, so that
/// reading it holds no more than the body beside the value parsed from
/// it.
pub async fn gmail_send<V, T>(io: Io<V>, request: HttpRequest) -> Result<T, GmailSendError>
where
    V: Yields<HttpSend>,
    T: DeserializeOwned,
{
    let HttpResponse { body, .. } = gmail_exchange(io, request).await?;

    let body = if body.is_empty() {
        b"{}".as_slice()
    } else {
        body.as_slice()
    };

    serde_json::from_slice(body).map_err(GmailSendError::ParseResponse)
}

/// Sends `request` with one [`HttpSend`] and gives its 2xx response.
///
/// A redirect fails with [`GmailSendError::UnexpectedRedirect`], any
/// other non-2xx status with [`GmailSendError::Api`], its delay taken
/// from the `Retry-After` header first.
pub(crate) async fn gmail_exchange<V: Yields<HttpSend>>(
    io: Io<V>,
    request: HttpRequest,
) -> Result<HttpResponse, GmailSendError> {
    let url = request.url.clone();
    let method = request.method.clone();

    debug!("send gmail request");
    trace!("url: {}", HttpUrlLog(url.as_str()));

    let response = http_send(io, HttpSendParams::new(request)).await?;

    if let Some(redirect) = HttpRedirect::from_response(&url, &response) {
        return Err(GmailSendError::UnexpectedRedirect(redirect.url));
    }

    if !response.status.is_success() {
        let mut err = GmailApiError::parse(*response.status, &response.body);
        let delay = response.header("retry-after").and_then(parse_delay);

        err.retry_after = delay.or(err.retry_after);
        err.method = method;

        return Err(GmailSendError::Api(Box::new(err)));
    }

    Ok(response)
}

#[derive(Debug, Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Debug, Deserialize)]
struct ErrorBody {
    code: Option<u16>,
    message: Option<String>,
    #[serde(default)]
    errors: Vec<ErrorItem>,
    status: Option<String>,
    #[serde(default)]
    details: Vec<ErrorItem>,
}

/// An item of `error.errors[]` or `error.details[]`, of which only the
/// reason and the retry delay are kept.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorItem {
    reason: Option<String>,
    /// Read loosely, so that an unexpected shape cannot fail the envelope.
    retry_delay: Option<Value>,
}

/// Parses Gmail's JSON error envelope, falling back to a summary of the
/// raw body; returns the effective status code and message.
pub fn parse_api_error(http_status: u16, body: &[u8]) -> (u16, String) {
    if let Ok(envelope) = serde_json::from_slice::<ErrorEnvelope>(body) {
        let status = envelope.error.code.unwrap_or(http_status);
        let message = envelope
            .error
            .message
            .filter(|message| !message.trim().is_empty())
            .unwrap_or_else(|| String::from("unknown Gmail API error"));
        return (status, message);
    }

    let message = summarize_body(body);

    if message.is_empty() {
        (http_status, String::from("unknown Gmail API error"))
    } else {
        (http_status, message)
    }
}

/// Maximum length of a summarised error body, in characters.
const SUMMARY_LEN: usize = 200;

/// Number of leading bytes of an error body a summary is made from.
const SUMMARY_SCAN_LEN: usize = 4096;

/// Boils a body that is not an error envelope down to one readable
/// line: the `title` of an HTML page, else its text without markup,
/// whitespace collapsed, capped at [`SUMMARY_LEN`] characters.
fn summarize_body(body: &[u8]) -> String {
    let body = String::from_utf8_lossy(&body[..body.len().min(SUMMARY_SCAN_LEN)]);
    let text = element_text(&body, "title").unwrap_or_else(|| strip_markup(&body));
    let text = text.trim();

    match text.char_indices().nth(SUMMARY_LEN) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The trimmed text of the first `<local>` element, when it has any.
fn element_text(body: &str, local: &str) -> Option<String> {
    let open = format!("<{local}>");
    let start = body.find(&open)? + open.len();
    let rest = &body[start..];
    let end = rest.find("</")?;
    let text = rest[..end].trim();

    (!text.is_empty()).then(|| text.to_string())
}

/// Drops every `<...>` tag and collapses the remaining whitespace.
fn strip_markup(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut in_tag = false;

    for ch in body.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if in_tag => continue,
            ch if ch.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            ch => out.push(ch),
        }
    }

    out
}

/// Reads a delay in seconds: the `Retry-After` header (`120`) or the
/// `retryDelay` of the envelope (`1.5s`). A date reads as none.
pub(crate) fn parse_delay(value: &str) -> Option<Duration> {
    let value = value.trim();
    let value = value.strip_suffix('s').unwrap_or(value);
    let (secs, frac) = value.split_once('.').unwrap_or((value, ""));

    if secs.is_empty() || !secs.chars().chain(frac.chars()).all(|c| c.is_ascii_digit()) {
        return None;
    }

    let secs = secs.parse().ok()?;
    let nanos = frac.bytes().chain([b'0'; 9]).take(9);
    let nanos = nanos.fold(0, |nanos, digit| nanos * 10 + u32::from(digit - b'0'));

    Some(Duration::new(secs, nanos))
}

/// The `Authorization` header value `http_auth` exposes, refused when it
/// holds a control character.
pub(crate) fn gmail_authorization(http_auth: &SecretString) -> Result<String, GmailSendError> {
    let authorization = http_auth.expose_secret().to_string();

    if authorization.chars().any(char::is_control) {
        let message = "Authorization header value holds a control character";
        return Err(GmailSendError::InvalidRequest(message.to_string()));
    }

    Ok(authorization)
}

#[cfg(test)]
mod tests {
    use alloc::{string::ToString, vec};

    use io_free::io::Io;
    use io_http::{
        coroutine::{Http, HttpSendError},
        rfc9112::send::Http11SendError,
    };
    use secrecy::SecretString;
    use serde_json::Value;

    use crate::{
        script::*,
        v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send},
    };

    const IO: Io<Http> = Io::new();

    fn get(path: &[&str]) -> io_http::rfc9110::request::HttpRequest {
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

        let debug = alloc::format!("{err:?}");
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
}
