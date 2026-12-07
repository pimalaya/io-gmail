//! # Forwarding address get
//!
//! Get a Gmail forwarding address (`users.settings.forwardingAddresses.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.forwardingAddresses/get>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::forwarding_addresses::GmailForwardingAddress,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting a forwarding address of a Gmail account
/// (`users.settings.forwardingAddresses.get`).
///
/// Sends the `users.settings.forwardingAddresses.get` request for
/// the given forwarding email.
pub async fn gmail_forwarding_address_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    forwarding_email: &str,
) -> Result<GmailForwardingAddress, GmailSendError> {
    debug!("prepare gmail forwarding address retrieval");
    trace!("forwarding_email: {forwarding_email:?}");

    let url = gmail_api_url(&[
        "users",
        user_id,
        "settings",
        "forwardingAddresses",
        forwarding_email,
    ])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("forwarding address retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
