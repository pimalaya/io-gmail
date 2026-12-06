//! Patch a Gmail send-as alias (`users.settings.sendAs.patch`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.sendAs/patch>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::settings::send_as::GmailSendAs,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine patching a send-as alias of a Gmail account
/// (`users.settings.sendAs.patch`).
///
/// Sends the `users.settings.sendAs.patch` request for the given alias.
pub async fn gmail_send_as_patch<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    send_as_email: &str,
    send_as: &GmailSendAs,
) -> Result<GmailSendAs, GmailSendError> {
    debug!("prepare gmail send-as alias patch");
    trace!("send_as: {send_as:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "sendAs", send_as_email])?;
    let request = gmail_request_json(auth, "PATCH", url, send_as)?;

    let out = gmail_send(io, request).await?;

    debug!("send-as alias patched");
    trace!("out: {out:?}");

    Ok(out)
}
