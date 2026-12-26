//! # Gmail history poll
//!
//! One round of a polling watch built on the history API.
//!
//! [`gmail_history_poll`] runs one round: without a cursor it takes the
//! current one from `users.getProfile`; with one it lists
//! `users.history.list` from it and gives one raw [`GmailHistoryDiff`],
//! or, when the server reports the cursor as expired, the current one for
//! the caller to resync in full. Each round gives the cursor to run the
//! next one from.
//!
//! Neither the coroutine nor the commands wait: the caller runs the next
//! round, with [`gmail_history_poll`] or the `gmail_history_poll` command
//! of [`GmailRun`] and [`GmailRunAsync`], from the cursor the last one
//! gave, [`GMAIL_HISTORY_POLL_INTERVAL`] later or when it sees fit.
//!
//! Gmail sync guide: <https://developers.google.com/gmail/api/guides/sync>
//!
//! [`GmailRun`]: crate::v1::client::GmailRun
//! [`GmailRunAsync`]: crate::v1::client::GmailRunAsync

use core::{fmt, time::Duration};

use alloc::{string::String, vec::Vec};

use io_free::{io::Io, vocab::Yields};
use io_http::coroutine::{HttpSend, HttpSendError};
use log::{debug, trace};
use secrecy::SecretString;

use crate::v1::{
    rest::{
        history::{
            GmailHistoryLabel,
            list::{GmailHistoryListParams, gmail_history_list},
        },
        messages::{GmailMessage, GmailMessageFormat, GmailMessageId, get::gmail_message_get},
        users::get_profile::gmail_profile_get,
    },
    send::GmailSendError,
};

/// Maximum number of `users.history.list` pages read in one round.
pub const GMAIL_HISTORY_POLL_MAX_PAGES: usize = 1000;

/// How long the caller of a watch waits between two rounds: 30 seconds.
pub const GMAIL_HISTORY_POLL_INTERVAL: Duration = Duration::from_secs(30);

/// Errors that can occur during a round.
#[derive(Debug)]
pub enum GmailHistoryPollError {
    /// One of the underlying Gmail exchanges failed.
    Send(GmailSendError),
    /// Neither the profile nor the caller gave a history id to start
    /// from.
    MissingHistoryId,
    /// The listing of one round went past
    /// [`GMAIL_HISTORY_POLL_MAX_PAGES`].
    TooManyPages,
    /// The listing answered with the page token it was asked for.
    RepeatedPageToken,
}

impl GmailHistoryPollError {
    /// The HTTP exchange failure of the exchange that failed the round,
    /// as [`GmailSendError::http_send_error`] finds it, `None` for every
    /// other variant.
    pub fn http_send_error(&self) -> Option<&HttpSendError> {
        match self {
            Self::Send(err) => err.http_send_error(),
            _ => None,
        }
    }
}

impl fmt::Display for GmailHistoryPollError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send(err) => fmt::Display::fmt(err, f),
            Self::MissingHistoryId => {
                write!(f, "Gmail history poll has no history id to start from")
            }
            Self::TooManyPages => {
                let max = GMAIL_HISTORY_POLL_MAX_PAGES;
                write!(f, "Gmail history listing exceeds {max} pages")
            }
            Self::RepeatedPageToken => write!(f, "Gmail history listing repeats its page token"),
        }
    }
}

impl core::error::Error for GmailHistoryPollError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Send(err) => err.source(),
            Self::MissingHistoryId | Self::TooManyPages | Self::RepeatedPageToken => None,
        }
    }
}

impl From<GmailSendError> for GmailHistoryPollError {
    fn from(err: GmailSendError) -> Self {
        Self::Send(err)
    }
}

/// One round's worth of mailbox changes, Gmail-native.
///
/// Consumers translate it into their own change representation; io-gmail
/// does not interpret it further.
#[derive(Clone, Debug, Default)]
pub struct GmailHistoryDiff {
    /// The history cursor after this diff, to run the next round from
    /// and to persist.
    pub history_id: String,
    /// Messages added to the mailbox since the last round.
    pub added: Vec<GmailMessage>,
    /// Messages removed from the mailbox since the last round.
    pub removed: Vec<GmailMessageId>,
    /// Label additions on individual messages.
    pub labels_added: Vec<GmailHistoryLabel>,
    /// Label removals on individual messages.
    pub labels_removed: Vec<GmailHistoryLabel>,
}

/// What one round gave: each variant carries the cursor of the next
/// round ([`Self::history_id`]).
#[derive(Clone, Debug)]
pub enum GmailHistoryPollEvent {
    /// No cursor was given: the current one, nothing to report.
    Started(String),
    /// The changes since the cursor given.
    Diff(GmailHistoryDiff),
    /// The cursor given expired and the watch starts over from this one:
    /// the changes before it are lost, the caller resyncs in full.
    Expired(String),
}

impl GmailHistoryPollEvent {
    /// The cursor to run the next round from.
    pub fn history_id(&self) -> &str {
        match self {
            Self::Started(history_id) | Self::Expired(history_id) => history_id,
            Self::Diff(diff) => &diff.history_id,
        }
    }
}

/// Runs one round of a watch over the mailbox label `mailbox`.
///
/// Without `history_id`, it takes the current cursor from
/// `users.getProfile` and gives [`GmailHistoryPollEvent::Started`]. With
/// one, it lists `users.history.list` from it, reads every message added
/// (metadata only) and gives [`GmailHistoryPollEvent::Diff`]; when the
/// listing answers 404, it takes the current cursor from
/// `users.getProfile` and gives [`GmailHistoryPollEvent::Expired`].
///
/// A message gone when fetched (404) is left out of the diff; any other
/// error fails the round, without a diff, so that the cursor given still
/// covers what was not reported.
///
/// Every request carries `http_auth`: a caller replaces an expiring token
/// between two rounds.
pub async fn gmail_history_poll<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
    mailbox: &str,
    history_id: Option<&str>,
) -> Result<GmailHistoryPollEvent, GmailHistoryPollError> {
    debug!("run a gmail history poll round");
    trace!("user_id: {user_id:?}");
    trace!("mailbox: {mailbox:?}");
    trace!("history_id: {history_id:?}");

    let Some(history_id) = history_id else {
        let history_id = gmail_history_poll_baseline(io, http_auth, user_id).await?;
        return Ok(GmailHistoryPollEvent::Started(history_id));
    };

    if history_id.is_empty() {
        return Err(GmailHistoryPollError::MissingHistoryId);
    }

    let mut cycle = Cycle::default();
    let mut page_token: Option<String> = None;
    let mut pages = 0;

    let new_history_id = loop {
        let params = GmailHistoryListParams {
            start_history_id: history_id,
            label_id: Some(mailbox),
            history_types: &[],
            max_results: None,
            page_token: page_token.as_deref(),
        };

        let response = match gmail_history_list(io, http_auth, user_id, &params).await {
            Ok(response) => response,
            Err(err) if err.is_history_expired() => {
                debug!("history cursor expired, re-baselining");
                let history_id = gmail_history_poll_baseline(io, http_auth, user_id).await?;
                return Ok(GmailHistoryPollEvent::Expired(history_id));
            }
            Err(err) => return Err(err.into()),
        };

        for record in &response.history {
            for message in &record.messages_added {
                cycle.added_ids.push(message.message.id.clone());
            }
            for message in &record.messages_deleted {
                cycle.removed.push(GmailMessageId {
                    id: message.message.id.clone(),
                    thread_id: message.message.thread_id.clone(),
                });
            }
            cycle.labels_added.extend_from_slice(&record.labels_added);
            cycle
                .labels_removed
                .extend_from_slice(&record.labels_removed);
        }

        let Some(token) = response.next_page_token else {
            break response.history_id.filter(|id| !id.is_empty());
        };

        pages += 1;

        if page_token.as_deref() == Some(token.as_str()) {
            return Err(GmailHistoryPollError::RepeatedPageToken);
        }

        if pages == GMAIL_HISTORY_POLL_MAX_PAGES {
            return Err(GmailHistoryPollError::TooManyPages);
        }

        page_token = Some(token);
    };

    let mut added = Vec::with_capacity(cycle.added_ids.len());

    for id in &cycle.added_ids {
        let format = GmailMessageFormat::Metadata;

        match gmail_message_get(io, http_auth, user_id, id, format, &[]).await {
            Ok(message) => added.push(message),
            Err(err) if err.is_not_found() => {
                trace!("skip message gone since its listing: {err}");
            }
            Err(err) => return Err(err.into()),
        }
    }

    let diff = GmailHistoryDiff {
        history_id: new_history_id.unwrap_or_else(|| history_id.into()),
        added,
        removed: cycle.removed,
        labels_added: cycle.labels_added,
        labels_removed: cycle.labels_removed,
    };

    debug!("history poll round done");
    trace!("out: {diff:?}");

    Ok(GmailHistoryPollEvent::Diff(diff))
}

/// The current history cursor of the mailbox, from `users.getProfile`.
async fn gmail_history_poll_baseline<V: Yields<HttpSend>>(
    io: Io<V>,
    http_auth: &SecretString,
    user_id: &str,
) -> Result<String, GmailHistoryPollError> {
    let profile = gmail_profile_get(io, http_auth, user_id).await?;
    let history_id = profile.history_id.filter(|id| !id.is_empty());
    let history_id = history_id.ok_or(GmailHistoryPollError::MissingHistoryId)?;

    debug!("history cursor baselined");
    trace!("history_id: {history_id:?}");

    Ok(history_id)
}

#[derive(Default)]
struct Cycle {
    added_ids: Vec<String>,
    removed: Vec<GmailMessageId>,
    labels_added: Vec<GmailHistoryLabel>,
    labels_removed: Vec<GmailHistoryLabel>,
}

#[cfg(test)]
mod tests {
    use core::error::Error;

    use alloc::string::ToString;

    use io_http::coroutine::HttpSendError;
    use io_net::NetError;

    use crate::v1::{history_poll::GmailHistoryPollError, send::GmailSendError};

    /// The message of a round's error says its own level only, never the
    /// message of its source.
    #[test]
    fn no_error_message_repeats_its_source() {
        let lost = HttpSendError::Connect(NetError::Eof);
        let err = GmailHistoryPollError::from(GmailSendError::Send(lost));
        let top = err.to_string();
        let mut cur = err.source();

        while let Some(source) = cur {
            assert!(
                !top.contains(&source.to_string()),
                "{top:?} repeats {source}"
            );
            cur = source.source();
        }
    }
}
