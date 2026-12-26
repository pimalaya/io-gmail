//! # Thread list
//!
//! List the Gmail threads (`users.threads.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.threads/list>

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
    rest::threads::GmailThreadSummary,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Query parameters for listing threads (`users.threads.list`).
#[derive(Debug, Clone, Default, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailThreadListParams<'a> {
    /// Search query filtering threads, using the Gmail search box syntax.
    pub q: Option<&'a str>,
    /// Label ids that returned threads must all carry.
    pub label_ids: &'a [String],
    /// Maximum number of threads to return per page.
    pub max_results: Option<u32>,
    /// Page token from a previous listing response.
    pub page_token: Option<&'a str>,
    /// Whether to include threads from SPAM and TRASH.
    #[serde(skip_serializing_if = "http_query_is_false")]
    pub include_spam_trash: bool,
}

/// Gmail REST thread listing response (one page of thread summaries).
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailThreadListResponse {
    /// Thread summaries of the current page.
    #[serde(default)]
    pub threads: Vec<GmailThreadSummary>,
    /// Token to fetch the next page, absent on the last page.
    #[serde(default)]
    pub next_page_token: Option<String>,
    /// Estimated total number of results.
    #[serde(default)]
    pub result_size_estimate: Option<u64>,
}

/// Gmail REST thread listing, wrapping a page of thread summaries.
///
/// Sends the `users.threads.list` request from the given query
/// parameters; `user_id` is the mailbox owner (usually `me`).
pub async fn gmail_thread_list<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    params: &GmailThreadListParams<'_>,
) -> Result<GmailThreadListResponse, GmailSendError> {
    debug!("prepare gmail threads listing");
    trace!("params: {params:?}");

    let mut url = gmail_api_url(&["users", user_id, "threads"])?;
    url.query_pairs_mut()
        .extend_pairs(http_query_serialize(params)?);

    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("threads listed");
    trace!("out: {out:?}");

    Ok(out)
}
