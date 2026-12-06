//! Update the Gmail IMAP settings (`users.settings.updateImap`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/updateImap>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::GmailImapSettings,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine updating the Gmail IMAP access settings
/// (`users.settings.updateImap`).
///
/// Sends the `users.settings.updateImap` request wrapping the given
/// settings.
pub async fn gmail_imap_update<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    settings: GmailImapSettings,
) -> Result<GmailImapSettings, GmailSendError> {
    debug!("prepare gmail imap settings update");
    trace!("settings: {settings:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "imap"])?;
    let request = gmail_request_json(http_auth, "PUT", url, &settings)?;

    let out = gmail_send(io, request).await?;

    debug!("imap settings updated");
    trace!("out: {out:?}");

    Ok(out)
}
