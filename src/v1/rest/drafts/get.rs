//! # Draft get
//!
//! Get a Gmail draft (`users.drafts.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.drafts/get>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc3986::query::http_query_field_serialize};
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::{drafts::GmailDraft, messages::GmailMessageFormat},
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST draft retrieval, wrapping a `GmailDraft` response.
///
/// Sends the `users.drafts.get` request for the given draft id
/// and message format.
pub async fn gmail_draft_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
    format: GmailMessageFormat,
) -> Result<GmailDraft, GmailSendError> {
    debug!("prepare gmail draft retrieval");
    trace!("id: {id:?}");

    let mut url = gmail_api_url(&["users", user_id, "drafts", id])?;

    {
        let mut query = url.query_pairs_mut();
        query.extend_pairs(http_query_field_serialize("format", &format)?);
    }

    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("draft retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
