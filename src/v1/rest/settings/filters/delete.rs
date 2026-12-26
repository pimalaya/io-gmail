//! # Filter delete
//!
//! Delete a Gmail filter (`users.settings.filters.delete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.filters/delete>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// I/O-free coroutine deleting a filter from a Gmail account
/// (`users.settings.filters.delete`).
///
/// Sends the `users.settings.filters.delete` request for the given
/// filter id.
pub async fn gmail_filter_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail filter deletion");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "filters", id])?;
    let request = gmail_request(http_auth, "DELETE", url)?;

    let out = gmail_send(io, request).await?;

    debug!("filter deleted");
    trace!("out: {out:?}");

    Ok(out)
}
