//! # Draft send
//!
//! Send a Gmail draft (`users.drafts.send`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.drafts/send>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::{drafts::GmailDraft, messages::GmailMessageId},
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// Gmail REST draft send, wrapping the resulting `GmailMessageId`.
///
/// Sends the `users.drafts.send` request wrapping the given draft.
pub async fn gmail_draft_send<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    draft: &GmailDraft,
) -> Result<GmailMessageId, GmailSendError> {
    debug!("prepare gmail draft send");
    trace!("id: {:?}", draft.id);

    let url = gmail_api_url(&["users", user_id, "drafts", "send"])?;
    let request = gmail_request_json(http_auth, "POST", url, draft)?;

    let out = gmail_send(io, request).await?;

    debug!("draft sent");
    trace!("out: {out:?}");

    Ok(out)
}
