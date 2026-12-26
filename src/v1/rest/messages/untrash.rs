//! # Message untrash
//!
//! Untrash a Gmail message (`users.messages.untrash`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/untrash>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use url::Url;

use crate::v1::{
    rest::messages::GmailMessage,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST message untrashing, wrapping the updated `GmailMessage`.
///
/// Sends the `users.messages.untrash` request for the given
/// message id.
pub async fn gmail_message_untrash<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
) -> Result<GmailMessage, GmailSendError> {
    debug!("prepare gmail message untrashing");
    trace!("id: {id:?}");

    let url = gmail_message_untrash_url(user_id, id)?;
    let request = gmail_request(http_auth, "POST", url)?;

    let out = gmail_send(io, request).await?;

    debug!("message untrashed");
    trace!("out: {out:?}");

    Ok(out)
}

/// Builds the `users.messages.untrash` URL, shared with the batched
/// form of the same call ([`GmailBatchRequest::message_untrash`][batch]).
///
/// [batch]: crate::v1::batch::GmailBatchRequest::message_untrash
pub fn gmail_message_untrash_url(user_id: &str, id: &str) -> Result<Url, GmailSendError> {
    gmail_api_url(&["users", user_id, "messages", id, "untrash"])
}
