//! # Message insert
//!
//! Insert a Gmail message (`users.messages.insert`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/insert>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc3986::query::http_query_field_serialize};
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::messages::{GmailInternalDateSource, GmailMessage},
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// Gmail REST message insert, wrapping the inserted `GmailMessage`.
///
/// Sends the `users.messages.insert` request for the given message.
///
/// `deleted` marks the message as permanently deleted (not
/// trashed), visible only in Google Vault.
pub async fn gmail_message_insert<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    message: &GmailMessage,
    internal_date_source: Option<GmailInternalDateSource>,
    deleted: bool,
) -> Result<GmailMessage, GmailSendError> {
    debug!("prepare gmail message insertion");

    let mut url = gmail_api_url(&["users", user_id, "messages"])?;

    {
        let mut query = url.query_pairs_mut();

        query.extend_pairs(http_query_field_serialize(
            "internalDateSource",
            &internal_date_source,
        )?);

        if deleted {
            query.append_pair("deleted", "true");
        }
    }

    let request = gmail_request_json(http_auth, "POST", url, message)?;

    let out = gmail_send(io, request).await?;

    debug!("message inserted");
    trace!("out: {out:?}");

    Ok(out)
}
