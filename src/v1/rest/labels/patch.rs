//! # Label patch
//!
//! Patch a Gmail label (`users.labels.patch`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.labels/patch>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::labels::GmailLabel,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine patching a Gmail label (`users.labels.patch`).
///
/// Sends the `users.labels.patch` request from the given label,
/// whose id selects the label to patch.
pub async fn gmail_label_patch<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    label: &GmailLabel,
) -> Result<GmailLabel, GmailSendError> {
    debug!("prepare gmail label patch");
    trace!("id: {:?}", label.id);

    let id = &label.id;
    let url = gmail_api_url(&["users", user_id, "labels", id])?;
    let request = gmail_request_json(http_auth, "PATCH", url, label)?;

    let out = gmail_send(io, request).await?;

    debug!("label patched");
    trace!("out: {out:?}");

    Ok(out)
}
