//! # Filter list
//!
//! List the Gmail filters (`users.settings.filters.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.filters/list>

use alloc::vec::Vec;

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::v1::{
    rest::settings::filters::GmailFilter,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Response wrapping the filters of a Gmail account.
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct GmailFilterListResponse {
    /// Filters of the Gmail account.
    #[serde(default)]
    pub filter: Vec<GmailFilter>,
}

/// I/O-free coroutine listing the filters of a Gmail account
/// (`users.settings.filters.list`).
///
/// Sends the `users.settings.filters.list` request for the given user.
pub async fn gmail_filter_list<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailFilterListResponse, GmailSendError> {
    debug!("prepare gmail filters listing");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "filters"])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("filters listed");
    trace!("out: {out:?}");

    Ok(out)
}
