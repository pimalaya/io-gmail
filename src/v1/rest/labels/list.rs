//! # Label list
//!
//! List the Gmail labels (`users.labels.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.labels/list>

use alloc::vec::Vec;

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::v1::{
    rest::labels::GmailLabel,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Response body of `users.labels.list`.
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailLabelListResponse {
    /// The list of labels.
    #[serde(default)]
    pub labels: Vec<GmailLabel>,
}

/// I/O-free coroutine listing the Gmail labels (`users.labels.list`).
///
/// Sends the `users.labels.list` request for the given user id
/// (the mailbox owner, usually `me`).
pub async fn gmail_label_list<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailLabelListResponse, GmailSendError> {
    debug!("prepare gmail labels listing");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "labels"])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("labels listed");
    trace!("out: {out:?}");

    Ok(out)
}
