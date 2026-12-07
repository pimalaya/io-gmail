//! # Gmail client error
//!
//! [`GmailClientError`], the error of every client surface, and how a caller
//! finds the network failure behind it.

use core::{error::Error, fmt};

use alloc::boxed::Box;

use io_http::coroutine::{HttpSendError, http_send_error};

use crate::v1::{history_poll::GmailHistoryPollError, send::GmailSendError};

/// Errors returned by the client surfaces.
#[derive(Debug)]
pub enum GmailClientError {
    /// A Gmail exchange failed.
    Send(GmailSendError),
    /// A history poll round failed.
    HistoryPoll(GmailHistoryPollError),
    /// The implementor's own transport failed.
    ///
    /// [`GmailClientStd`] answers its network failures to the coroutine,
    /// so they come back in its error; this variant is for failures
    /// outside any coroutine, such as a JNI upcall or a runtime-specific
    /// socket error.
    ///
    /// [`GmailClientStd`]: crate::v1::client::std::GmailClientStd
    Transport(Box<dyn Error + Send + Sync>),
}

impl GmailClientError {
    /// The HTTP exchange failure this error comes from, if any, whatever
    /// the method: the connection could not be opened
    /// ([`HttpSendError::Connect`], no byte of the request written), was
    /// lost or interrupted once the exchange started
    /// ([`HttpSendError::Net`]), or the response could not be read
    /// ([`HttpSendError::Send`]).
    ///
    /// `None` for a failure of Gmail's own: a status, a redirect, a
    /// response that does not parse, an argument refused; and `None` for a
    /// request refused before any byte of it was sent
    /// ([`HttpSendError::is_refused`]: a URL scheme other than `http` and
    /// `https`, a URL with no host, a head that cannot be serialised),
    /// which fails the same way when sent again.
    ///
    /// It walks the source chain with io-http's [`http_send_error`], so
    /// that a caller tells a network failure from a refusal without
    /// matching every method's error.
    pub fn http_send_error(&self) -> Option<&HttpSendError> {
        match self {
            Self::Transport(err) => http_send_error(err.as_ref()),
            err => http_send_error(err),
        }
    }
}

impl fmt::Display for GmailClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send(err) => fmt::Display::fmt(err, f),
            Self::HistoryPoll(err) => fmt::Display::fmt(err, f),
            Self::Transport(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl Error for GmailClientError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Send(err) => err.source(),
            Self::HistoryPoll(err) => err.source(),
            Self::Transport(err) => err.source(),
        }
    }
}

impl From<GmailSendError> for GmailClientError {
    fn from(err: GmailSendError) -> Self {
        Self::Send(err)
    }
}

impl From<GmailHistoryPollError> for GmailClientError {
    fn from(err: GmailHistoryPollError) -> Self {
        Self::HistoryPoll(err)
    }
}
