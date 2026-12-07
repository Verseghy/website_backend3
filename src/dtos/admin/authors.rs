//! Wire types of the authors, „szerzők” (parity AUT-01).
//!
//! `GET /api/admin/authors` answers a `ListResponse<AuthorResponse>`
//! (`super::list`), and `GET /api/admin/authors/{id}` one
//! [`AuthorResponse`].

use serde::Serialize;
use ts_rs::TS;

/// An author as the admin reads it: in the author list and in the author
/// picker of the post form.
///
/// Its field names are the ones the author list sorts on (`sort=name`,
/// `sort=description`, `sort=id`).
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out until a screen shows them: the history panel reads
// them from the revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct AuthorResponse {
    /// The author's id, which public links to the author's posts carry.
    #[ts(type = "number")]
    pub id: i64,
    /// The author's name, as the editors wrote it.
    pub name: String,
    /// The author's short description, or `null` for none.
    pub description: Option<String>,
    /// The address of the author's image on the admin's own host,
    /// `/storage/authors_images/<file name>`, or `null` for none.
    // Root-relative, never built from `media.public_base_url` (ADR 0015 §3):
    // the admin's CSP loads images from its own host only.
    pub image: Option<String>,
}
