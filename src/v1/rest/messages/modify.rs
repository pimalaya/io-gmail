//! Modify Gmail message labels (`users.messages.modify`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/modify>

use alloc::string::String;

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::HttpSend;
use log::{debug, trace};
use secrecy::SecretString;
use serde::Serialize;
use url::Url;

use crate::v1::{
    rest::messages::GmailMessage,
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// Gmail REST message label modification, wrapping the updated `GmailMessage`.
///
/// Sends the `users.messages.modify` request adding and removing
/// the given label ids on the given message.
///
/// Fails with [`GmailSendError::InvalidRequest`] when both label
/// lists are empty.
pub async fn gmail_message_modify<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    id: &str,
    add_label_ids: &[String],
    remove_label_ids: &[String],
) -> Result<GmailMessage, GmailSendError> {
    debug!("prepare gmail message modification");
    trace!("add_label_ids: {add_label_ids:?}");
    trace!("remove_label_ids: {remove_label_ids:?}");

    let url = gmail_message_modify_url(user_id, id)?;
    let body = GmailMessageModifyRequest::new(add_label_ids, remove_label_ids)?;
    let request = gmail_request_json(http_auth, "POST", url, &body)?;

    let out = gmail_send(io, request).await?;

    debug!("message modified");
    trace!("out: {out:?}");

    Ok(out)
}

/// Builds the `users.messages.modify` URL, shared with the batched
/// form of the same call ([`GmailBatchRequest::message_modify`][batch]).
///
/// [batch]: crate::v1::batch::GmailBatchRequest::message_modify
pub fn gmail_message_modify_url(user_id: &str, id: &str) -> Result<Url, GmailSendError> {
    gmail_api_url(&["users", user_id, "messages", id, "modify"])
}

/// The JSON body of `users.messages.modify`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GmailMessageModifyRequest<'a> {
    add_label_ids: &'a [String],
    remove_label_ids: &'a [String],
}

impl<'a> GmailMessageModifyRequest<'a> {
    /// Builds the body, refusing two empty label lists.
    pub(crate) fn new(
        add_label_ids: &'a [String],
        remove_label_ids: &'a [String],
    ) -> Result<Self, GmailSendError> {
        if add_label_ids.is_empty() && remove_label_ids.is_empty() {
            return Err(GmailSendError::InvalidRequest(String::from(
                "Modify requires at least one label update",
            )));
        }

        Ok(Self {
            add_label_ids,
            remove_label_ids,
        })
    }
}
