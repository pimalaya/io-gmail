//! # Label update
//!
//! Update a Gmail label (`users.labels.update`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.labels/update>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::labels::GmailLabel,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine updating a Gmail label (`users.labels.update`).
///
/// Sends the `users.labels.update` request from the given label,
/// whose id selects the label to update.
pub async fn gmail_label_update<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    label: &GmailLabel,
) -> Result<GmailLabel, GmailSendError> {
    debug!("prepare gmail label update");
    trace!("id: {:?}", label.id);

    if label.name.trim().is_empty() {
        let err = GmailSendError::InvalidRequest("Label name cannot be empty".into());
        return Err(err);
    }

    let id = &label.id;
    let url = gmail_api_url(&["users", user_id, "labels", id])?;
    let request = gmail_request_json(http_auth, "PUT", url, label)?;

    let out = gmail_send(io, request).await?;

    debug!("label updated");
    trace!("out: {out:?}");

    Ok(out)
}
