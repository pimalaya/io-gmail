//! # Message get
//!
//! Get a Gmail message (`users.messages.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/get>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc3986::query::http_query_field_serialize};
use log::{debug, trace};
use secrecy::SecretString;
use url::Url;

use crate::v1::{
    rest::messages::{GmailMessage, GmailMessageFormat},
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST message retrieval, wrapping a `GmailMessage` response.
///
/// Sends the `users.messages.get` request for the given message id.
///
/// `metadata_headers` filters the returned headers, and only
/// applies when the format is [`GmailMessageFormat::Metadata`].
pub async fn gmail_message_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
    format: GmailMessageFormat,
    metadata_headers: &[&str],
) -> Result<GmailMessage, GmailSendError> {
    debug!("prepare gmail message retrieval");
    trace!("id: {id:?}");

    let url = gmail_message_get_url(user_id, id, format, metadata_headers)?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("message retrieved");
    trace!("out: {out:?}");

    Ok(out)
}

/// Builds the `users.messages.get` URL, shared with the batched
/// form of the same call ([`GmailBatchRequest::message_get`][batch]).
///
/// [batch]: crate::v1::batch::GmailBatchRequest::message_get
pub fn gmail_message_get_url(
    user_id: &str,
    id: &str,
    format: GmailMessageFormat,
    metadata_headers: &[&str],
) -> Result<Url, GmailSendError> {
    let mut url = gmail_api_url(&["users", user_id, "messages", id])?;

    {
        let mut query = url.query_pairs_mut();
        query.extend_pairs(http_query_field_serialize("format", &format)?);

        if matches!(format, GmailMessageFormat::Metadata) {
            for header in metadata_headers {
                query.append_pair("metadataHeaders", header);
            }
        }
    }

    Ok(url)
}
