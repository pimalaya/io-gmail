//! # Send-as update
//!
//! Update a Gmail send-as alias (`users.settings.sendAs.update`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.sendAs/update>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::send_as::GmailSendAs,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine updating a send-as alias of a Gmail account
/// (`users.settings.sendAs.update`).
///
/// Sends the `users.settings.sendAs.update` request for the given alias.
pub async fn gmail_send_as_update<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    send_as_email: &str,
    send_as: &GmailSendAs,
) -> Result<GmailSendAs, GmailSendError> {
    debug!("prepare gmail send-as alias update");
    trace!("send_as_email: {send_as_email:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "sendAs", send_as_email])?;
    let request = gmail_request_json(http_auth, "PUT", url, send_as)?;

    let out = gmail_send(io, request).await?;

    debug!("send-as alias updated");
    trace!("out: {out:?}");

    Ok(out)
}
