//! Get a Gmail filter (`users.settings.filters.get`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.filters/get>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    rest::settings::filters::GmailFilter,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// I/O-free coroutine getting a filter of a Gmail account
/// (`users.settings.filters.get`).
///
/// Sends the `users.settings.filters.get` request for the given filter
/// id.
pub async fn gmail_filter_get<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    id: &str,
) -> Result<GmailFilter, GmailSendError> {
    debug!("prepare gmail filter retrieval");
    trace!("id: {id:?}");

    let url = gmail_api_url(&["users", user_id, "settings", "filters", id])?;
    let request = gmail_request(auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("filter retrieved");
    trace!("out: {out:?}");

    Ok(out)
}
