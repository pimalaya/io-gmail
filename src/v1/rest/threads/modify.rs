//! Modify Gmail thread labels (`users.threads.modify`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.threads/modify>

use alloc::string::String;

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::Serialize;

use crate::v1::{
    rest::threads::GmailThread,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GmailThreadModifyRequest<'a> {
    add_label_ids: &'a [String],
    remove_label_ids: &'a [String],
}

/// Gmail REST thread label modification, wrapping the updated `GmailThread`.
///
/// Sends the `users.threads.modify` request from the given label ids.
///
/// Fails with [`GmailSendError::InvalidRequest`] when both label id
/// lists are empty.
pub async fn gmail_thread_modify<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
    add_label_ids: &[String],
    remove_label_ids: &[String],
) -> Result<GmailThread, GmailSendError> {
    debug!("prepare gmail thread modification");
    trace!("add_label_ids: {add_label_ids:?}");
    trace!("remove_label_ids: {remove_label_ids:?}");

    if add_label_ids.is_empty() && remove_label_ids.is_empty() {
        return Err(GmailSendError::InvalidRequest(String::from(
            "Modify requires at least one label update",
        )));
    }

    let url = gmail_api_url(&["users", user_id, "threads", id, "modify"])?;
    let body = GmailThreadModifyRequest {
        add_label_ids,
        remove_label_ids,
    };
    let request = gmail_request_json(http_auth, "POST", url, &body)?;

    let out = gmail_send(io, request).await?;

    debug!("thread modified");
    trace!("out: {out:?}");

    Ok(out)
}
