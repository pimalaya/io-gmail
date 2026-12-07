//! # Thread get
//!
//! Get a Gmail thread (`users.threads.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.threads/get>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc3986::query::http_query_field_serialize};
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::{messages::GmailMessageFormat, threads::GmailThread},
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST thread retrieval, wrapping a `GmailThread` response.
///
/// Sends the `users.threads.get` request for the given thread id
/// and message format.
///
/// The metadata headers only apply when the format is
/// [`GmailMessageFormat::Metadata`].
pub async fn gmail_thread_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
    format: GmailMessageFormat,
    metadata_headers: &[&str],
) -> Result<GmailThread, GmailSendError> {
    debug!("prepare gmail thread retrieval");
    trace!("id: {id:?}");

    let mut url = gmail_api_url(&["users", user_id, "threads", id])?;

    {
        let mut query = url.query_pairs_mut();
        query.extend_pairs(http_query_field_serialize("format", &format)?);

        if matches!(format, GmailMessageFormat::Metadata) {
            for header in metadata_headers {
                query.append_pair("metadataHeaders", header);
            }
        }
    }

    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("thread retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
