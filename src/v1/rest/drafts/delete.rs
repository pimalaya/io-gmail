//! # Draft delete
//!
//! Delete a Gmail draft (`users.drafts.delete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.drafts/delete>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// Gmail REST draft deletion, yielding no response body.
///
/// Sends the `users.drafts.delete` request for the given draft id.
pub async fn gmail_draft_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail draft deletion");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "drafts", id])?;
    let request = gmail_request(http_auth, "DELETE", url)?;

    let out = gmail_send(io, request).await?;

    debug!("draft deleted");
    trace!("out: {out:?}");

    Ok(out)
}
