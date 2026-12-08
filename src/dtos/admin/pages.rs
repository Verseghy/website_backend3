//! Wire types of the information pages, „oldalak” (parity PAGE-01).
//!
//! `GET /api/admin/pages` answers a `ListResponse<PageResponse>`
//! (`super::list`), and `GET /api/admin/pages/{id}` one [`PageResponse`].

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

/// A page as the page list shows it: without its body.
///
/// Its field names are the ones the page list sorts on (`sort=title`,
/// `sort=updated_at`).
// The doc comment above is exported into the TypeScript binding. The internal
// note, the SEO description and the content come with the page form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PageResponse {
    /// The page's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The page's title, as the editors wrote it.
    pub title: String,
    /// The last part of the page's public address, `/information/<slug>`.
    pub slug: String,
    /// Whether the public site serves the page; one that it does not is
    /// hidden.
    pub published: bool,
    /// The last change, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub updated_at: DateTime<Utc>,
}
