//! Get the Gmail language settings (`users.settings.getLanguage`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/getLanguage>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::settings::GmailLanguageSettings,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting the Gmail display language settings
/// (`users.settings.getLanguage`).
///
/// Sends the `users.settings.getLanguage` request for the given user.
pub async fn gmail_language_get<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
) -> Result<GmailLanguageSettings, GmailSendError> {
    debug!("prepare gmail language settings retrieval");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "language"])?;
    let request = gmail_request(auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("language settings retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
