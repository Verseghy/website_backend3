//! Wire types of the credentials that are issued for another account
//! (ADR 0006 §5): so far `POST /api/admin/users/{id}/reset-link`, which
//! answers a [`ResetLinkResponse`].

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

/// A new one-time reset link, „Jelszó-visszaállító link”.
///
/// This answer is the only place that ever shows the link: the server stores
/// the hash of its token, so no request can read the link again.
// The doc comment above is exported into the TypeScript binding. No `Debug`
// on purpose, as on `TokenResponse`: it would print the credential.
#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ResetLinkResponse {
    /// The whole address, to be handed to the person.
    pub link: String,
    /// When the link stops working, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub expires_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_link_is_sent_with_its_expiry() {
        let response = ResetLinkResponse {
            link: "https://admin.example.test/admin/jelszo-visszaallitas#token=a".to_owned(),
            expires_at: "2026-12-10T10:00:00Z".parse().expect("RFC 3339"),
        };
        assert_eq!(
            serde_json::to_value(response).expect("serializes"),
            json!({
                "link": "https://admin.example.test/admin/jelszo-visszaallitas#token=a",
                "expires_at": "2026-12-10T10:00:00Z",
            })
        );
    }
}
