//! Create a Gmail draft (`users.drafts.create`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.drafts/create>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::drafts::GmailDraft,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// Gmail REST draft creation, wrapping the created `GmailDraft`.
///
/// Sends the `users.drafts.create` request wrapping the given draft.
pub async fn gmail_draft_create<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    draft: &GmailDraft,
) -> Result<GmailDraft, GmailSendError> {
    debug!("prepare gmail draft creation");
    trace!("draft: {draft:?}");

    let url = gmail_api_url(&["users", user_id, "drafts"])?;
    let request = gmail_request_json(auth, "POST", url, draft)?;

    let out = gmail_send(io, request).await?;

    debug!("draft created");
    trace!("out: {out:?}");

    Ok(out)
}
