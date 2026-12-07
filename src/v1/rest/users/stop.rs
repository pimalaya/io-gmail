//! # Push stop
//!
//! Stop Gmail push notifications (`users.stop`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users/stop>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::send::{GmailNoResponse, GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// I/O-free coroutine stopping Gmail push notifications (`users.stop`).
///
/// Sends the `users.stop` request for the given user id (the
/// mailbox owner, usually `me`).
pub async fn gmail_stop<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail watch stop");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "stop"])?;
    let request = gmail_request(http_auth, "POST", url)?;

    let out = gmail_send(io, request).await?;

    debug!("watch stopped");
    trace!("out: {out:?}");

    Ok(out)
}
