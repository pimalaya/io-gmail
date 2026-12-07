//! # Vacation settings get
//!
//! Get the Gmail vacation settings (`users.settings.getVacation`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/getVacation>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::GmailVacationSettings,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting the Gmail vacation responder settings
/// (`users.settings.getVacation`).
///
/// Sends the `users.settings.getVacation` request for the given user.
pub async fn gmail_vacation_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailVacationSettings, GmailSendError> {
    debug!("prepare gmail vacation settings retrieval");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "vacation"])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("vacation settings retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
