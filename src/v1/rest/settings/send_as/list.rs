//! # Send-as list
//!
//! List the Gmail send-as aliases (`users.settings.sendAs.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.sendAs/list>

use alloc::vec::Vec;

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::v1::{
    rest::settings::send_as::GmailSendAs,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Response wrapping the send-as aliases of a Gmail account.
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailSendAsListResponse {
    /// Send-as aliases of the Gmail account.
    #[serde(default)]
    pub send_as: Vec<GmailSendAs>,
}

/// I/O-free coroutine listing the send-as aliases of a Gmail account
/// (`users.settings.sendAs.list`).
///
/// Sends the `users.settings.sendAs.list` request for the given user.
pub async fn gmail_send_as_list<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailSendAsListResponse, GmailSendError> {
    debug!("prepare gmail send-as aliases listing");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "sendAs"])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("send-as aliases listed");
    trace!("out: {out:?}");

    Ok(out)
}
