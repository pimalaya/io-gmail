//! # Message list
//!
//! List the Gmail messages (`users.messages.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/list>

use alloc::{string::String, vec::Vec};

use io_free::{io::Io, vocab::Yields};
use io_http::{
    coroutine::HttpSend,
    rfc3986::query::{http_query_is_false, http_query_serialize},
};
use log::{debug, trace};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::v1::{
    rest::messages::GmailMessageId,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Query parameters for listing messages (`users.messages.list`).
#[derive(Debug, Clone, Default, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailMessageListParams<'a> {
    /// The search query filtering the returned messages, using the
    /// Gmail search box syntax.
    pub q: Option<&'a str>,
    /// The label ids the returned messages must all carry.
    pub label_ids: &'a [String],
    /// The maximum number of messages to return per page.
    pub max_results: Option<u32>,
    /// The page token from a previous list response.
    pub page_token: Option<&'a str>,
    /// Whether to include messages from SPAM and TRASH in the results.
    #[serde(skip_serializing_if = "http_query_is_false")]
    pub include_spam_trash: bool,
}

/// Gmail REST message listing response (one page of message ids).
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailMessageListResponse {
    /// The messages of the current page, each carrying only an id
    /// and a thread id.
    #[serde(default)]
    pub messages: Vec<GmailMessageId>,
    /// The token retrieving the next page of results, absent on the
    /// last page.
    #[serde(default)]
    pub next_page_token: Option<String>,
    /// The estimated total number of results.
    #[serde(default)]
    pub result_size_estimate: Option<u64>,
}

/// Gmail REST message listing, wrapping a page of message ids.
///
/// Sends the `users.messages.list` request from the given
/// query parameters.
pub async fn gmail_message_list<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    params: &GmailMessageListParams<'_>,
) -> Result<GmailMessageListResponse, GmailSendError> {
    debug!("prepare gmail messages listing");
    trace!("params: {params:?}");

    let mut url = gmail_api_url(&["users", user_id, "messages"])?;
    url.query_pairs_mut()
        .extend_pairs(http_query_serialize(params)?);

    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("messages listed");
    trace!("out: {out:?}");

    Ok(out)
}
