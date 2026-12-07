//! # Message trash
//!
//! Trash a Gmail message (`users.messages.trash`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/trash>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use url::Url;

use crate::v1::{
    rest::messages::GmailMessage,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST message trashing, wrapping the updated `GmailMessage`.
///
/// Sends the `users.messages.trash` request for the given message id.
pub async fn gmail_message_trash<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
) -> Result<GmailMessage, GmailSendError> {
    debug!("prepare gmail message trashing");
    trace!("id: {id:?}");

    let url = gmail_message_trash_url(user_id, id)?;
    let request = gmail_request(http_auth, "POST", url)?;

    let out = gmail_send(io, request).await?;

    debug!("message trashed");
    trace!("out: {out:?}");

    Ok(out)
}

/// Builds the `users.messages.trash` URL, shared with the batched
/// form of the same call ([`GmailBatchRequest::message_trash`][batch]).
///
/// [batch]: crate::v1::batch::GmailBatchRequest::message_trash
pub fn gmail_message_trash_url(user_id: &str, id: &str) -> Result<Url, GmailSendError> {
    gmail_api_url(&["users", user_id, "messages", id, "trash"])
}
