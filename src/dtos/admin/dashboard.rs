//! Wire types of the dashboard, „Irányítópult” (ADR 0019 §6; parity NEW-12).
//!
//! `GET /api/admin/dashboard` answers a [`DashboardResponse`] to every
//! signed-in account. Each of its members is one section and is there only
//! for an account that may see it (`crate::domain::dashboard::Section`), so
//! an account that may see none gets `{}`, never a `403`. A later section is
//! one more optional member: an admin that does not know it ignores it.
//!
//! The figures may be a few minutes old (`crate::domain::dashboard::CACHE_TTL`).

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::{
    domain::{
        dashboard::{NamedCount, PostStatistics, Ranking, WaitingDraft, WaitingDrafts},
        date_text::DateTextError,
    },
    dtos::shared::CalendarDate,
};

/// The dashboard as the signed-in account may see it: a section that needs a
/// permission which the account lacks is left out.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DashboardResponse {
    /// The drafts that wait for a publisher: with `edit posts` and
    /// `publish posts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub waiting_drafts: Option<WaitingDraftsResponse>,
    /// The published posts of the last twelve months, counted: with
    /// `edit posts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub post_statistics: Option<PostStatisticsResponse>,
}

/// The live drafts, which wait for somebody to publish them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct WaitingDraftsResponse {
    /// How many there are.
    #[ts(type = "number")]
    pub total: i64,
    /// The ten that were created first, the oldest first.
    pub oldest: Vec<WaitingDraftResponse>,
}

/// A draft that waits for somebody to publish it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct WaitingDraftResponse {
    /// The post's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The post's title.
    pub title: String,
    /// The author's name; `null` for a draft without an author.
    pub author_name: Option<String>,
    /// When the draft was created, an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub created_at: DateTime<Utc>,
}

/// How many posts were published, by the date that each post carries, in the
/// current month in Budapest and the eleven before it. Posts in the trash do
/// not count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct PostStatisticsResponse {
    /// The twelve months, the latest first, those without a post included.
    pub months: Vec<MonthCountResponse>,
    /// The authors of these posts.
    pub authors: RankingResponse,
    /// The labels on these posts, those in the trash left out. A post with
    /// several labels counts for each.
    pub labels: RankingResponse,
}

/// How many posts one month has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MonthCountResponse {
    /// The month, as its first day.
    pub month: CalendarDate,
    /// Its posts.
    #[ts(type = "number")]
    pub posts: i64,
}

/// The authors, or the labels, with the most posts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RankingResponse {
    /// At most ten of them, the one with the most posts first, and those with
    /// as many posts by name.
    pub rows: Vec<NamedCountResponse>,
    /// How many more have at least one post.
    #[ts(type = "number")]
    pub others: i64,
}

/// How many posts one author, or one label, has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct NamedCountResponse {
    /// The record's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The record's name.
    pub name: String,
    /// Its posts.
    #[ts(type = "number")]
    pub posts: i64,
}

impl From<WaitingDraft> for WaitingDraftResponse {
    /// The wire form of a waiting draft.
    ///
    /// - `draft`: the draft.
    fn from(draft: WaitingDraft) -> Self {
        Self {
            id: draft.id,
            title: draft.title,
            author_name: draft.author_name,
            created_at: draft.created_at,
        }
    }
}

impl From<WaitingDrafts> for WaitingDraftsResponse {
    /// The wire form of the waiting drafts.
    ///
    /// - `drafts`: the drafts and their number.
    fn from(drafts: WaitingDrafts) -> Self {
        Self {
            total: drafts.total,
            oldest: drafts.oldest.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<NamedCount> for NamedCountResponse {
    /// The wire form of one row of a ranking.
    ///
    /// - `count`: the row.
    fn from(count: NamedCount) -> Self {
        Self {
            id: count.id,
            name: count.name,
            posts: count.posts,
        }
    }
}

impl From<Ranking> for RankingResponse {
    /// The wire form of a ranking.
    ///
    /// - `ranking`: the ranking.
    fn from(ranking: Ranking) -> Self {
        Self {
            rows: ranking.rows.into_iter().map(Into::into).collect(),
            others: ranking.others,
        }
    }
}

impl TryFrom<PostStatistics> for PostStatisticsResponse {
    type Error = DateTextError;

    /// The wire form of the post statistics.
    ///
    /// - `statistics`: the statistics.
    ///
    /// # Errors
    ///
    /// [`DateTextError::YearOutOfRange`] for a month outside the years 0001 to
    /// 9999, which only a clock that far off can give.
    fn try_from(statistics: PostStatistics) -> Result<Self, Self::Error> {
        Ok(Self {
            months: statistics
                .months
                .into_iter()
                .map(|count| {
                    Ok(MonthCountResponse {
                        month: CalendarDate::new(count.month)?,
                        posts: count.posts,
                    })
                })
                .collect::<Result<_, Self::Error>>()?,
            authors: statistics.authors.into(),
            labels: statistics.labels.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, TimeZone as _};
    use serde_json::json;

    use super::*;
    use crate::domain::dashboard::MonthCount;

    /// The first day of a month.
    fn first(year: i32, month: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, 1).expect("a month")
    }

    #[test]
    fn a_section_that_the_account_may_not_see_is_left_out() {
        let nothing = DashboardResponse {
            waiting_drafts: None,
            post_statistics: None,
        };
        assert_eq!(serde_json::to_value(nothing).expect("json"), json!({}));
    }

    #[test]
    fn the_sections_have_the_documented_form() {
        let ranking = Ranking {
            rows: vec![NamedCount {
                id: 7,
                name: "Őz szakkör".to_owned(),
                posts: 3,
            }],
            others: 2,
        };
        let statistics = PostStatistics {
            months: vec![
                MonthCount {
                    month: first(2026, 12),
                    posts: 3,
                },
                MonthCount {
                    month: first(2026, 11),
                    posts: 0,
                },
            ],
            authors: ranking,
            labels: Ranking::default(),
        };
        let drafts = WaitingDrafts {
            total: 12,
            oldest: vec![WaitingDraft {
                id: 5,
                title: "Vázlat".to_owned(),
                author_name: None,
                created_at: Utc
                    .with_ymd_and_hms(2026, 11, 2, 8, 0, 0)
                    .single()
                    .expect("an instant"),
            }],
        };
        let response = DashboardResponse {
            waiting_drafts: Some(drafts.into()),
            post_statistics: Some(statistics.try_into().expect("the months")),
        };
        assert_eq!(
            serde_json::to_value(response).expect("json"),
            json!({
                "waiting_drafts": {
                    "total": 12,
                    "oldest": [{
                        "id": 5,
                        "title": "Vázlat",
                        "author_name": null,
                        "created_at": "2026-11-02T08:00:00Z",
                    }],
                },
                "post_statistics": {
                    "months": [
                        {"month": "2026-12-01", "posts": 3},
                        {"month": "2026-11-01", "posts": 0},
                    ],
                    "authors": {
                        "rows": [{"id": 7, "name": "Őz szakkör", "posts": 3}],
                        "others": 2,
                    },
                    "labels": {"rows": [], "others": 0},
                },
            })
        );
    }

    #[test]
    fn a_month_outside_the_wire_form_is_an_error() {
        let statistics = PostStatistics {
            months: vec![MonthCount {
                month: first(10_000, 1),
                posts: 0,
            }],
            authors: Ranking::default(),
            labels: Ranking::default(),
        };
        assert!(PostStatisticsResponse::try_from(statistics).is_err());
    }
}
