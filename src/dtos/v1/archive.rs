//! The archive of the public read API (public-api.md §6.5, §7.6, §7.7;
//! parity POS-H03, PUB-06, PUB-07).
//!
//! - [`ArchiveMonth`] is one calendar month that has published posts, with
//!   their number, the item of `GET /api/v1/archive` (§7.6), whose answer is
//!   an array of them.
//! - [`MonthPath`] describes the two path parameters of
//!   `GET /api/v1/archive/{year}/{month}` (§7.7) for the document, and those
//!   of `GET /api/v1/events/{year}/{month}` (§7.10), which name a month the
//!   same way. The handlers read them as text and check them with
//!   `crate::domain::v1_params::year_month`, so that every refused value gets
//!   the same `400 invalid_date` (§2.5), whatever axum would make of it.
//!
//! The posts of one month are `super::posts::PostSummary`s, the item of every
//! post list, in a plain array: a month is not paged (§7.7).
//!
//! The doc comments of the types and fields are published as the schemas'
//! descriptions, for API users (docs/design/openapi-spike.md §3, rule 5);
//! notes for the Rust reader are `//` comments. No field is an `Option`, so
//! rule 1's `required = true` has nothing to mark.

use serde::Serialize;
use utoipa::{IntoParams, ToSchema};

use crate::domain::calendar_month::CalendarMonth;

/// One calendar month that has published posts, with their number.
// Fields in the order of public-api.md §6.5, which serde writes them in. The
// bounds are §2.5's, and a month without posts is not listed (§7.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct ArchiveMonth {
    /// The calendar year.
    #[schema(minimum = 1, maximum = 9999)]
    pub year: i32,
    /// The month of that year: 1 for January to 12 for December.
    #[schema(minimum = 1, maximum = 12)]
    pub month: u32,
    /// How many published posts have their date in this month, at least 1.
    #[schema(minimum = 1)]
    pub count: i64,
}

impl ArchiveMonth {
    /// The wire form of a month with the number of its posts.
    ///
    /// - `month`: the month of the posts' dates, in the school's calendar.
    /// - `count`: how many visible posts it has, as the database counted
    ///   them, which is at least 1 for a month that the query found.
    #[must_use]
    pub fn new(month: CalendarMonth, count: i64) -> Self {
        Self {
            year: month.year(),
            month: month.month(),
            count,
        }
    }
}

/// The path parameters of one calendar month (public-api.md §2.5, §7.7,
/// §7.10).
// For the document only: the handlers read both segments as text and check
// them with `v1_params::year_month`, so that a value that is no number, or
// one that the types below could not hold, is the same `400 invalid_date`
// (§2.5), never axum's own rejection. The types bound nothing the check does
// not: `minimum` and `maximum` are §2.5's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoParams)]
#[into_params(parameter_in = Path)]
pub struct MonthPath {
    /// The calendar year, 1 to 9999.
    #[param(minimum = 1, maximum = 9999)]
    pub year: u16,
    /// The month of that year: 1 for January to 12 for December.
    #[param(minimum = 1, maximum = 12)]
    pub month: u8,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;
    use utoipa::{IntoParams, PartialSchema};

    use super::*;
    use crate::domain::v1_params;

    /// The month `month` of `year`.
    fn month_of(year: i32, month: u32) -> CalendarMonth {
        CalendarMonth::new(year, month).expect("a month")
    }

    #[test]
    fn months_serialize_as_the_example_of_section_6_5() {
        let months = [
            ArchiveMonth::new(month_of(2026, 10), 12),
            ArchiveMonth::new(month_of(2026, 9), 9),
        ];
        // The exact bytes: the field order of §6.5, numbers and no padding.
        assert_eq!(
            serde_json::to_string(&months).expect("serializes"),
            r#"[{"year":2026,"month":10,"count":12},{"year":2026,"month":9,"count":9}]"#
        );
    }

    #[test]
    fn the_schema_requires_every_field_and_states_the_bounds() {
        let schema = serde_json::to_value(ArchiveMonth::schema()).expect("serializes");
        assert_eq!(schema["required"], json!(["year", "month", "count"]));
        for (field, minimum, maximum) in [
            ("year", json!(1), json!(9999)),
            ("month", json!(1), json!(12)),
            ("count", json!(1), json!(null)),
        ] {
            let field = &schema["properties"][field];
            assert_eq!(field["type"], "integer", "{field}");
            assert_eq!(field["minimum"], minimum, "{field}");
            assert_eq!(field["maximum"], maximum, "{field}");
        }
    }

    #[test]
    fn the_document_names_the_two_path_parameters_and_their_bounds() {
        let parameters = MonthPath::into_params(|| None);
        let parameters = serde_json::to_value(parameters).expect("serializes");
        for (index, name, maximum) in [(0, "year", 9999), (1, "month", 12)] {
            let parameter = &parameters[index];
            assert_eq!(parameter["name"], name);
            assert_eq!(parameter["in"], "path", "{name}");
            assert_eq!(parameter["required"], true, "{name}");
            assert_eq!(parameter["schema"]["minimum"], 1, "{name}");
            assert_eq!(parameter["schema"]["maximum"], maximum, "{name}");
        }
        assert_eq!(parameters.as_array().map(Vec::len), Some(2));
    }

    proptest! {
        #[test]
        fn a_listed_month_is_the_path_of_its_own_posts(
            year in 1_i32..=9999,
            month in 1_u32..=12,
            count in 1_i64..=i64::MAX,
        ) {
            // The page opens a month with the two numbers of its row.
            let asked = month_of(year, month);
            let listed = ArchiveMonth::new(asked, count);
            prop_assert_eq!((listed.year, listed.month, listed.count), (year, month, count));
            prop_assert_eq!(
                v1_params::year_month(&listed.year.to_string(), &listed.month.to_string()),
                Ok(asked)
            );
        }
    }
}
