//! Update the Gmail POP settings (`users.settings.updatePop`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings/updatePop>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::settings::GmailPopSettings,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine updating the Gmail POP access settings
/// (`users.settings.updatePop`).
///
/// Sends the `users.settings.updatePop` request wrapping the given
/// settings.
pub async fn gmail_pop_update<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    settings: GmailPopSettings,
) -> Result<GmailPopSettings, GmailSendError> {
    debug!("prepare gmail pop settings update");
    trace!("settings: {settings:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "pop"])?;
    let request = gmail_request_json(auth, "PUT", url, &settings)?;

    let out = gmail_send(io, request).await?;

    debug!("pop settings updated");
    trace!("out: {out:?}");

    Ok(out)
}
