//! # Push watch
//!
//! Set up Gmail push notifications (`users.watch`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users/watch>

use alloc::{string::String, vec::Vec};

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::v1::send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send};

/// Push-notification watch request body (`users.watch`).
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailWatchRequest {
    /// The fully qualified Cloud Pub/Sub topic to publish
    /// notifications to.
    pub topic_name: String,
    /// The label ids to restrict notifications about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub label_ids: Vec<String>,
    /// The filtering behavior applied to the label ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_filter_behavior: Option<GmailLabelFilterBehavior>,
}

/// Whether a watch includes or excludes its label IDs.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum GmailLabelFilterBehavior {
    /// Only changes on the listed labels trigger a notification.
    Include,
    /// Changes on the listed labels never trigger a notification.
    Exclude,
}

/// Result of establishing a watch (`users.watch`).
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailWatchResponse {
    /// The id of the current history record of the mailbox.
    #[serde(default)]
    pub history_id: Option<String>,
    /// The expiration time of the watch as epoch milliseconds.
    #[serde(default)]
    pub expiration: Option<String>,
}

/// I/O-free coroutine setting up Gmail push notifications (`users.watch`).
///
/// Sends the `users.watch` request from the given [`GmailWatchRequest`].
pub async fn gmail_watch<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    request: &GmailWatchRequest,
) -> Result<GmailWatchResponse, GmailSendError> {
    debug!("prepare gmail watch");
    trace!("topic_name: {:?}", request.topic_name);

    let url = gmail_api_url(&["users", user_id, "watch"])?;
    let request = gmail_request_json(http_auth, "POST", url, request)?;

    let out = gmail_send(io, request).await?;

    debug!("watch established");
    trace!("out: {out:?}");

    Ok(out)
}
