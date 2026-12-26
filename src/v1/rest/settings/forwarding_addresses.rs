//! # Gmail forwarding addresses
//!
//! Gmail forwarding addresses (`users.settings.forwardingAddresses`):
//! list, get, create, delete.
//!
//! <https://developers.google.com/gmail/api/reference/rest/v1/users.settings.forwardingAddresses>

use alloc::string::String;

use serde::{Deserialize, Serialize};

use crate::v1::rest::settings::GmailVerificationStatus;

#[cfg(feature = "client")]
pub mod create;
#[cfg(feature = "client")]
pub mod delete;
#[cfg(feature = "client")]
pub mod get;
#[cfg(feature = "client")]
pub mod list;

/// Forwarding address registered on a Gmail account.
#[derive(Debug, Clone, Default, Deserialize, Serialize, Eq, PartialEq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct GmailForwardingAddress {
    /// Email address messages can be forwarded to.
    #[serde(default)]
    pub forwarding_email: String,
    /// Verification status of the forwarding address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_status: Option<GmailVerificationStatus>,
}

#[cfg(test)]
mod tests {
    use serde_json::from_str;

    use crate::v1::rest::settings::{
        GmailVerificationStatus, forwarding_addresses::GmailForwardingAddress,
    };

    #[test]
    fn reads_a_verification_status_it_does_not_know() {
        let address = r#"{"forwardingEmail":"a@example.com","verificationStatus":"revoked"}"#;
        let address: GmailForwardingAddress = from_str(address).unwrap();
        assert_eq!(
            address.verification_status,
            Some(GmailVerificationStatus::Unknown)
        );
    }
}
