//! Update a Gmail draft (`users.drafts.update`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.drafts/update>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::drafts::GmailDraft,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// Gmail REST draft update, wrapping the updated `GmailDraft`.
///
/// Sends the `users.drafts.update` request wrapping the given draft,
/// addressed by its id.
pub async fn gmail_draft_update<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    draft: &GmailDraft,
) -> Result<GmailDraft, GmailSendError> {
    debug!("prepare gmail draft update");
    trace!("draft: {draft:?}");

    let id = &draft.id;

    let url = gmail_api_url(&["users", user_id, "drafts", id])?;
    let request = gmail_request_json(auth, "PUT", url, draft)?;

    let out = gmail_send(io, request).await?;

    debug!("draft updated");
    trace!("out: {out:?}");

    Ok(out)
}
