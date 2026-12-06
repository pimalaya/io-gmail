//! Batch-modify Gmail message labels (`users.messages.batchModify`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/batchModify>

use alloc::string::String;

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};
use serde::Serialize;

use crate::v1::send::{
    GmailNoResponse, GmailSendError, gmail_api_url, gmail_request_json, gmail_send,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GmailMessageBatchModifyRequest<'a> {
    ids: &'a [String],
    add_label_ids: &'a [String],
    remove_label_ids: &'a [String],
}

/// Gmail REST batch message label modification, yielding no response body.
///
/// Sends the `users.messages.batchModify` request adding and
/// removing the given label ids on the given message ids.
pub async fn gmail_messages_batch_modify<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    ids: &[String],
    add_label_ids: &[String],
    remove_label_ids: &[String],
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail messages batch modification");
    trace!("ids: {ids:?}");
    trace!("add_label_ids: {add_label_ids:?}");
    trace!("remove_label_ids: {remove_label_ids:?}");

    let url = gmail_api_url(&["users", user_id, "messages", "batchModify"])?;
    let body = GmailMessageBatchModifyRequest {
        ids,
        add_label_ids,
        remove_label_ids,
    };
    let request = gmail_request_json(auth, "POST", url, &body)?;

    let out = gmail_send(io, request).await?;

    debug!("messages batch modified");
    trace!("out: {out:?}");

    Ok(out)
}
