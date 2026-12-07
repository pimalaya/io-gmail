//! # Message delete
//!
//! Delete a Gmail message (`users.messages.delete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/delete>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use url::Url;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// Gmail REST message permanent deletion, yielding no response body.
///
/// Sends the `users.messages.delete` request for the given
/// message id.
pub async fn gmail_message_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail message deletion");
    trace!("id: {id:?}");

    let url = gmail_message_delete_url(user_id, id)?;
    let request = gmail_request(http_auth, "DELETE", url)?;

    let out = gmail_send(io, request).await?;

    debug!("message deleted");
    trace!("out: {out:?}");

    Ok(out)
}

/// Builds the `users.messages.delete` URL, shared with the batched
/// form of the same call ([`GmailBatchRequest::message_delete`][batch]).
///
/// [batch]: crate::v1::batch::GmailBatchRequest::message_delete
pub fn gmail_message_delete_url(user_id: &str, id: &str) -> Result<Url, GmailSendError> {
    gmail_api_url(&["users", user_id, "messages", id])
}
