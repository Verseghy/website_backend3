//! Wire types of the posts, „bejegyzések” (parity POS-L01, POS-F01).
//!
//! `GET /api/admin/posts` answers a `ListResponse<PostResponse>`
//! (`super::list`), `GET /api/admin/posts/{id}` one [`PostResponse`], and
//! `GET /api/admin/posts/defaults` the [`PostDefaultsResponse`].
//! `POST /api/admin/posts` reads a [`PostRequest`] from the `fields` part of a
//! multipart body, whose other part is the index image's file, and `PUT
//! /api/admin/posts/{id}` a [`PostEditRequest`] from a JSON body, both through
//! the write contract of `super::write`. Both answer the saved post as a
//! [`PostResponse`], and so do the image uploads, `POST
//! /api/admin/posts/{id}/index_image` and `POST /api/admin/posts/{id}/images`.
//! An update may bring the post's body, which the content write service
//! stores (`crate::models::content`): a refused one answers
//! `super::content::ContentErrorEnvelope`, and the answer to one that the
//! sanitiser changed carries `normalized` (`super::content::ContentNormalized`).
//! [`post_input_envelope`] is the answer to a save that cannot be stored,
//! [`post_save_refusal_code`] to one that the account may not make, and
//! [`publish_error_envelope`] to a published post that lacks something.
//!
//! The list of the trash (`trashed=true`) sends each post with `deleted`,
//! when and by whom it was deleted (`super::trash`); no other answer has the
//! member. The delete and the restore read no body and answer the post; a
//! delete or a restore of a published post by an account without `publish
//! posts` is refused with `post.published_locked`, the code of a refused save
//! of a published post (ADR 0018 §1.2), and a restore while the post's author
//! is in the trash with [`restore_author_trashed_envelope`] (ADR 0011 §3).
//!
//! `GET /api/admin/posts/{id}/link` answers the [`PostLinkResponse`], the
//! address at which the post can be seen outside the admin, and so does
//! `POST /api/admin/posts/{id}/preview-token`, which replaces a draft's
//! preview token (parity POS-H06, POS-H07).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{
    content::ContentNormalized,
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    trash::DeletionResponse,
    write::{deserialize_object, field_error_envelope},
};
use crate::{
    domain::{
        authz::PostSaveRefusal,
        post_links::PostLink,
        posts::{DATE_FIELD, INDEX_IMAGE_FIELD, PostInputError, PublishError},
    },
    dtos::shared::CalendarDate,
};

/// A post as the post list, the post's page and its form show it: without
/// its body.
///
/// Its field names are the ones the post list sorts on (`sort=date`,
/// `sort=author_name`).
// The doc comment above is exported into the TypeScript binding. The
// description and the ids of the labels and the author are in the list too,
// although no column shows them: ra-core opens a record's page with the
// list's row, so the two have one shape. So is the gallery. The body comes
// with the post form's content tab, which will read it on its own. The preview
// token stays out of the list: whoever holds it can read the draft without
// signing in (ADR 0018).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PostResponse {
    /// The post's id, which its public address carries.
    #[ts(type = "number")]
    pub id: i64,
    /// The post's title, as the editors wrote it.
    pub title: String,
    /// The post's short description, or `null` for none.
    pub description: Option<String>,
    /// The post's colour, `#rrggbb`.
    pub color: String,
    /// The address of the post's index image on the admin's own host,
    /// `/storage/posts_images/index/<file name>`, or `null` for a draft that
    /// came without one.
    // Root-relative, as an author's image is (ADR 0015 §3).
    pub index_image: Option<String>,
    /// The addresses of the post's gallery, `/storage/posts_images/<file
    /// name>`, in its order; `[]` for none. A few old posts have files there
    /// that are no images, such as a PDF.
    pub images: Vec<String>,
    /// The ids of the post's labels, ascending, with those of labels in the
    /// trash: the labels' list does not answer them, and a restored label is
    /// back on its posts. Send them back as they are to keep them.
    #[ts(type = "Array<number>")]
    pub label_ids: Vec<i64>,
    /// The id of the post's author, or `null` for a draft without one.
    #[ts(type = "number | null")]
    pub author_id: Option<i64>,
    /// The name of the post's author, or `null` for a draft without one.
    pub author_name: Option<String>,
    /// Whether the public site features the post („kiemelt”).
    pub featured: bool,
    /// The post's date, or `null` for a draft without one.
    pub date: Option<CalendarDate>,
    /// Whether the post is published; a post that is not is a draft.
    pub published: bool,
    /// The version of the record that this answer shows, its `updated_at` as an
    /// RFC 3339 instant in UTC: an update and an upload of the index image or
    /// of a gallery image send it back unchanged as `version` (ADR 0064).
    /// Compare it only for equality, as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
    /// When and by whom it was deleted: only in the list of the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deleted: Option<DeletionResponse>,
    /// What the server changed in the body that an update sent, which it
    /// stored as the sanitiser wrote it: only in the answer to such an
    /// update (the drift canary, ADR 0013 §5).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub normalized: Option<ContentNormalized>,
}

/// What the post form fills in when it opens: the same for every account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PostDefaultsResponse {
    /// Today in Europe/Budapest by the server's clock: the date of a new post
    /// and of a draft that has none. Never use the browser's day for it.
    pub date: CalendarDate,
}

/// Which address a [`PostLinkResponse`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum PostLinkKind {
    /// A draft's preview link.
    Preview,
    /// A published post's public address.
    Public,
}

/// The address at which a post can be seen outside the admin, on the public
/// website: what the post form's „Közzététel” tab shows and copies.
///
/// A draft's is its preview link, `{site}/posts/preview/{id}?token=…`, with
/// which anybody who has it reads the draft without signing in, so pass it on
/// only to those who should. It is answered only here and never kept: replacing
/// the token (`POST /api/admin/posts/{id}/preview-token`) ends the old link. A
/// draft without an author gets `url: null`: the public site cannot show its
/// preview, so no link is offered until an author is saved. A published
/// post's is its public address, `{site}/posts/{id}`.
// The doc comment above is exported into the TypeScript binding. The site is
// `settings.public_site_url` (`domain::public_urls`). `url: null` is the
// maintainer's answer to public-api.md O-6 (research: DECISIONS R9 (D14)).
// The token stays out of `PostResponse`, and so out of the list, which would
// otherwise hand out every draft's link at once. No `Debug` on purpose, as on
// `ResetLinkResponse`: a draft's link lets anybody read the draft, so a derived
// one would print a credential, and without it a `tracing` call that tries to
// log the answer does not compile. (The generated `posts::Model` still prints
// the token; nothing logs a post row.)
#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PostLinkResponse {
    /// Whether the post is a draft (`preview`) or published (`public`), as
    /// stored.
    pub kind: PostLinkKind,
    /// The address, or `null` for a draft without an author.
    pub url: Option<String>,
}

impl From<PostLink> for PostLinkResponse {
    /// The wire form of a post's address.
    ///
    /// - `link`: the address that `domain::post_links::post_link` chose.
    fn from(link: PostLink) -> Self {
        let (kind, url) = match link {
            PostLink::Preview(url) => (PostLinkKind::Preview, Some(url)),
            PostLink::PreviewNeedsAuthor => (PostLinkKind::Preview, None),
            PostLink::Public(url) => (PostLinkKind::Public, Some(url)),
        };
        Self { kind, url }
    }
}

/// The properties that a post save writes, and no other: the `fields` part of
/// a create, whose `file` part is the index image, and, with the image's
/// address, the body of an update (`PostEditRequest`).
///
/// Read only from a JSON object with these members: any other member, such
/// as the record's `id` or `author_name`, is refused, so send only these. The
/// server trims the texts; the title has 1 to 255 characters and the
/// description at most 1024, and a description that is `null`, empty or only
/// white space is stored as none. The date is required: a `null` is refused
/// on its field, `post.date_required`.
///
/// The labels are all that the post has after the save, in any order. They
/// and the author are always sent, `[]` and `null` for none. A label or an
/// author that does not exist or is in the trash is refused on its field,
/// `field_unavailable_record`. A label that the post already has stays
/// accepted while it is in the trash.
///
/// `featured` and `published` are always sent, with the stored value when the
/// form does not change them. Without `publish posts` the server refuses a
/// changed `featured`, `post.featured_requires_publish`, and any save of a
/// post that is published or would be, `post.published_locked`. A published
/// post needs an author that is not in the trash, `post.author_required`.
// The doc comment above is exported into the TypeScript binding. The members
// are spelt as the `*_FIELD` constants of `domain::posts`, the `field` of a
// refusal; the tests below hold the two together. A label in the trash that
// the post already has stays accepted: ADR 0011 §3, and research: DECISIONS
// R48 (D208).
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PostRequest {
    /// The post's title.
    pub title: String,
    /// The post's short description, or `null` for none.
    // A body may also leave the member out, which counts as `null`, as
    // `domain::input::optional_text` says: an update replaces every field.
    pub description: Option<String>,
    /// The post's date, or `null` for a form whose date is empty.
    // Optional although every save needs it, so that a form without a date is
    // answered at its input and not as `invalid_body`. A body may leave the
    // member out, which counts as `null`.
    pub date: Option<CalendarDate>,
    /// The ids of the post's labels; `[]` for none.
    #[ts(type = "Array<number>")]
    pub label_ids: Vec<i64>,
    /// The id of the post's author, or `null` for none.
    #[ts(type = "number | null")]
    pub author_id: Option<i64>,
    /// The post's colour, `#rrggbb`.
    pub color: String,
    /// Whether the public site features the post („kiemelt”).
    pub featured: bool,
    /// Whether the post is published; `false` saves it as a draft.
    pub published: bool,
}

/// The members of a [`PostRequest`], read by serde's derive, which refuses a
/// repeated or wrongly typed member, a missing `title`, `label_ids`,
/// `author_id`, `color`, `featured` or `published`, a date that is not
/// `YYYY-MM-DD`, and, through `deny_unknown_fields`, an unknown member
/// (parity SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PostFields {
    title: String,
    description: Option<String>,
    date: Option<CalendarDate>,
    // The labels and the author are required: a script that does not know them
    // must not take them off the post. `deserialize_with` does it for the
    // author, where serde reads a missing `Option` as `None`.
    label_ids: Vec<i64>,
    #[serde(deserialize_with = "Option::deserialize")]
    author_id: Option<i64>,
    color: String,
    // Required too: a script that does not know them must not unpublish a
    // post or take it off the featured ones.
    featured: bool,
    published: bool,
}

impl<'de> Deserialize<'de> for PostRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let PostFields {
            title,
            description,
            date,
            label_ids,
            author_id,
            color,
            featured,
            published,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members title, description, date, label_ids, author_id, \
             color, featured and published",
        )?;
        Ok(Self {
            title,
            description,
            date,
            label_ids,
            author_id,
            color,
            featured,
            published,
        })
    }
}

/// The body of a post update: the members of `PostRequest`, under the same
/// rules, the index image, the gallery and, optionally, the post's body.
///
/// The image is always sent: the address that the post's `index_image` has
/// keeps it, and the address that one of the post's revisions shows brings that
/// image back. Any other address is refused with `field_unknown_image`, and
/// `null` with `post.index_image_required`: an image can be replaced, never
/// cleared. A new image is uploaded on its own,
/// `POST /api/admin/posts/{id}/index_image`.
///
/// The gallery is always sent whole, in the order to store: the addresses that
/// the post's `images` has, without those to take out, and any that the
/// `images` of one of the post's revisions shows, to bring them back. Any other
/// address is refused with `field_unknown_image`, and a repeated one counts
/// once. A new image is added to the end on its own,
/// `POST /api/admin/posts/{id}/images`.
///
/// The body, `content`, is the rich-text editor's HTML. Left out, the stored
/// body stays as it is; it cannot be `null`. The server stores it as its
/// sanitiser writes it (ADR 0013 §5): a body that the sanitiser or the checks
/// of an admin write refuse answers `422` with the field `content` and every
/// finding in `problems` (`ContentErrorEnvelope`), and the answer to a body
/// that the sanitiser changed carries `normalized`, with the stored body.
// The doc comment above is exported into the TypeScript binding. The body is
// optional because the body editor sends it only when it changed, so a save
// of the other fields keeps the stored bytes (editor.md §4.5, "As built";
// research: DECISIONS R65 (D292)).
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PostEditRequest {
    /// The other members.
    #[ts(flatten)]
    pub properties: PostRequest,
    /// The address of the image to keep or to bring back, or `null` for a form
    /// that has none.
    pub index_image: Option<String>,
    /// The addresses of the gallery after the save, in order; `[]` for none.
    pub images: Vec<String>,
    /// The post's body, HTML; left out to keep the stored one.
    #[ts(optional)]
    pub content: Option<String>,
}

/// The members of a [`PostEditRequest`], read as [`PostFields`] are, which
/// says why each is required. Written out again, because serde's `flatten`
/// does not work with `deny_unknown_fields`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PostEditFields {
    title: String,
    description: Option<String>,
    date: Option<CalendarDate>,
    label_ids: Vec<i64>,
    #[serde(deserialize_with = "Option::deserialize")]
    author_id: Option<i64>,
    color: String,
    featured: bool,
    published: bool,
    // Required: a client that does not know the member, such as a tab that was
    // open before this release, is told so, and not that its form has no
    // image.
    #[serde(deserialize_with = "Option::deserialize")]
    index_image: Option<String>,
    images: Vec<String>,
    // Optional, and never `null`: absent keeps the stored body, while a `null`
    // could only mean to clear it, which no form asks for.
    #[serde(default, deserialize_with = "present_body")]
    content: Option<String>,
}

/// Reads a `content` that is present: a string, never `null`. Its absence is
/// `None`, through `#[serde(default)]`.
///
/// - `deserializer`: the deserializer at the member.
fn present_body<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

impl<'de> Deserialize<'de> for PostEditRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let PostEditFields {
            title,
            description,
            date,
            label_ids,
            author_id,
            color,
            featured,
            published,
            index_image,
            images,
            content,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members title, description, date, label_ids, author_id, \
             color, featured, published, index_image and images, and optionally content",
        )?;
        Ok(Self {
            properties: PostRequest {
                title,
                description,
                date,
                label_ids,
                author_id,
                color,
                featured,
                published,
            },
            index_image,
            images,
            content,
        })
    }
}

/// The admin error envelope for a post save that was refused before the
/// database was asked (ADR 0021 §4): a `422` on the refused field.
///
/// - `error`: the refusal.
///
/// A missing date and a missing index image are the post's own
/// `post.date_required` (ADR 0018 §1.3) and `post.index_image_required`; every
/// other rule is a shared one ([`field_error_envelope`]).
#[must_use]
pub fn post_input_envelope(error: &PostInputError) -> ErrorEnvelope {
    let (code, field) = match error {
        PostInputError::Field(error) => return field_error_envelope(error),
        PostInputError::DateRequired => (ErrorCode::PostDateRequired, DATE_FIELD),
        PostInputError::IndexImageRequired => {
            (ErrorCode::PostIndexImageRequired, INDEX_IMAGE_FIELD)
        }
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(field.to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The code of a post save that the writer lock refused (ADR 0018 §1.2), a
/// `403`.
///
/// - `refusal`: the refusal of `domain::authz::check_post_save`.
#[must_use]
pub const fn post_save_refusal_code(refusal: PostSaveRefusal) -> ErrorCode {
    match refusal {
        PostSaveRefusal::PublishedLocked => ErrorCode::PostPublishedLocked,
        PostSaveRefusal::FeaturedRequiresPublish => ErrorCode::PostFeaturedRequiresPublish,
    }
}

/// The admin error envelope for a post that lacks what a published one must
/// have (ADR 0018 §1.3): a `422` on the field to fill in.
///
/// - `error`: what it lacks.
#[must_use]
pub fn publish_error_envelope(error: PublishError) -> ErrorEnvelope {
    let code = match error {
        PublishError::AuthorRequired => ErrorCode::PostAuthorRequired,
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(error.field().to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The admin error envelope for a restore of a post whose author is in the
/// trash (ADR 0011 §3): `409 post.restore_author_trashed`.
///
/// - `author`: the name of the post's author, which the Hungarian message
///   names, so the editor knows which author to restore first.
///
/// `field` is `null`: a restore sends no field, so the admin shows the
/// message as a notification.
#[must_use]
pub fn restore_author_trashed_envelope(author: &str) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([("author".to_owned(), ErrorParam::Text(author.to_owned()))]),
        ..ErrorEnvelope::new(ErrorCode::PostRestoreAuthorTrashed)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        domain::{
            input::{FieldError, FieldRule},
            posts::{
                AUTHOR_ID_FIELD, COLOR_FIELD, CONTENT_FIELD, DESCRIPTION_FIELD, FEATURED_FIELD,
                IMAGES_FIELD, LABEL_IDS_FIELD, PUBLISHED_FIELD, TITLE_FIELD,
            },
        },
        dtos::admin::history::ActorResponse,
    };

    #[test]
    fn a_post_serializes_without_deleted_and_a_trashed_one_with_its_deletion() {
        let post = PostResponse {
            id: 12,
            title: "Őszi hír".to_owned(),
            description: None,
            color: "#1E88E5".to_owned(),
            index_image: Some("/storage/posts_images/index/0f1e.jpg".to_owned()),
            images: vec![],
            label_ids: vec![2, 5],
            author_id: Some(7),
            author_name: Some("Alma szakkör".to_owned()),
            featured: false,
            date: Some("2026-10-24".parse().expect("a day")),
            published: true,
            version: "2026-12-09T08:15:30Z".parse().expect("RFC 3339"),
            deleted: None,
            normalized: None,
        };
        let mut json = json!({
            "id": 12,
            "title": "Őszi hír",
            "description": null,
            "color": "#1E88E5",
            "index_image": "/storage/posts_images/index/0f1e.jpg",
            "images": [],
            "label_ids": [2, 5],
            "author_id": 7,
            "author_name": "Alma szakkör",
            "featured": false,
            "date": "2026-10-24",
            "published": true,
            "version": "2026-12-09T08:15:30Z",
        });
        assert_eq!(serde_json::to_value(&post).expect("serializes"), json);
        let trashed = PostResponse {
            deleted: Some(DeletionResponse {
                at: "2026-11-15T08:30:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
            ..post.clone()
        };
        let mut trashed_json = json.clone();
        trashed_json["deleted"] = json!({"at": "2026-11-15T08:30:00Z", "by": {"kind": "system"}});
        assert_eq!(
            serde_json::to_value(trashed).expect("serializes"),
            trashed_json
        );
        // The answer to an update whose body the sanitiser changed.
        let normalized = PostResponse {
            normalized: Some(ContentNormalized {
                content: "<p>x</p>".to_owned(),
                rules: vec![],
                removals: vec![],
            }),
            ..post
        };
        json["normalized"] = json!({"content": "<p>x</p>", "rules": [], "removals": []});
        assert_eq!(serde_json::to_value(normalized).expect("serializes"), json);
    }

    #[test]
    fn a_restore_while_the_author_is_in_the_trash_is_a_409_that_names_the_author() {
        let code = ErrorCode::PostRestoreAuthorTrashed;
        assert_eq!(code.status(), 409);
        assert_eq!(
            serde_json::to_value(restore_author_trashed_envelope("Alma szakkör"))
                .expect("serializes"),
            json!({
                "error": "post.restore_author_trashed",
                "description": code.default_description(),
                "field": null,
                "params": {"author": "Alma szakkör"},
            })
        );
    }

    #[test]
    fn a_request_has_exactly_the_eight_properties() {
        // Read as sent: trimming and checking are the domain's
        // (`PostInput::check`).
        let day = || "2026-10-24".parse::<CalendarDate>().expect("a day");
        for (body, description, date, label_ids, author_id) in [
            (
                json!({
                    TITLE_FIELD: " Hír ",
                    DESCRIPTION_FIELD: " Rövid",
                    DATE_FIELD: "2026-10-24",
                    LABEL_IDS_FIELD: [5, 2, 5],
                    AUTHOR_ID_FIELD: 7,
                    COLOR_FIELD: "kék",
                    FEATURED_FIELD: true,
                    PUBLISHED_FIELD: false,
                }),
                Some(" Rövid"),
                Some(day()),
                vec![5, 2, 5],
                Some(7),
            ),
            (
                json!({
                    "title": " Hír ",
                    "description": null,
                    "date": null,
                    "label_ids": [],
                    "author_id": null,
                    "color": "kék",
                    "featured": true,
                    "published": false,
                }),
                None,
                None,
                vec![],
                None,
            ),
            (
                json!({
                    "title": " Hír ",
                    "label_ids": [],
                    "author_id": null,
                    "color": "kék",
                    "featured": true,
                    "published": false,
                }),
                None,
                None,
                vec![],
                None,
            ),
        ] {
            assert_eq!(
                serde_json::from_value::<PostRequest>(body).expect("valid"),
                PostRequest {
                    title: " Hír ".to_owned(),
                    description: description.map(str::to_owned),
                    date,
                    label_ids,
                    author_id,
                    color: "kék".to_owned(),
                    featured: true,
                    published: false,
                }
            );
        }
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the eight properties,
        // the columns of other slices, the audit and trash columns, and a
        // typo.
        for extra in [
            "id",
            "author_name",
            "labels",
            "content",
            "index_image",
            "images",
            "preview_token",
            "created_by",
            "deleted_at",
            "Title",
        ] {
            let mut body = json!({
                "title": "Hír",
                "date": "2026-10-24",
                "label_ids": [],
                "author_id": null,
                "color": "#1E88E5",
                "featured": false,
                "published": false,
            });
            body[extra] = json!(null);
            let error = serde_json::from_value::<PostRequest>(body).expect_err(extra);
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{extra}`")),
                "{extra}: {error}"
            );
        }
    }

    #[test]
    fn a_request_refuses_a_missing_repeated_or_mistyped_member_and_non_objects() {
        const VALID: &str = r##"{"title":"Hír","date":"2026-10-24","label_ids":[2],"author_id":7,"color":"#1E88E5","featured":false,"published":true}"##;
        serde_json::from_str::<PostRequest>(VALID).expect("valid");
        // One member of the valid body replaced at a time.
        for (member, replacement) in [
            (r#""title":"Hír","#, ""),
            (r#""title":"Hír""#, r#""title":null"#),
            (r#""title":"Hír""#, r#""title":"Hír","title":"Más""#),
            (r#""title":"Hír""#, r#""title":"Hír","description":5"#),
            // A day has one form.
            (r#""2026-10-24""#, r#""""#),
            (r#""2026-10-24""#, r#""2026. 10. 24.""#),
            (r#""2026-10-24""#, r#""2026-10-24T00:00:00Z""#),
            (r#""2026-10-24""#, r#""2026-02-30""#),
            (r#""2026-10-24""#, "20261024"),
            // Left out, they would come off the post.
            (r#""label_ids":[2],"#, ""),
            (r#""author_id":7,"#, ""),
            ("[2]", "null"),
            ("[2]", "2"),
            ("[2]", r#"["2"]"#),
            ("[2]", "[null]"),
            ("[2]", "[2.5]"),
            ("[2]", "[9223372036854775808]"),
            (r#""author_id":7"#, r#""author_id":"7""#),
            (r#""author_id":7"#, r#""author_id":[7]"#),
            (r##","color":"#1E88E5""##, ""),
            // Left out, they would unpublish the post or take its star off.
            (r#","featured":false"#, ""),
            (r#","published":true"#, ""),
            (r#""featured":false"#, r#""featured":null"#),
            (r#""published":true"#, r#""published":1"#),
            (r#""published":true"#, r#""published":"true""#),
        ] {
            let body = VALID.replacen(member, replacement, 1);
            assert_ne!(body, VALID, "{member}");
            assert!(
                serde_json::from_str::<PostRequest>(&body).is_err(),
                "{body}"
            );
        }
        for body in [
            "{}",
            r##"["Hír",null,"2026-10-24",[2],null,"#1E88E5",false,false]"##,
            "null",
        ] {
            assert!(serde_json::from_str::<PostRequest>(body).is_err(), "{body}");
        }
    }

    #[test]
    fn an_edit_is_the_eight_properties_the_gallery_and_the_image_which_may_be_null() {
        let mut body = json!({
            TITLE_FIELD: "Hír",
            DATE_FIELD: "2026-10-24",
            LABEL_IDS_FIELD: [2],
            AUTHOR_ID_FIELD: 7,
            COLOR_FIELD: "#1E88E5",
            FEATURED_FIELD: true,
            PUBLISHED_FIELD: false,
        });
        let properties: PostRequest = serde_json::from_value(body.clone()).expect("valid");
        let gallery = ["/storage/posts_images/b.jpg", "/storage/posts_images/a.pdf"];
        body[IMAGES_FIELD] = json!(gallery);
        for image in [None, Some("/storage/posts_images/index/a.jpg")] {
            body[INDEX_IMAGE_FIELD] = json!(image);
            assert_eq!(
                serde_json::from_value::<PostEditRequest>(body.clone()).expect("valid"),
                PostEditRequest {
                    properties: properties.clone(),
                    index_image: image.map(str::to_owned),
                    images: gallery.map(str::to_owned).into(),
                    content: None,
                }
            );
        }
        // The body is optional: sent, it is taken as it is.
        for content in ["", "<p>Szöveg</p>", "<p onclick=\"x\">nyers</p>"] {
            let mut body = body.clone();
            body[CONTENT_FIELD] = json!(content);
            assert_eq!(
                serde_json::from_value::<PostEditRequest>(body)
                    .expect("valid")
                    .content
                    .as_deref(),
                Some(content)
            );
        }
        // What the create refuses, the edit refuses too, and a body that is
        // no text, `null` included.
        for (member, value) in [
            ("id", json!(1)),
            (INDEX_IMAGE_FIELD, json!(5)),
            (IMAGES_FIELD, json!(null)),
            (IMAGES_FIELD, json!([null])),
            (IMAGES_FIELD, json!({ "0": "a.jpg" })),
            (CONTENT_FIELD, json!(null)),
            (CONTENT_FIELD, json!(5)),
            (CONTENT_FIELD, json!(["<p>x</p>"])),
        ] {
            let mut body = body.clone();
            body[member] = value;
            assert!(
                serde_json::from_value::<PostEditRequest>(body).is_err(),
                "{member}"
            );
        }
        for member in [
            TITLE_FIELD,
            LABEL_IDS_FIELD,
            AUTHOR_ID_FIELD,
            COLOR_FIELD,
            FEATURED_FIELD,
            PUBLISHED_FIELD,
            INDEX_IMAGE_FIELD,
            IMAGES_FIELD,
        ] {
            let mut body = body.clone();
            body.as_object_mut().expect("an object").remove(member);
            let error = serde_json::from_value::<PostEditRequest>(body).expect_err(member);
            let missing = format!("missing field `{member}`");
            assert!(error.to_string().contains(&missing), "{error}");
        }
        assert!(serde_json::from_value::<PostEditRequest>(json!([])).is_err());
    }

    #[test]
    fn a_missing_date_or_image_is_the_posts_own_code_and_any_other_rule_a_shared_one() {
        for (error, code, field) in [
            (PostInputError::DateRequired, "post.date_required", "date"),
            (
                PostInputError::IndexImageRequired,
                "post.index_image_required",
                "index_image",
            ),
        ] {
            let missing = post_input_envelope(&error);
            assert_eq!(missing.error.status(), 422);
            assert_eq!(
                serde_json::to_value(&missing).expect("serializes"),
                json!({
                    "error": code,
                    "description": error.to_string(),
                    "field": field,
                    "params": {},
                })
            );
        }
        let error = FieldError::new(TITLE_FIELD, FieldRule::TooLong { max: 255 });
        assert_eq!(
            post_input_envelope(&PostInputError::Field(error)),
            field_error_envelope(&error)
        );
    }

    #[test]
    fn the_writer_lock_is_a_403_and_what_a_published_post_lacks_a_422_on_its_field() {
        for (refusal, code) in [
            (
                PostSaveRefusal::PublishedLocked,
                ErrorCode::PostPublishedLocked,
            ),
            (
                PostSaveRefusal::FeaturedRequiresPublish,
                ErrorCode::PostFeaturedRequiresPublish,
            ),
        ] {
            assert_eq!(post_save_refusal_code(refusal), code);
            assert_eq!(code.status(), 403);
        }
        let error = PublishError::AuthorRequired;
        let envelope = publish_error_envelope(error);
        assert_eq!(envelope.error.status(), 422);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "post.author_required",
                "description": error.to_string(),
                "field": "author_id",
                "params": {},
            })
        );
    }

    #[test]
    fn a_link_is_its_kind_and_its_address_which_a_draft_without_an_author_lacks() {
        let preview = "https://example.org/posts/preview/7?token=Ab1";
        for (link, body) in [
            (
                PostLink::Preview(preview.to_owned()),
                json!({ "kind": "preview", "url": preview }),
            ),
            (
                PostLink::PreviewNeedsAuthor,
                json!({ "kind": "preview", "url": null }),
            ),
            (
                PostLink::Public("https://example.org/posts/7".to_owned()),
                json!({ "kind": "public", "url": "https://example.org/posts/7" }),
            ),
        ] {
            let response = PostLinkResponse::from(link.clone());
            assert_eq!(
                serde_json::to_value(&response).expect("serializes"),
                body,
                "{link:?}"
            );
        }
        let declaration = PostLinkResponse::decl(&ts_rs::Config::default());
        for member in ["kind: PostLinkKind", "url: string | null"] {
            assert!(declaration.contains(member), "{member}: {declaration}");
        }
        assert_eq!(
            PostLinkKind::decl(&ts_rs::Config::default()),
            r#"type PostLinkKind = "preview" | "public";"#
        );
    }

    #[test]
    fn the_request_binding_takes_a_null_description_date_and_author() {
        let declaration = PostRequest::decl(&ts_rs::Config::default());
        for member in [
            "title: string",
            "description: string | null",
            "date: CalendarDate | null",
            "label_ids: Array<number>",
            "author_id: number | null",
            "color: string",
            "featured: boolean",
            "published: boolean",
        ] {
            assert!(declaration.contains(member), "{member}: {declaration}");
        }
    }
}
