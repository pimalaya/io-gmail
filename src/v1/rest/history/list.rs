//! # History list
//!
//! List the Gmail history records (`users.history.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.history/list>

use alloc::{string::String, vec::Vec};

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc3986::query::http_query_serialize};
use log::{debug, trace};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::v1::{
    rest::history::{GmailHistory, GmailHistoryType},
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Query parameters for listing history records (`users.history.list`).
#[derive(Debug, Clone, Default, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailHistoryListParams<'a> {
    /// The history id to start listing changes after.
    pub start_history_id: &'a str,
    /// The label id to restrict history records to.
    pub label_id: Option<&'a str>,
    /// The history types to return.
    pub history_types: &'a [GmailHistoryType],
    /// The maximum number of history records to return per page.
    pub max_results: Option<u32>,
    /// The page token to retrieve a specific page of results.
    pub page_token: Option<&'a str>,
}

/// Response returned when listing history records (`users.history.list`).
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailHistoryListResponse {
    /// The list of history records.
    #[serde(default)]
    pub history: Vec<GmailHistory>,
    /// The page token to retrieve the next page of results.
    #[serde(default)]
    pub next_page_token: Option<String>,
    /// The id of the current history record of the mailbox.
    #[serde(default)]
    pub history_id: Option<String>,
}

/// I/O-free coroutine listing Gmail history records (`users.history.list`).
///
/// Sends the `users.history.list` request from the given
/// [`GmailHistoryListParams`].
pub async fn gmail_history_list<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    params: &GmailHistoryListParams<'_>,
) -> Result<GmailHistoryListResponse, GmailSendError> {
    debug!("prepare gmail history listing");
    trace!("params: {params:?}");

    let mut url = gmail_api_url(&["users", user_id, "history"])?;
    url.query_pairs_mut()
        .extend_pairs(http_query_serialize(params)?);

    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("history listed");
    trace!("out: {out:?}");

    Ok(out)
}
