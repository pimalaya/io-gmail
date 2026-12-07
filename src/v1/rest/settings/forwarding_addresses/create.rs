//! # Forwarding address create
//!
//! Create a Gmail forwarding address
//! (`users.settings.forwardingAddresses.create`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.forwardingAddresses/create>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::forwarding_addresses::GmailForwardingAddress,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine creating a forwarding address on a Gmail account
/// (`users.settings.forwardingAddresses.create`).
///
/// Sends the `users.settings.forwardingAddresses.create` request for
/// the given forwarding address.
pub async fn gmail_forwarding_address_create<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    address: &GmailForwardingAddress,
) -> Result<GmailForwardingAddress, GmailSendError> {
    debug!("prepare gmail forwarding address creation");
    trace!("forwarding_email: {:?}", address.forwarding_email);

    let url = gmail_api_url(&["users", user_id, "settings", "forwardingAddresses"])?;
    let request = gmail_request_json(http_auth, "POST", url, address)?;

    let out = gmail_send(io, request).await?;

    debug!("forwarding address created");
    trace!("out: {out:?}");

    Ok(out)
}
