//! Wire types of the posts, „bejegyzések” (parity POS-L01).
//!
//! `GET /api/admin/posts` answers a `ListResponse<PostResponse>`
//! (`super::list`), and `GET /api/admin/posts/{id}` one [`PostResponse`].

use serde::Serialize;
use ts_rs::TS;

use crate::dtos::shared::CalendarDate;

/// A post as the post list and the post's page show it: without its body.
///
/// Its field names are the ones the post list sorts on (`sort=date`,
/// `sort=author_name`).
// The doc comment above is exported into the TypeScript binding. The
// description, the content, the gallery and the labels come with the post
// form. The preview token stays out of the list: whoever holds it can read
// the draft without signing in (ADR 0018).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PostResponse {
    /// The post's id, which its public address carries.
    #[ts(type = "number")]
    pub id: i64,
    /// The post's title, as the editors wrote it.
    pub title: String,
    /// The post's colour, `#rrggbb`.
    pub color: String,
    /// The address of the post's index image on the admin's own host,
    /// `/storage/posts_images/index/<file name>`, or `null` for a draft
    /// without one.
    // Root-relative, as an author's image is (ADR 0015 §3).
    pub index_image: Option<String>,
    /// The name of the post's author, or `null` for a draft without one.
    pub author_name: Option<String>,
    /// Whether the public site features the post („kiemelt”).
    pub featured: bool,
    /// The post's date, or `null` for a draft without one.
    pub date: Option<CalendarDate>,
    /// Whether the post is published; a post that is not is a draft.
    pub published: bool,
}
