//! Update the Gmail auto-forwarding settings
//! (`users.settings.updateAutoForwarding`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/updateAutoForwarding>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::GmailAutoForwarding,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine updating the Gmail auto-forwarding settings
/// (`users.settings.updateAutoForwarding`).
///
/// Sends the `users.settings.updateAutoForwarding` request wrapping the
/// given settings.
pub async fn gmail_auto_forwarding_update<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    settings: GmailAutoForwarding,
) -> Result<GmailAutoForwarding, GmailSendError> {
    debug!("prepare gmail auto-forwarding settings update");
    trace!("settings: {settings:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "autoForwarding"])?;
    let request = gmail_request_json(http_auth, "PUT", url, &settings)?;

    let out = gmail_send(io, request).await?;

    debug!("auto-forwarding settings updated");
    trace!("out: {out:?}");

    Ok(out)
}
