//! # Attachment get
//!
//! Get a Gmail message attachment (`users.messages.attachments.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages.attachments/get>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::messages::GmailMessagePartBody,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST attachment retrieval, wrapping a `GmailMessagePartBody`.
///
/// Sends the `users.messages.attachments.get` request for the
/// given message and attachment ids.
pub async fn gmail_attachment_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    message_id: &str,
    id: &str,
) -> Result<GmailMessagePartBody, GmailSendError> {
    debug!("prepare gmail attachment retrieval");
    trace!("message_id: {message_id:?}");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "messages", message_id, "attachments", id])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("attachment retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
