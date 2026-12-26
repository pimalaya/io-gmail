//! # Label delete
//!
//! Delete a Gmail label (`users.labels.delete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.labels/delete>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// I/O-free coroutine deleting a Gmail label by id (`users.labels.delete`).
///
/// Sends the `users.labels.delete` request for the given label id.
pub async fn gmail_label_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail label deletion");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "labels", id])?;
    let request = gmail_request(http_auth, "DELETE", url)?;

    let out = gmail_send(io, request).await?;

    debug!("label deleted");
    trace!("out: {out:?}");

    Ok(out)
}
