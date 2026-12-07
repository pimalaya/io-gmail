//! # Gmail client connect
//!
//! [`GmailClientOptions`], how a client opens its connections, which it does
//! as the requests need them: no runtime in it, any client may take it.

use core::time::Duration;

use alloc::string::String;

use io_http::client::HTTP_READ_TIMEOUT;
use pimalaya_stream::{proxy::Proxy, tls::Tls};

/// Optional settings of a Gmail client.
///
/// The default uses the TLS backend default, resolves the proxy from the
/// environment, targets the mailbox `me` and waits io-http's
/// [`HTTP_READ_TIMEOUT`], 60 s, for a read.
#[derive(Clone, Debug)]
pub struct GmailClientOptions {
    /// How `https` connections are secured. A non-empty `tls.rustls.alpn`
    /// replaces the ALPN protocols offered; empty, the default, offers
    /// [`GmailClientStd::default_alpn`] (`http/1.1`).
    ///
    /// [`GmailClientStd::default_alpn`]: crate::v1::client::std::GmailClientStd::default_alpn
    pub tls: Tls,
    /// How the connections reach the API: [`Proxy::System`] resolves it
    /// from the environment, [`Proxy::None`] connects directly.
    pub proxy: Proxy,
    /// Owner of the mailbox the requests target (`me` by default).
    pub user_id: String,
    /// How long a read waits for the server, `None` waiting for ever. It
    /// bounds the connect, the TLS handshake and each write too.
    pub read_timeout: Option<Duration>,
}

impl Default for GmailClientOptions {
    fn default() -> Self {
        Self {
            tls: Tls::default(),
            proxy: Proxy::default(),
            user_id: String::from("me"),
            read_timeout: Some(HTTP_READ_TIMEOUT),
        }
    }
}
