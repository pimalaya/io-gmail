//! # Send-as verify
//!
//! Verify a Gmail send-as alias (`users.settings.sendAs.verify`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.sendAs/verify>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// I/O-free coroutine verifying a Gmail send-as alias
/// (`users.settings.sendAs.verify`).
///
/// Sends the `users.settings.sendAs.verify` request for the given alias.
pub async fn gmail_send_as_verify<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    send_as_email: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail send-as alias verification");
    trace!("send_as_email: {send_as_email:?}");

    let url = gmail_api_url(&[
        "users",
        user_id,
        "settings",
        "sendAs",
        send_as_email,
        "verify",
    ])?;
    let request = gmail_request(http_auth, "POST", url)?;

    let out = gmail_send(io, request).await?;

    debug!("send-as alias verification requested");
    trace!("out: {out:?}");

    Ok(out)
}
