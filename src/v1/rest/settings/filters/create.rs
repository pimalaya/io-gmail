//! Create a Gmail filter (`users.settings.filters.create`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.filters/create>

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::settings::filters::GmailFilter,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// I/O-free coroutine creating a filter on a Gmail account
/// (`users.settings.filters.create`).
///
/// Sends the `users.settings.filters.create` request for the given
/// filter.
pub async fn gmail_filter_create<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    filter: &GmailFilter,
) -> Result<GmailFilter, GmailSendError> {
    debug!("prepare gmail filter creation");
    trace!("filter: {filter:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "filters"])?;
    let request = gmail_request_json(http_auth, "POST", url, filter)?;

    let out = gmail_send(io, request).await?;

    debug!("filter created");
    trace!("out: {out:?}");

    Ok(out)
}
