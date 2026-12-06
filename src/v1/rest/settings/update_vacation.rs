//! Update the Gmail vacation settings (`users.settings.updateVacation`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/updateVacation>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::GmailVacationSettings,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine updating the Gmail vacation responder settings
/// (`users.settings.updateVacation`).
///
/// Sends the `users.settings.updateVacation` request wrapping the given
/// settings.
pub async fn gmail_vacation_update<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    settings: GmailVacationSettings,
) -> Result<GmailVacationSettings, GmailSendError> {
    debug!("prepare gmail vacation settings update");
    trace!("settings: {settings:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "vacation"])?;
    let request = gmail_request_json(http_auth, "PUT", url, &settings)?;

    let out = gmail_send(io, request).await?;

    debug!("vacation settings updated");
    trace!("out: {out:?}");

    Ok(out)
}
