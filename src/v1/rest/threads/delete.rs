//! # Thread delete
//!
//! Delete a Gmail thread (`users.threads.delete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.threads/delete>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// Gmail REST thread permanent deletion, yielding no response body.
///
/// Sends the `users.threads.delete` request for the given thread id.
pub async fn gmail_thread_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail thread deletion");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "threads", id])?;
    let request = gmail_request(http_auth, "DELETE", url)?;

    let out = gmail_send(io, request).await?;

    debug!("thread deleted");
    trace!("out: {out:?}");

    Ok(out)
}
