//! # Draft list
//!
//! List the Gmail drafts (`users.drafts.list`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.drafts/list>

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
    rest::drafts::GmailDraft,
    send::{GmailSendError, gmail_api_url, gmail_request, gmail_send},
};

/// Query parameters for listing drafts (`users.drafts.list`).
#[derive(Debug, Clone, Default, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailDraftListParams<'a> {
    /// Search query filtering drafts, using the Gmail search box syntax.
    pub q: Option<&'a str>,
    /// Maximum number of drafts to return per page.
    pub max_results: Option<u32>,
    /// Page token from a previous listing response.
    pub page_token: Option<&'a str>,
    /// Whether to include drafts from SPAM and TRASH.
    #[serde(skip_serializing_if = "http_query_is_false")]
    pub include_spam_trash: bool,
}

/// Response returned when listing drafts (`users.drafts.list`).
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GmailDraftListResponse {
    /// Drafts of the current page.
    #[serde(default)]
    pub drafts: Vec<GmailDraft>,
    /// Token to fetch the next page, absent on the last page.
    #[serde(default)]
    pub next_page_token: Option<String>,
    /// Estimated total number of results.
    #[serde(default)]
    pub result_size_estimate: Option<u64>,
}

/// I/O-free coroutine listing Gmail drafts (`users.drafts.list`).
///
/// Sends the `users.drafts.list` request from the given query
/// parameters; `user_id` is the mailbox owner (usually `me`).
pub async fn gmail_draft_list<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    params: &GmailDraftListParams<'_>,
) -> Result<GmailDraftListResponse, GmailSendError> {
    debug!("prepare gmail drafts listing");
    trace!("params: {params:?}");

    let mut url = gmail_api_url(&["users", user_id, "drafts"])?;
    url.query_pairs_mut()
        .extend_pairs(http_query_serialize(params)?);

    let request = gmail_request(http_auth, "GET", url)?;

    let out = gmail_send(io, request).await?;

    debug!("drafts listed");
    trace!("out: {out:?}");

    Ok(out)
}
