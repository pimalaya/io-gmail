//! Untrash a Gmail thread (`users.threads.untrash`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.threads/untrash>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::threads::GmailThread,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST thread untrashing, wrapping the updated `GmailThread`.
///
/// Sends the `users.threads.untrash` request for the given thread id.
pub async fn gmail_thread_untrash<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    id: &str,
) -> Result<GmailThread, GmailSendError> {
    debug!("prepare gmail thread untrashing");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "threads", id, "untrash"])?;
    let request = gmail_request(auth, "POST", url)?;

    let out = gmail_send(io, request).await?;

    debug!("thread untrashed");
    trace!("out: {out:?}");

    Ok(out)
}
