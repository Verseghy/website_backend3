//! Wire types of the public read API under `/api/v1` (ADR 0005,
//! public-api.md).
//!
//! Every type here derives `utoipa::ToSchema` (responses and bodies) or
//! `utoipa::IntoParams` (query and path parameters), and serde's names are
//! the only names (ADR 0005 §1-§2). The rules the utoipa spike found for
//! these types, such as `#[schema(required = true)]` on every `Option`
//! field, are in docs/design/openapi-spike.md §3.
//!
//! - [`archive`]: the `ArchiveMonth` of `GET /api/v1/archive` and the path
//!   parameters of a month, which the events share (public-api.md §6.5).
//! - [`banners`]: the `Banner` of `GET /api/v1/banners` (public-api.md
//!   §6.12).
//! - [`canteen`]: the `CanteenDay` and `CanteenMenu` of
//!   `GET /api/v1/canteen/{isoYear}/{isoWeek}`, the `CurrentCanteenWeeks` of
//!   `GET /api/v1/canteen/current` with its two `CanteenWeek`s, and the path
//!   parameters of a week (public-api.md §6.6, §7.8, §7.9).
//! - [`colleagues`]: the `Colleague` of `GET /api/v1/colleagues`
//!   (public-api.md §6.10, §7.13).
//! - [`diaktoll`]: the `DiaktollIssue` of `GET /api/v1/diaktoll`
//!   (public-api.md §6.14).
//! - [`error`]: the `Error` body of every `4xx` and `5xx` (public-api.md
//!   §6.15, §8).
//! - [`events`]: the `Event` of `GET /api/v1/events/{year}/{month}`
//!   (public-api.md §6.7).
//! - [`posts`]: the `PostDetail` of `GET /api/v1/posts/{id}`, and the
//!   `PostList` of every paged post list with its `PostSummary` items, its
//!   `PageInfo`, and the query parameters of those lists and of a draft's
//!   preview (public-api.md §5.4, §6.1-§6.3).
//! - [`authors`]: the `Author` of `GET /api/v1/authors/{id}` and of a post's
//!   detail, the `AuthorRef` of a list item and the path parameter of the
//!   author routes (public-api.md §6.1, §6.2, §6.4, §7.4).
//! - [`labels`]: the `Label` of `GET /api/v1/labels/{id}` and of a post's
//!   labels, and the path parameter of the label routes (public-api.md §6.1,
//!   §6.4, §7.5).
//! - [`menu`]: the `MenuItem` of `GET /api/v1/menu`, whose schema refers to
//!   itself (public-api.md §6.8).
//! - [`notices`]: the `Notice` of `GET /api/v1/notices` and its
//!   `NoticePriority` (public-api.md §6.11).
//! - [`pages`]: the `Page` of `GET /api/v1/pages/{slug}` with its constant
//!   `PageTemplate` and `PageExtras` (public-api.md §6.9).
//! - [`site_settings`]: the `SiteSettings` of `GET /api/v1/settings` and its
//!   `Phone` (public-api.md §6.13).
//!
//! The other response types arrive with the public endpoint slices (ADR 0025
//! §3, class (c)).

pub mod archive;
pub mod authors;
pub mod banners;
pub mod canteen;
pub mod colleagues;
pub mod diaktoll;
pub mod error;
pub mod events;
pub mod labels;
pub mod menu;
pub mod notices;
pub mod pages;
pub mod posts;
pub mod site_settings;
