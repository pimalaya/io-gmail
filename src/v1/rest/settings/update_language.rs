//! Update the Gmail language settings (`users.settings.updateLanguage`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/updateLanguage>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::settings::GmailLanguageSettings,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine updating the Gmail display language settings
/// (`users.settings.updateLanguage`).
///
/// Sends the `users.settings.updateLanguage` request wrapping the given
/// settings.
pub async fn gmail_language_update<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    settings: GmailLanguageSettings,
) -> Result<GmailLanguageSettings, GmailSendError> {
    debug!("prepare gmail language settings update");
    trace!("settings: {settings:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "language"])?;
    let request = gmail_request_json(auth, "PUT", url, &settings)?;

    let out = gmail_send(io, request).await?;

    debug!("language settings updated");
    trace!("out: {out:?}");

    Ok(out)
}
