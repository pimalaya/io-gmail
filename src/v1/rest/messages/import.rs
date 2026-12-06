//! Import a Gmail message (`users.messages.import`).
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.messages/import>

use io_free::{io::Io, vocab::Yields};
use io_http::{coroutine::HttpSend, rfc6750::bearer::HttpAuthBearer};
use log::{debug, trace};

use crate::v1::{
    query::to_field_pairs,
    rest::messages::{GmailInternalDateSource, GmailMessage},
    send::{GmailSendError, gmail_api_url, gmail_request_json, gmail_send},
};

/// Query parameters for importing a message (`users.messages.import`).
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub struct GmailMessageImportParams {
    /// The source of the internal date of the message.
    pub internal_date_source: Option<GmailInternalDateSource>,
    /// Marks the message as permanently deleted (not trashed), visible
    /// only in Google Vault.
    pub deleted: bool,
    /// Never sends the message to spam.
    pub never_mark_spam: bool,
    /// Processes calendar invites in the message.
    pub process_for_calendar: bool,
}

/// Gmail REST message import, wrapping the imported `GmailMessage`.
///
/// Sends the `users.messages.import` request for the given message.
pub async fn gmail_message_import<V: Yields<HttpSend>>(
    io: Io<V>,
    auth: &HttpAuthBearer,
    user_id: &str,
    message: &GmailMessage,
    params: GmailMessageImportParams,
) -> Result<GmailMessage, GmailSendError> {
    debug!("prepare gmail message import");
    trace!("message: {message:?}");
    trace!("params: {params:?}");

    let mut url = gmail_api_url(&["users", user_id, "messages", "import"])?;

    {
        let mut query = url.query_pairs_mut();
        let source = params.internal_date_source;

        query.extend_pairs(to_field_pairs("internalDateSource", &source)?);

        if params.deleted {
            query.append_pair("deleted", "true");
        }

        if params.never_mark_spam {
            query.append_pair("neverMarkSpam", "true");
        }

        if params.process_for_calendar {
            query.append_pair("processForCalendar", "true");
        }
    }

    let request = gmail_request_json(auth, "POST", url, message)?;

    let out = gmail_send(io, request).await?;

    debug!("message imported");
    trace!("out: {out:?}");

    Ok(out)
}
