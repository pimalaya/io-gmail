//! Get a Gmail thread (`users.threads.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.threads/get>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    query::to_field_pairs,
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
    auth: &HttpAuthBearer,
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
        query.extend_pairs(to_field_pairs("format", &format)?);

        if matches!(format, GmailMessageFormat::Metadata) {
            for header in metadata_headers {
                query.append_pair("metadataHeaders", header);
            }
        }
    }

    let request = gmail_request(auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("thread retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
