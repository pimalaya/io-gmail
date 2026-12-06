//! Get a Gmail label (`users.labels.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.labels/get>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::labels::GmailLabel,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting a Gmail label by id (`users.labels.get`).
///
/// Sends the `users.labels.get` request for the given label id.
pub async fn gmail_label_get<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    id: &str,
) -> Result<GmailLabel, GmailSendError> {
    debug!("prepare gmail label retrieval");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "labels", id])?;
    let request = gmail_request(auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("label retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
