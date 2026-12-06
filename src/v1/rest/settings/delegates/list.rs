//! List the Gmail delegates (`users.settings.delegates.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.delegates/list>

use alloc::vec::Vec;

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};
use serde::{Deserialize, Serialize};

use crate::v1::{
    rest::settings::delegates::GmailDelegate,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Response wrapping the delegates of a Gmail account.
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct GmailDelegatesListResponse {
    /// Delegates of the Gmail account.
    #[serde(default)]
    pub delegates: Vec<GmailDelegate>,
}

/// I/O-free coroutine listing the delegates of a Gmail account
/// (`users.settings.delegates.list`).
///
/// Sends the `users.settings.delegates.list` request for the given user.
pub async fn gmail_delegates_list<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
) -> Result<GmailDelegatesListResponse, GmailSendError> {
    debug!("prepare gmail delegates listing");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "delegates"])?;
    let request = gmail_request(auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("delegates listed");
    trace!("out: {out:?}");

    Ok(out)
}
