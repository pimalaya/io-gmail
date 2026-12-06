//! Get a Gmail draft (`users.drafts.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.drafts/get>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    query::to_field_pairs,
    rest::{drafts::GmailDraft, messages::GmailMessageFormat},
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST draft retrieval, wrapping a `GmailDraft` response.
///
/// Sends the `users.drafts.get` request for the given draft id
/// and message format.
pub async fn gmail_draft_get<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    id: &str,
    format: GmailMessageFormat,
) -> Result<GmailDraft, GmailSendError> {
    debug!("prepare gmail draft retrieval");
    trace!("id: {id:?}");

    let mut url = gmail_api_url(&["users", user_id, "drafts", id])?;

    {
        let mut query = url.query_pairs_mut();
        query.extend_pairs(to_field_pairs("format", &format)?);
    }

    let request = gmail_request(auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("draft retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
