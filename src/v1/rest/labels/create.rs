//! Create a Gmail label (`users.labels.create`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.labels/create>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::labels::GmailLabel,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine creating a Gmail label (`users.labels.create`).
///
/// Sends the `users.labels.create` request from the given label.
pub async fn gmail_label_create<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    label: &GmailLabel,
) -> Result<GmailLabel, GmailSendError> {
    debug!("prepare gmail label for creation");
    trace!("label: {label:?}");

    if label.name.trim().is_empty() {
        let err = GmailSendError::InvalidRequest("Label name cannot be empty".into());
        return Err(err);
    }

    let url = gmail_api_url(&["users", user_id, "labels"])?;
    let request = gmail_request_json(http_auth, "POST", url, label)?;

    let out = gmail_send(io, request).await?;

    debug!("label created");
    trace!("out: {out:?}");

    Ok(out)
}
