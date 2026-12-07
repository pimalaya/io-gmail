//! # Delegate create
//!
//! Create a Gmail delegate (`users.settings.delegates.create`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.delegates/create>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::delegates::GmailDelegate,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine creating a delegate on a Gmail account
/// (`users.settings.delegates.create`).
///
/// Sends the `users.settings.delegates.create` request for the given
/// delegate.
pub async fn gmail_delegate_create<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    delegate: &GmailDelegate,
) -> Result<GmailDelegate, GmailSendError> {
    debug!("prepare gmail delegate creation");
    trace!("delegate_email: {:?}", delegate.delegate_email);

    let url = gmail_api_url(&["users", user_id, "settings", "delegates"])?;
    let request = gmail_request_json(http_auth, "POST", url, delegate)?;

    let out = gmail_send(io, request).await?;

    debug!("delegate created");
    trace!("out: {out:?}");

    Ok(out)
}
