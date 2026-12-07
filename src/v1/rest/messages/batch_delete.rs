//! # Message batch delete
//!
//! Batch-delete Gmail messages (`users.messages.batchDelete`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/batchDelete>

use alloc::string::String;

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::Serialize;

use crate::v1::send::{
    GmailNoResponse, GmailSendError, gmail_api_url, gmail_request_json, gmail_send,
};

#[derive(Debug, Serialize)]
struct GmailMessageBatchDeleteRequest<'a> {
    ids: &'a [String],
}

/// Gmail REST batch message deletion, yielding no response body.
///
/// Sends the `users.messages.batchDelete` request for the given
/// message ids.
pub async fn gmail_message_batch_delete<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    ids: &[String],
) -> Result<GmailNoResponse, GmailSendError> {
    debug!("prepare gmail messages batch deletion");
    trace!("ids: {} messages", ids.len());

    let url = gmail_api_url(&["users", user_id, "messages", "batchDelete"])?;
    let body = GmailMessageBatchDeleteRequest { ids };
    let request = gmail_request_json(http_auth, "POST", url, &body)?;

    let out = gmail_send(io, request).await?;

    debug!("messages batch deleted");
    trace!("out: {out:?}");

    Ok(out)
}
