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
        dashboard::{
            CanteenCoverage, EditsPerUser, MostRead, NamedCount, PostStatistics, Ranking,
            RecordReads, UncoveredWeek, UserEdits, WaitingDraft, WaitingDrafts,
        },
        date_text::DateTextError,
        media_storage::{Measurement, MediaStorage, PlaceFigures, PlaceKind},
    },
    dtos::{admin::canteen_weeks::CanteenWeekRef, shared::CalendarDate},
};

/// The dashboard as the signed-in account may see it: a section that asks for a
/// permission or a role which the account lacks is left out.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DashboardResponse {
    /// The drafts that wait for a publisher: with `edit posts` and
    /// `publish posts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub waiting_drafts: Option<WaitingDraftsResponse>,
    /// The weekdays of the next two weeks without a canteen day: with
    /// `edit canteens`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub canteen_coverage: Option<CanteenCoverageResponse>,
    /// The published posts of the last twelve months, counted: with
    /// `edit posts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub post_statistics: Option<PostStatisticsResponse>,
    /// The posts that the public API is asked for most: with `edit posts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub most_read_posts: Option<MostReadResponse>,
    /// The information pages that the public API is asked for most: with
    /// `edit pages`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub most_read_pages: Option<MostReadResponse>,
    /// How often each person changed the site's content: for the `admin` role
    /// only, whatever extra permissions another account has.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub edits_per_user: Option<EditsPerUserResponse>,
    /// What each folder of the uploads volume holds: with `manage media`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub media_storage: Option<MediaStorageResponse>,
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

/// The weekdays, Monday to Friday, that have no canteen day, among today and
/// the thirteen days after it in Budapest. A canteen day in the trash does not
/// cover its date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct CanteenCoverageResponse {
    /// The first day looked at, today.
    pub first: CalendarDate,
    /// The last day looked at.
    pub last: CalendarDate,
    /// The weeks with a missing weekday, the nearest first; empty when none is
    /// missing.
    pub weeks: Vec<UncoveredWeekResponse>,
}

/// The weekdays of one week that have no canteen day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct UncoveredWeekResponse {
    /// The ISO week, as the address of the week editor names it.
    pub week: CanteenWeekRef,
    /// The days without a canteen day, in order; never empty.
    pub days: Vec<CalendarDate>,
}

/// The posts, or the information pages, that the public API is asked for
/// most, among those that the public website shows now. The numbers count
/// requests, not visitors: the website may ask twice for one view, and search
/// engines ask too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MostReadResponse {
    /// At most ten of the last 7 days, today included, the most read first,
    /// and those with as many reads by title.
    pub last_7_days: Vec<RecordReadsResponse>,
    /// The same of the last 30 days.
    pub last_30_days: Vec<RecordReadsResponse>,
}

/// How often the public API was asked for one record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct RecordReadsResponse {
    /// The record's id.
    #[ts(type = "number")]
    pub id: i64,
    /// Its title.
    pub title: String,
    /// Its reads, at least one. A number above 2^53 − 1 is sent as that one.
    #[ts(type = "number")]
    pub reads: i64,
}

/// How often each person changed the site's content in the last 90 days. What
/// one request did is one edit, and the images that a save uploads beside it
/// are no edits of their own; signing in, the accounts and the media library do
/// not count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct EditsPerUserResponse {
    /// At most ten people, the one with the most edits in the last 90 days
    /// first.
    pub rows: Vec<UserEditsResponse>,
    /// How many more people have at least one edit in these days.
    #[ts(type = "number")]
    pub others: i64,
}

/// How often one person changed the site's content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct UserEditsResponse {
    /// The account's id, by which the activity log filters.
    #[ts(type = "number")]
    pub id: i64,
    /// The account's name, as the activity log shows it.
    pub name: String,
    /// Whether the account is still in use: active and not in the trash.
    pub active: bool,
    /// Its edits in the last 90 days, today included.
    #[ts(type = "number")]
    pub last_90_days: i64,
    /// Those of them in the last 30 days, today included.
    #[ts(type = "number")]
    pub last_30_days: i64,
}

/// What the daily scan of the uploads volume has left. Before the first scan
/// both members are `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaStorageResponse {
    /// The figures of the last scan that succeeded; `null` when none has.
    pub measurement: Option<MediaMeasurementResponse>,
    /// When the last scan began, an RFC 3339 instant in UTC, if it failed; the
    /// figures are those of an earlier one then. `null` when it succeeded.
    #[ts(type = "string | null")]
    pub failed_at: Option<DateTime<Utc>>,
}

/// What one scan of the uploads volume measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaMeasurementResponse {
    /// When the scan began, an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub measured_at: DateTime<Utc>,
    /// The size of every file together, in bytes, those of the folders that
    /// are not named included.
    #[ts(type = "number")]
    pub total_bytes: i64,
    /// How many files there are.
    #[ts(type = "number")]
    pub total_files: i64,
    /// The twenty largest folders, the largest first; then the files beside
    /// the folders, if there are any; then the media trash.
    pub places: Vec<MediaPlaceResponse>,
    /// How many more folders there are.
    #[ts(type = "number")]
    pub other_folders: i64,
}

/// What one place of the uploads volume holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MediaPlaceResponse {
    /// What the place is.
    pub kind: MediaPlaceKind,
    /// The folder's own name, never a path; empty for a place that is no
    /// folder.
    pub name: String,
    /// The size of its files together, in bytes.
    #[ts(type = "number")]
    pub bytes: i64,
    /// How many files it has.
    #[ts(type = "number")]
    pub files: i64,
}

/// What a place of the uploads volume is: a folder at its top (`folder`), the
/// files beside the folders (`root`), or the media trash (`trash`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum MediaPlaceKind {
    /// A folder at the top, with everything below it.
    Folder,
    /// The files directly at the top.
    Root,
    /// The media trash.
    Trash,
}

impl From<PlaceKind> for MediaPlaceKind {
    /// The wire form of a place's kind.
    ///
    /// - `kind`: the kind.
    fn from(kind: PlaceKind) -> Self {
        match kind {
            PlaceKind::Folder => Self::Folder,
            PlaceKind::Root => Self::Root,
            PlaceKind::Trash => Self::Trash,
        }
    }
}

impl From<PlaceFigures> for MediaPlaceResponse {
    /// The wire form of the figures of one place.
    ///
    /// - `place`: the figures.
    fn from(place: PlaceFigures) -> Self {
        Self {
            kind: place.kind.into(),
            name: place.name,
            bytes: place.bytes,
            files: place.files,
        }
    }
}

impl From<Measurement> for MediaMeasurementResponse {
    /// The wire form of the figures of one scan.
    ///
    /// - `measurement`: the figures.
    fn from(measurement: Measurement) -> Self {
        Self {
            measured_at: measurement.measured_at,
            total_bytes: measurement.total_bytes,
            total_files: measurement.total_files,
            places: measurement.places.into_iter().map(Into::into).collect(),
            other_folders: measurement.other_folders,
        }
    }
}

impl From<MediaStorage> for MediaStorageResponse {
    /// The wire form of the media storage.
    ///
    /// - `storage`: what the scans have left.
    fn from(storage: MediaStorage) -> Self {
        Self {
            measurement: storage.measurement.map(Into::into),
            failed_at: storage.failed_at,
        }
    }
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

impl TryFrom<UncoveredWeek> for UncoveredWeekResponse {
    type Error = DateTextError;

    /// The wire form of one week of the canteen coverage.
    ///
    /// - `week`: the week with its missing days.
    ///
    /// # Errors
    ///
    /// [`DateTextError::YearOutOfRange`], as for the post statistics.
    fn try_from(week: UncoveredWeek) -> Result<Self, Self::Error> {
        Ok(Self {
            week: CanteenWeekRef {
                iso_year: week.iso_year,
                iso_week: week.iso_week,
            },
            days: week
                .days
                .into_iter()
                .map(CalendarDate::new)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl TryFrom<CanteenCoverage> for CanteenCoverageResponse {
    type Error = DateTextError;

    /// The wire form of the canteen coverage.
    ///
    /// - `coverage`: the coverage.
    ///
    /// # Errors
    ///
    /// [`DateTextError::YearOutOfRange`], as for the post statistics.
    fn try_from(coverage: CanteenCoverage) -> Result<Self, Self::Error> {
        Ok(Self {
            first: CalendarDate::new(coverage.first)?,
            last: CalendarDate::new(coverage.last)?,
            weeks: coverage
                .weeks
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl From<RecordReads> for RecordReadsResponse {
    /// The wire form of one row of the most-read records.
    ///
    /// - `record`: the row.
    fn from(record: RecordReads) -> Self {
        Self {
            id: record.id,
            title: record.title,
            reads: record.reads,
        }
    }
}

impl From<MostRead> for MostReadResponse {
    /// The wire form of the most-read posts, or pages.
    ///
    /// - `records`: the two lists.
    fn from(records: MostRead) -> Self {
        Self {
            last_7_days: records.short.into_iter().map(Into::into).collect(),
            last_30_days: records.long.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<UserEdits> for UserEditsResponse {
    /// The wire form of one person's edits.
    ///
    /// - `person`: the person with the two numbers.
    fn from(person: UserEdits) -> Self {
        Self {
            id: person.id,
            name: person.name,
            active: person.active,
            last_90_days: person.long,
            last_30_days: person.short,
        }
    }
}

impl From<EditsPerUser> for EditsPerUserResponse {
    /// The wire form of the edits per user.
    ///
    /// - `edits`: the people with their edits.
    fn from(edits: EditsPerUser) -> Self {
        Self {
            rows: edits.rows.into_iter().map(Into::into).collect(),
            others: edits.others,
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
            canteen_coverage: None,
            post_statistics: None,
            most_read_posts: None,
            most_read_pages: None,
            edits_per_user: None,
            media_storage: None,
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
            canteen_coverage: None,
            post_statistics: Some(statistics.try_into().expect("the months")),
            most_read_posts: None,
            most_read_pages: None,
            edits_per_user: None,
            media_storage: Some(MediaStorage::default().into()),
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
                "media_storage": {"measurement": null, "failed_at": null},
            })
        );
    }

    #[test]
    fn the_canteen_coverage_has_the_documented_form() {
        let day = |year, month, day| NaiveDate::from_ymd_opt(year, month, day).expect("a day");
        let coverage = CanteenCoverage {
            first: day(2026, 12, 26),
            last: day(2027, 1, 8),
            weeks: vec![UncoveredWeek {
                iso_year: 2026,
                iso_week: 53,
                days: vec![day(2026, 12, 31), day(2027, 1, 1)],
            }],
        };
        let response = CanteenCoverageResponse::try_from(coverage).expect("the days");
        assert_eq!(
            serde_json::to_value(response).expect("json"),
            json!({
                "first": "2026-12-26",
                "last": "2027-01-08",
                "weeks": [{
                    "week": {"iso_year": 2026, "iso_week": 53},
                    "days": ["2026-12-31", "2027-01-01"],
                }],
            })
        );
    }

    #[test]
    fn a_covered_day_outside_the_wire_form_is_an_error() {
        let day = |year| NaiveDate::from_ymd_opt(year, 1, 1).expect("a day");
        let week = |year| UncoveredWeek {
            iso_year: year,
            iso_week: 1,
            days: vec![day(year)],
        };
        for coverage in [
            CanteenCoverage {
                first: day(9999),
                last: day(10_000),
                weeks: vec![],
            },
            CanteenCoverage {
                first: day(9999),
                last: day(9999),
                weeks: vec![week(10_000)],
            },
        ] {
            assert!(CanteenCoverageResponse::try_from(coverage).is_err());
        }
    }

    #[test]
    fn the_most_read_records_have_the_documented_form() {
        let record = |id, reads| RecordReads {
            id,
            title: "Nyílt nap".to_owned(),
            reads,
        };
        let records = MostRead {
            short: vec![record(7, 3)],
            long: vec![record(7, 40), record(9, 12)],
        };
        assert_eq!(
            serde_json::to_value(MostReadResponse::from(records)).expect("json"),
            json!({
                "last_7_days": [{"id": 7, "title": "Nyílt nap", "reads": 3}],
                "last_30_days": [
                    {"id": 7, "title": "Nyílt nap", "reads": 40},
                    {"id": 9, "title": "Nyílt nap", "reads": 12},
                ],
            })
        );
    }

    #[test]
    fn the_edits_per_user_have_the_documented_form() {
        let edits = EditsPerUser {
            rows: vec![UserEdits {
                id: 3,
                name: "Minta Mária".to_owned(),
                active: false,
                long: 12,
                short: 4,
            }],
            others: 2,
        };
        assert_eq!(
            serde_json::to_value(EditsPerUserResponse::from(edits)).expect("json"),
            json!({
                "rows": [{
                    "id": 3,
                    "name": "Minta Mária",
                    "active": false,
                    "last_90_days": 12,
                    "last_30_days": 4,
                }],
                "others": 2,
            })
        );
    }

    #[test]
    fn the_media_storage_has_the_documented_form() {
        let place = |kind, name: &str, bytes| PlaceFigures {
            kind,
            name: name.to_owned(),
            bytes,
            files: 2,
        };
        let day = |day| {
            Utc.with_ymd_and_hms(2026, 12, day, 2, 30, 0)
                .single()
                .expect("an instant")
        };
        let storage = MediaStorage::new(
            Some(day(24)),
            Some(day(25)),
            vec![
                place(PlaceKind::Trash, "", 9),
                place(PlaceKind::Root, "", 5),
                place(PlaceKind::Folder, "uploads", 700),
            ],
        );
        assert_eq!(
            serde_json::to_value(MediaStorageResponse::from(storage)).expect("json"),
            json!({
                "measurement": {
                    "measured_at": "2026-12-24T02:30:00Z",
                    "total_bytes": 714,
                    "total_files": 6,
                    "places": [
                        {"kind": "folder", "name": "uploads", "bytes": 700, "files": 2},
                        {"kind": "root", "name": "", "bytes": 5, "files": 2},
                        {"kind": "trash", "name": "", "bytes": 9, "files": 2},
                    ],
                    "other_folders": 0,
                },
                "failed_at": "2026-12-25T02:30:00Z",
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
