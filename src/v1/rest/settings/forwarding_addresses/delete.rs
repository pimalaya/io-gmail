//! # Forwarding address delete
//!
//! Delete a Gmail forwarding address
//! (`users.settings.forwardingAddresses.delete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.forwardingAddresses/delete>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// I/O-free coroutine deleting a forwarding address from a Gmail
/// account (`users.settings.forwardingAddresses.delete`).
///
/// Sends the `users.settings.forwardingAddresses.delete` request for
/// the given forwarding email.
pub async fn gmail_forwarding_address_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    forwarding_email: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail forwarding address deletion");
    trace!("forwarding_email: {forwarding_email:?}");

    let url = gmail_api_url(&[
        "users",
        user_id,
        "settings",
        "forwardingAddresses",
        forwarding_email,
    ])?;
    let request = gmail_request(http_auth, "DELETE", url)?;

    let out = gmail_send(io, request).await?;

    debug!("forwarding address deleted");
    trace!("out: {out:?}");

    Ok(out)
}
