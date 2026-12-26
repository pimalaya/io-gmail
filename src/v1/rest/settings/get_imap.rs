//! # IMAP settings get
//!
//! Get the Gmail IMAP settings (`users.settings.getImap`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/getImap>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::GmailImapSettings,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting the Gmail IMAP access settings
/// (`users.settings.getImap`).
///
/// Sends the `users.settings.getImap` request for the given user.
pub async fn gmail_imap_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailImapSettings, GmailSendError> {
    debug!("prepare gmail imap settings retrieval");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "imap"])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("imap settings retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
