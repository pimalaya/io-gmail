//! # Send-as get
//!
//! Get a Gmail send-as alias (`users.settings.sendAs.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.sendAs/get>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::send_as::GmailSendAs,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting a send-as alias of a Gmail account
/// (`users.settings.sendAs.get`).
///
/// Sends the `users.settings.sendAs.get` request for the given alias.
pub async fn gmail_send_as_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    send_as_email: &str,
) -> Result<GmailSendAs, GmailSendError> {
    debug!("prepare gmail send-as alias retrieval");
    trace!("send_as_email: {send_as_email:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "sendAs", send_as_email])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("send-as alias retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
