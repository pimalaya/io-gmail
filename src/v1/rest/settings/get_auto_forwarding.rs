//! # Auto-forwarding get
//!
//! Get the Gmail auto-forwarding settings (`users.settings.getAutoForwarding`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/getAutoForwarding>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::GmailAutoForwarding,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting the Gmail auto-forwarding settings
/// (`users.settings.getAutoForwarding`).
///
/// Sends the `users.settings.getAutoForwarding` request for the given
/// user.
pub async fn gmail_auto_forwarding_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailAutoForwarding, GmailSendError> {
    debug!("prepare gmail auto-forwarding settings retrieval");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "autoForwarding"])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("auto-forwarding settings retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
