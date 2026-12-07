//! # Profile get
//!
//! Get a Gmail user profile (`users.getProfile`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users/getProfile>

use alloc::string::String;

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::v1::send::{GmailSendError, gmail_api_url, gmail_request, gmail_send};

/// Aggregated mailbox profile of a Gmail user.
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailProfile {
    /// The email address of the user.
    pub email_address: String,
    /// The total number of messages in the mailbox.
    #[serde(default)]
    pub messages_total: Option<u64>,
    /// The total number of threads in the mailbox.
    #[serde(default)]
    pub threads_total: Option<u64>,
    /// The id of the current history record of the mailbox.
    #[serde(default)]
    pub history_id: Option<String>,
}

/// I/O-free coroutine getting the Gmail user profile (`users.getProfile`).
///
/// Sends the `users.getProfile` request for the given user id
/// (the mailbox owner, usually `me`).
pub async fn gmail_profile_get<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailProfile, GmailSendError> {
    debug!("prepare gmail profile retrieval");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "profile"])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("profile retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
