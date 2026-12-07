//! # Gmail std client
//!
//! [`GmailClientStd`], the blocking implementation of [`GmailClient`]:
//! io-http's [`HttpClientStd`], an [`HttpLayer`] keeping one connection per
//! origin over pimalaya-stream's [`NetHost`], so that the API
//! (`gmail.googleapis.com`) and the batch endpoint (`www.googleapis.com`)
//! each keep their own.
//!
//! [`HttpLayer`]: io_http::layer::HttpLayer

use core::{fmt, future::Future};

use alloc::{boxed::Box, string::String, vec::Vec};

use io_http::client::{HttpClient, HttpClientError, HttpClientStd};
use pimalaya_stream::net::NetHost;
use secrecy::SecretString;

use crate::v1::client::{GmailClient, connect::GmailClientOptions, error::GmailClientError};

/// Std-blocking Gmail client: io-http's [`HttpClientStd`], keeping one
/// connection per origin, plus the credential and the mailbox owner.
///
/// Nothing is sent until the first method runs: the connections open as
/// the requests need them.
///
/// The layer resends a request of a safe method (GET) once on a new
/// connection when a reused one fails before any byte of the response. A
/// write lost that way is written once and fails with the network error
/// that lost it ([`GmailClientError::http_send_error`]): its first attempt
/// may have landed, so read the resource again before sending it again,
/// since a landed send would go out twice and a landed delete fail with a
/// 404.
pub struct GmailClientStd {
    http: HttpClientStd,
    /// The `Authorization` header value added to every request
    /// (`Bearer <token>`), to replace before the token expires.
    pub http_auth: SecretString,
    /// Owner of the mailbox the requests target (usually `me`).
    pub user_id: String,
}

impl GmailClientStd {
    /// Builds a client sending `http_auth`, the whole `Authorization`
    /// header value (`Bearer <token>`), with every request, its
    /// connections opened with the TLS and the proxy of `opts` as the
    /// requests need them.
    pub fn new(http_auth: SecretString, opts: GmailClientOptions) -> Self {
        let GmailClientOptions {
            tls,
            proxy,
            user_id,
            read_timeout,
        } = opts;

        let alpn = tls.rustls.alpn.clone();
        let mut http = HttpClientStd::new(NetHost::new(tls, proxy));
        http.read_timeout = read_timeout;

        if !alpn.is_empty() {
            http.layer().alpn = alpn;
        }

        Self {
            http,
            http_auth,
            user_id,
        }
    }

    /// Default ALPN list for Gmail TLS handshakes: `["http/1.1"]`.
    pub fn default_alpn() -> Vec<String> {
        HttpClientStd::default_alpn()
    }

    /// The HTTP client answering the requests: its layer (ALPN, head
    /// limit, probe) and its read timeout are the Gmail client's.
    pub fn http(&mut self) -> &mut HttpClientStd {
        &mut self.http
    }
}

impl GmailClient for GmailClientStd {
    fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, GmailClientError>
    where
        F: Future<Output = Result<T, E>>,
        GmailClientError: From<E>,
    {
        let coroutine = async { Ok::<_, HttpClientError>(coroutine.await) };

        match self.http.run(coroutine) {
            Ok(output) => Ok(output?),
            Err(err) => Err(GmailClientError::Transport(Box::new(err))),
        }
    }

    fn http_auth(&self) -> &SecretString {
        &self.http_auth
    }

    fn user_id(&self) -> &str {
        &self.user_id
    }
}

impl fmt::Debug for GmailClientStd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GmailClientStd")
            .field("http_auth", &self.http_auth)
            .field("user_id", &self.user_id)
            .finish_non_exhaustive()
    }
}
