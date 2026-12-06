//! Send a Gmail message (`users.messages.send`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/send>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::messages::{GmailMessage, GmailMessageId},
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// Gmail REST message send, wrapping the resulting `GmailMessageId`.
///
/// Sends the `users.messages.send` request for the given message.
pub async fn gmail_message_send<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    message: &GmailMessage,
) -> Result<GmailMessageId, GmailSendError> {
    debug!("prepare gmail message send");
    trace!("message: {message:?}");

    let url = gmail_api_url(&["users", user_id, "messages", "send"])?;
    let request = gmail_request_json(auth, "POST", url, message)?;

    let out = gmail_send(io, request).await?;

    debug!("message sent");
    trace!("out: {out:?}");

    Ok(out)
}
