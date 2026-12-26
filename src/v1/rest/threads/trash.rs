//! # Thread trash
//!
//! Trash a Gmail thread (`users.threads.trash`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.threads/trash>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::threads::GmailThread,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Gmail REST thread trashing, wrapping the updated `GmailThread`.
///
/// Sends the `users.threads.trash` request for the given thread id.
pub async fn gmail_thread_trash<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
) -> Result<GmailThread, GmailSendError> {
    debug!("prepare gmail thread trashing");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "threads", id, "trash"])?;
    let request = gmail_request(http_auth, "POST", url)?;

    let out = gmail_send(io, request).await?;

    debug!("thread trashed");
    trace!("out: {out:?}");

    Ok(out)
}
