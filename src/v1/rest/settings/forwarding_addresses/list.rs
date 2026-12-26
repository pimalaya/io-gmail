//! # Forwarding address list
//!
//! List the Gmail forwarding addresses
//! (`users.settings.forwardingAddresses.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.forwardingAddresses/list>

use alloc::vec::Vec;

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::v1::{
    rest::settings::forwarding_addresses::GmailForwardingAddress,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Response wrapping the forwarding addresses of a Gmail account.
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct GmailForwardingAddressListResponse {
    /// Forwarding addresses of the Gmail account.
    #[serde(default)]
    pub forwarding_addresses: Vec<GmailForwardingAddress>,
}

/// I/O-free coroutine listing the forwarding addresses of a Gmail
/// account (`users.settings.forwardingAddresses.list`).
///
/// Sends the `users.settings.forwardingAddresses.list` request for
/// the given user.
pub async fn gmail_forwarding_address_list<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<GmailForwardingAddressListResponse, GmailSendError> {
    debug!("prepare gmail forwarding addresses listing");
    trace!("user_id: {user_id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "forwardingAddresses"])?;
    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("forwarding addresses listed");
    trace!("out: {out:?}");

    Ok(out)
}
