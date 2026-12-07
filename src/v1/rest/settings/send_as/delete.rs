//! # Send-as delete
//!
//! Delete a Gmail send-as alias (`users.settings.sendAs.delete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.sendAs/delete>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// I/O-free coroutine deleting a send-as alias from a Gmail account
/// (`users.settings.sendAs.delete`).
///
/// Sends the `users.settings.sendAs.delete` request for the given alias.
pub async fn gmail_send_as_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    send_as_email: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail send-as alias deletion");
    trace!("send_as_email: {send_as_email:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "sendAs", send_as_email])?;
    let request = gmail_request(http_auth, "DELETE", url)?;

    let out = gmail_send(io, request).await?;

    debug!("send-as alias deleted");
    trace!("out: {out:?}");

    Ok(out)
}
