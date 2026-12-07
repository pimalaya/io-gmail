//! # Delegate delete
//!
//! Delete a Gmail delegate (`users.settings.delegates.delete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.delegates/delete>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// I/O-free coroutine deleting a delegate from a Gmail account
/// (`users.settings.delegates.delete`).
///
/// Sends the `users.settings.delegates.delete` request for the given
/// delegate email.
pub async fn gmail_delegate_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    delegate_email: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail delegate deletion");
    trace!("delegate_email: {delegate_email:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "delegates", delegate_email])?;
    let request = gmail_request(http_auth, "DELETE", url)?;

    let out = gmail_send(io, request).await?;

    debug!("delegate deleted");
    trace!("out: {out:?}");

    Ok(out)
}
