//! # Send-as create
//!
//! Create a Gmail send-as alias (`users.settings.sendAs.create`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.sendAs/create>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::send_as::GmailSendAs,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine creating a send-as alias on a Gmail account
/// (`users.settings.sendAs.create`).
///
/// Sends the `users.settings.sendAs.create` request for the given alias.
pub async fn gmail_send_as_create<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    send_as: &GmailSendAs,
) -> Result<GmailSendAs, GmailSendError> {
    debug!("prepare gmail send-as alias creation");
    trace!("send_as_email: {:?}", send_as.send_as_email);

    let url = gmail_api_url(&["users", user_id, "settings", "sendAs"])?;
    let request = gmail_request_json(http_auth, "POST", url, send_as)?;

    let out = gmail_send(io, request).await?;

    debug!("send-as alias created");
    trace!("out: {out:?}");

    Ok(out)
}
