//! # Delegate get
//!
//! Get a Gmail delegate (`users.settings.delegates.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.delegates/get>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::delegates::GmailDelegate,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting a delegate of a Gmail account
/// (`users.settings.delegates.get`).
///
/// Sends the `users.settings.delegates.get` request for the given
/// delegate email.
pub async fn gmail_delegate_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    delegate_email: &str,
) -> Result<GmailDelegate, GmailSendError> {
    debug!("prepare gmail delegate retrieval");
    trace!("delegate_email: {delegate_email:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "delegates", delegate_email])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("delegate retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
