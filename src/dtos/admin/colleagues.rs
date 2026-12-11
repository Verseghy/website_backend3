//! Wire types of the colleagues, „munkatársak” (parity COL-01, COL-06).
//!
//! `GET /api/admin/colleagues` answers a `ListResponse<ColleagueResponse>`
//! (`super::list`), and `GET /api/admin/colleagues/{id}` one
//! [`ColleagueResponse`]. The writes, with the `version` that an edit
//! states (ADR 0064), come with the colleague forms.

use serde::Serialize;
use ts_rs::TS;

use crate::domain::colleagues;

/// The heading of the public „Munkatársak” page that a colleague is listed
/// under: `management` („Vezetőség”), `teachers` („Tanárok”), `lecturers`
/// („Óraadók”), `administration` („Nevelő, oktató munkát közvetlenül
/// segítők”) or `maintenance` („Karbantartók, portások, takarítók”).
// The doc comment above is exported into the TypeScript binding. The wire
// spells the category as a name, not as the stored code (ADR 0005: enums are
// strings on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum ColleagueCategory {
    /// The school's management, code 0.
    Management,
    /// The teachers, code 1.
    Teachers,
    /// The part-time teachers, code 2.
    Lecturers,
    /// The staff who support the teaching directly, code 3.
    Administration,
    /// Maintenance, porters and cleaners, code 4.
    Maintenance,
}

impl From<colleagues::ColleagueCategory> for ColleagueCategory {
    /// The wire's category of the domain's.
    ///
    /// - `category`: the stored category.
    fn from(category: colleagues::ColleagueCategory) -> Self {
        match category {
            colleagues::ColleagueCategory::Management => Self::Management,
            colleagues::ColleagueCategory::Teachers => Self::Teachers,
            colleagues::ColleagueCategory::Lecturers => Self::Lecturers,
            colleagues::ColleagueCategory::Administration => Self::Administration,
            colleagues::ColleagueCategory::Maintenance => Self::Maintenance,
        }
    }
}

/// A colleague as the admin reads it, in the „Munkatársak” list.
///
/// The list sorts on the fields of the same name: `name`, `jobs`, `image`,
/// `category` and `id`; it refuses a sort on any other field.
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out until a screen shows them: the history panel reads
// them from the revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ColleagueResponse {
    /// The colleague's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The colleague's name, as the editors wrote it, a `Dr. ` included.
    pub name: String,
    /// The colleague's jobs, free text whose line breaks the public page
    /// keeps, or `null` for none.
    pub jobs: Option<String>,
    /// The subjects the colleague teaches, free text, or `null` for none.
    pub subjects: Option<String>,
    /// The colleague's other roles at the school, free text, or `null` for
    /// none.
    pub roles: Option<String>,
    /// The colleague's awards, one per line, or `null` for none.
    pub awards: Option<String>,
    /// The address of the colleague's image on the admin's own host,
    /// `/storage/colleagues_images/<file name>`, or `null` for none.
    // Root-relative, never built from `media.public_base_url` (ADR 0015 §3):
    // the admin's CSP loads images from its own host only.
    pub image: Option<String>,
    /// The heading of the public page that the colleague is listed under.
    pub category: ColleagueCategory,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_goes_out_under_its_own_name() {
        let names: Vec<String> = colleagues::ColleagueCategory::ALL
            .into_iter()
            .map(|category| {
                serde_json::to_value(ColleagueCategory::from(category))
                    .expect("serialisable")
                    .as_str()
                    .expect("a string")
                    .to_owned()
            })
            .collect();
        assert_eq!(
            names,
            [
                "management",
                "teachers",
                "lecturers",
                "administration",
                "maintenance"
            ]
        );
    }
}
