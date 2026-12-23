//! The pure part of the colleagues step (docs/design/data-migration.md
//! §6.5): from a row of the legacy `colleagues_data` to a row of
//! `colleagues`.
//!
//! Every value is copied verbatim (§5.3), and the step adds `snapshot_at` as
//! `created_at` and `updated_at`, because `colleagues_data` has no timestamps
//! (§5.2):
//!
//! - the name with a leading `Dr. `, which only the orders leave out (ADR
//!   0020 §4; [`crate::domain::colleagues::NAME_ORDER_PREFIX`]);
//! - the four free texts `jobs`, `subjects`, `roles` and `awards`, with their
//!   line breaks, which the public page keeps and on which it splits the
//!   awards (parity COL-04). NULL stays NULL, and nothing is trimmed. One
//!   value changes: a text that is empty or only white space becomes NULL,
//!   the one form of "no text" that a save stores (parity SHR-09), as the
//!   authors' (§6.4) and the posts' (§6.1) descriptions do; the maintainer
//!   confirmed that reading for the posts (research: DECISIONS R52 (D230)).
//!   Otherwise the first save in the admin would turn such a text into NULL,
//!   and its revision would show a change that nobody made. No legacy text
//!   is empty (research: SYNTHESIS §4.3.5);
//! - the image, the bare file name in `colleagues_images/` as stored, its
//!   case included. Whether its file exists is V7 (§10), which the table
//!   writer checks for every column of the file-owner registry
//!   (`super::files`), so this module has no rule for it;
//! - the category, as its code 0 to 4 (§5.3, "Codes").
//!
//! The row still has to meet the rules of a colleague save
//! ([`ColleagueInput::check`](crate::domain::colleagues::ColleagueInput::check)),
//! with the two differences that the specification makes for an imported
//! row: nothing is trimmed, and a text over its length limit is imported and
//! reported, not refused (§4.3, §5.3: `Exemption::LengthLimit`). The next save
//! in the admin asks for a shorter one. Three legacy values have no target
//! form, so the row is refused ([`LegacyColleague::import`]), which `apply`
//! stops at and a dry run collects (§4.2, ADR 0047 §2):
//!
//! - a NULL name or category: both legacy columns admit NULL, both target
//!   columns are `NOT NULL` (no legacy row has either: §6.5; research:
//!   SYNTHESIS §4.3.5, §5.4.2);
//! - a name that is empty or only white space, which the field rule of every
//!   save refuses;
//! - a category code outside 0 to 4, which the table's CHECK
//!   [`CATEGORY_CHECK`] refuses. The step names that CHECK itself, because no
//!   revision snapshot can hold such a category
//!   ([`ColleagueRevision::category`]), so the row never reaches the
//!   database.

use std::num::NonZeroU32;

use chrono::{DateTime, Utc};

use super::{
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail},
    tables::{ExemptedRow, TargetRule},
};
use crate::domain::{
    colleagues::{
        AWARDS_FIELD, CATEGORY_FIELD, ColleagueCategory, ColleagueRevision, JOBS_FIELD, NAME_FIELD,
        NAME_MAX_CHARS, ROLES_FIELD, SUBJECTS_FIELD, TEXT_MAX_CHARS,
    },
    input,
};

/// The legacy table of the colleagues.
pub const LEGACY_TABLE: &str = "colleagues_data";

/// The name of the `colleagues` table's CHECK that keeps the category to the
/// codes 0 to 4 (migration `m20261211_010000_colleagues`), which a refusal of
/// an unknown code names. `tests/tasks/import_colleagues.rs` checks that the
/// database names the same.
pub const CATEGORY_CHECK: &str = "colleagues_category_known";

/// How V4 compares `colleagues` ([`LegacyColleague::expected_cells`]). The rows
/// are listed in the report: the public page of the colleagues shows every
/// one, with all of its fields.
pub const DIGESTS: DigestedTable = DigestedTable {
    table: "colleagues",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::source(NAME_FIELD),
        DigestColumn::transform(JOBS_FIELD),
        DigestColumn::transform(SUBJECTS_FIELD),
        DigestColumn::transform(ROLES_FIELD),
        DigestColumn::transform(AWARDS_FIELD),
        DigestColumn::source("image"),
        DigestColumn::source(CATEGORY_FIELD),
        DigestColumn::transform("created_at"),
        DigestColumn::transform("updated_at"),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// A row of the legacy `colleagues_data`, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyColleague {
    /// The colleague's id, which it keeps.
    pub id: NonZeroU32,
    /// The name; the legacy column admits NULL.
    pub name: Option<String>,
    /// The jobs, „Beosztás”.
    pub jobs: Option<String>,
    /// The subjects the colleague teaches.
    pub subjects: Option<String>,
    /// The colleague's other roles at the school.
    pub roles: Option<String>,
    /// The awards, one per line.
    pub awards: Option<String>,
    /// The bare file name of the photo in `colleagues_images/`.
    pub image: Option<String>,
    /// The code of the public page's heading, from the `smallint unsigned`
    /// column, which admits NULL.
    pub category: Option<u16>,
}

impl LegacyColleague {
    /// Checks the colleague against the rules of a colleague save, as the
    /// module documentation says, and returns its imported state, which the
    /// row and its `import` revision hold (data-migration.md §5.4), with the
    /// rules it is exempted from.
    ///
    /// The fields are checked in the order of a save
    /// ([`ColleagueInput::check`](crate::domain::colleagues::ColleagueInput::check)):
    /// the name, the jobs, the subjects, the roles, the category, then the
    /// awards; the exemptions are listed in the same order.
    ///
    /// # Errors
    ///
    /// The [`TargetRule`] of the first field that breaks a rule the import
    /// keeps: [`TargetRule::NotNull`] for a NULL name, a
    /// [`TargetRule::Field`] for a name that is empty or only white space,
    /// then the rule of [`legacy_category`].
    pub fn import(&self) -> Result<(ColleagueRevision, Vec<ExemptedRow>), TargetRule> {
        let name = TargetRule::not_null(NAME_FIELD, self.name.as_deref())?;
        // No limits here: the lengths are only reported.
        input::required_text(NAME_FIELD, name, usize::MAX).map_err(TargetRule::Field)?;
        // A free text can break no other rule once decoded (U+0000 stops the
        // run, §5.3), but it goes through the rule of a save all the same, so
        // that a rule that a save gains is kept here too.
        for (field, text) in [
            (JOBS_FIELD, &self.jobs),
            (SUBJECTS_FIELD, &self.subjects),
            (ROLES_FIELD, &self.roles),
        ] {
            input::optional_text(field, text.as_deref(), usize::MAX).map_err(TargetRule::Field)?;
        }
        let category = legacy_category(self.category)?;
        input::optional_text(AWARDS_FIELD, self.awards.as_deref(), usize::MAX)
            .map_err(TargetRule::Field)?;

        let [jobs, subjects, roles, awards] =
            [&self.jobs, &self.subjects, &self.roles, &self.awards]
                .map(|text| imported_text(text.as_deref()));
        let name_over = ExemptedRow::over_length(self.id, NAME_FIELD, name, NAME_MAX_CHARS);
        let texts_over = [
            (JOBS_FIELD, &jobs),
            (SUBJECTS_FIELD, &subjects),
            (ROLES_FIELD, &roles),
            (AWARDS_FIELD, &awards),
        ]
        .into_iter()
        .filter_map(|(field, text)| {
            ExemptedRow::over_length(self.id, field, text.as_deref()?, TEXT_MAX_CHARS)
        });
        let exempted = name_over.into_iter().chain(texts_over).collect();
        let imported = ColleagueRevision {
            name: name.to_owned(),
            jobs,
            subjects,
            roles,
            category,
            awards,
            image: self.image.clone(),
        };
        Ok((imported, exempted))
    }

    /// What V4 expects the colleague's row to hold, in the order of
    /// [`DIGESTS`].
    ///
    /// - `imported`: what [`Self::import`] made of the row.
    /// - `snapshot_at`: the run's argument, which stands for the timestamps
    ///   that the legacy table does not have.
    #[must_use]
    pub fn expected_cells(
        &self,
        imported: &ColleagueRevision,
        snapshot_at: DateTime<Utc>,
    ) -> Vec<ExpectedCell> {
        let text = |text: &Option<String>| DigestValue::optional_text(text.as_deref()).into();
        let mut cells = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            text(&self.name),
            text(&imported.jobs),
            text(&imported.subjects),
            text(&imported.roles),
            text(&imported.awards),
            text(&self.image),
            DigestValue::optional_integer(self.category.map(i64::from)).into(),
            ExpectedCell::snapshot_at(snapshot_at),
            ExpectedCell::snapshot_at(snapshot_at),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }
}

/// The imported form of a legacy free text: the text as stored, or `None`
/// for NULL and for a text that is empty or only white space, which a save
/// stores as NULL too (parity SHR-09; the module documentation says why).
///
/// - `text`: the legacy `jobs`, `subjects`, `roles` or `awards`.
fn imported_text(text: Option<&str>) -> Option<String> {
    text.filter(|text| !input::trim(text).is_empty())
        .map(ToOwned::to_owned)
}

/// The category of a legacy code (data-migration.md §5.3, "Codes": copied as
/// `smallint`, 0 to 4).
///
/// - `code`: the legacy `category`, `None` for NULL.
///
/// # Errors
///
/// [`TargetRule::NotNull`] on `category` for NULL, and [`TargetRule::Check`]
/// on [`CATEGORY_CHECK`] for any code but 0 to 4, which the table's CHECK
/// would refuse.
pub fn legacy_category(code: Option<u16>) -> Result<ColleagueCategory, TargetRule> {
    let code = TargetRule::not_null(CATEGORY_FIELD, code)?;
    i16::try_from(code)
        .ok()
        .and_then(ColleagueCategory::from_code)
        .ok_or_else(|| TargetRule::Check {
            constraint: CATEGORY_CHECK.to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        colleagues::{ColleagueInput, NAME_ORDER_PREFIX},
        import_mysql::{digests::testing::row_by_column, tables::Exemption, values::RowKey},
        input::{FieldError, FieldRule, trim},
    };

    /// A colleague with the id 9, the name `name`, no free text and no image,
    /// listed under the teachers.
    fn colleague(name: Option<&str>) -> LegacyColleague {
        LegacyColleague {
            id: NonZeroU32::new(9).expect("an id"),
            name: name.map(ToOwned::to_owned),
            jobs: None,
            subjects: None,
            roles: None,
            awards: None,
            image: None,
            category: Some(1),
        }
    }

    /// The imported state of `legacy`, which must have no exemption.
    fn imported(legacy: &LegacyColleague) -> ColleagueRevision {
        let (imported, exempted) = legacy.import().expect("imported");
        assert_eq!(exempted, Vec::new());
        imported
    }

    #[test]
    fn a_doctor_keeps_the_prefix_and_every_text_stays_as_stored() {
        // The name with its `Dr. `, which only the orders leave out; texts
        // with their line breaks, inner and outer white space and an
        // entity-like sequence, none decoded; an image name in upper case.
        let legacy = LegacyColleague {
            jobs: Some(" igazgatóhelyettes,\r\nosztályfőnök ".to_owned()),
            subjects: Some("matematika, fizika".to_owned()),
            roles: Some("DÖK-segítő &amp; mentor".to_owned()),
            awards: Some("Pro Schola (2019)\nKiváló tanár (2023)\n".to_owned()),
            image: Some("0123456789ABCDEFabcdef0123456789.JPG".to_owned()),
            category: Some(0),
            ..colleague(Some("Dr. Kovács  Anna "))
        };
        assert!(
            legacy
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with(NAME_ORDER_PREFIX))
        );
        assert_eq!(
            imported(&legacy),
            ColleagueRevision {
                name: "Dr. Kovács  Anna ".to_owned(),
                jobs: Some(" igazgatóhelyettes,\r\nosztályfőnök ".to_owned()),
                subjects: Some("matematika, fizika".to_owned()),
                roles: Some("DÖK-segítő &amp; mentor".to_owned()),
                category: ColleagueCategory::Management,
                awards: Some("Pro Schola (2019)\nKiváló tanár (2023)\n".to_owned()),
                image: Some("0123456789ABCDEFabcdef0123456789.JPG".to_owned()),
            }
        );
    }

    #[test]
    fn null_stays_null_and_a_blank_text_becomes_null() {
        let none = imported(&colleague(Some("Próba Péter")));
        assert_eq!(
            (
                none.jobs,
                none.subjects,
                none.roles,
                none.awards,
                none.image
            ),
            (None, None, None, None, None)
        );
        // A free text that is empty or only white space, the no-break space
        // that a save trims included, becomes NULL, as a save stores it
        // (SHR-09). The image stays as it is: an empty one names no file,
        // which V7 reports.
        let blank = LegacyColleague {
            jobs: Some(String::new()),
            subjects: Some(" ".to_owned()),
            roles: Some("\r\n".to_owned()),
            awards: Some("\u{a0}".to_owned()),
            image: Some(String::new()),
            ..colleague(Some("Próba Péter"))
        };
        assert_eq!(
            imported(&blank),
            ColleagueRevision {
                name: "Próba Péter".to_owned(),
                jobs: None,
                subjects: None,
                roles: None,
                category: ColleagueCategory::Teachers,
                awards: None,
                image: Some(String::new()),
            }
        );
        // A blank text over the length limit is still blank: no exemption.
        let long_blank = LegacyColleague {
            awards: Some(" ".repeat(TEXT_MAX_CHARS + 1)),
            ..colleague(Some("Próba Péter"))
        };
        assert_eq!(imported(&long_blank).awards, None);
    }

    #[test]
    fn every_code_from_0_to_4_is_its_category() {
        for category in ColleagueCategory::ALL {
            let code = u16::try_from(category.code()).expect("a code");
            let legacy = LegacyColleague {
                category: Some(code),
                ..colleague(Some("Próba Péter"))
            };
            assert_eq!(imported(&legacy).category, category, "{code}");
        }
    }

    #[test]
    fn a_null_or_unknown_category_is_refused() {
        assert_eq!(
            legacy_category(None),
            Err(TargetRule::NotNull {
                column: "category".to_owned()
            })
        );
        let check = Err(TargetRule::Check {
            constraint: "colleagues_category_known".to_owned(),
        });
        // 5 was merged into 4 by a legacy migration; 32,768 and up fit no
        // `smallint`.
        for code in [5, 6, 255, 32_767, 32_768, u16::MAX] {
            assert_eq!(legacy_category(Some(code)), check, "{code}");
        }
        assert_eq!(
            check.clone().expect_err("refused").to_string(),
            "CHECK colleagues_category_known"
        );
    }

    #[test]
    fn a_null_or_blank_name_is_refused_before_the_category() {
        let unknown = |name| LegacyColleague {
            category: None,
            ..colleague(name)
        };
        assert_eq!(
            unknown(None).import(),
            Err(TargetRule::NotNull {
                column: "name".to_owned()
            })
        );
        for name in ["", " \u{a0}\n"] {
            assert_eq!(
                unknown(Some(name)).import(),
                Err(TargetRule::Field(FieldError::new(
                    "name",
                    FieldRule::Required
                ))),
                "{name:?}"
            );
        }
        assert_eq!(
            unknown(Some("Próba Péter")).import(),
            Err(TargetRule::NotNull {
                column: "category".to_owned()
            })
        );
    }

    #[test]
    fn texts_over_their_limits_are_exempted_in_the_order_of_a_save() {
        let exempted = |field, chars, max| ExemptedRow {
            key: RowKey::id(9),
            field,
            exemption: Exemption::LengthLimit { chars, max },
        };
        // At the limits, once trimmed as a save counts: nothing.
        let (name, text) = ("Ő".repeat(255), "ű".repeat(2048));
        let at_limits = LegacyColleague {
            jobs: Some(format!(" {text} ")),
            subjects: Some(text.clone()),
            roles: Some(text.clone()),
            awards: Some(text.clone()),
            ..colleague(Some(&format!("{name}\n")))
        };
        assert_eq!(at_limits.import().map(|(_, exempted)| exempted), Ok(vec![]));
        let over = LegacyColleague {
            jobs: Some(format!("{text}a")),
            subjects: None,
            roles: Some(format!("{text}ab")),
            awards: Some(format!("{text}abc")),
            ..colleague(Some(&format!("{name}x")))
        };
        let (imported, list) = over.import().expect("imported");
        assert_eq!(
            list,
            [
                exempted("name", 256, 255),
                exempted("jobs", 2049, 2048),
                exempted("roles", 2050, 2048),
                exempted("awards", 2051, 2048),
            ]
        );
        // Imported whole, never truncated.
        assert_eq!(imported.name, format!("{name}x"));
        assert_eq!(imported.awards, Some(format!("{text}abc")));
    }

    /// What a save stores of a free text: the text trimmed, or `None` for none
    /// (SHR-09).
    fn stored(text: Option<&str>) -> Option<&str> {
        text.map(trim).filter(|text| !text.is_empty())
    }

    /// What the import stores of a legacy free text: the text untrimmed, or
    /// `None` for NULL and for a text that a save would store as NULL.
    fn kept(text: Option<&str>) -> Option<&str> {
        text.filter(|text| !trim(text).is_empty())
    }

    /// Any category code, the five known ones more often than chance.
    fn any_code() -> impl Strategy<Value = Option<u16>> {
        prop_oneof![
            3 => (0_u16..=4).prop_map(Some),
            1 => any::<u16>().prop_map(Some),
            1 => Just(None),
        ]
    }

    /// A free text, `None` included: short or around the limit, blank or
    /// with line breaks.
    fn any_text() -> impl Strategy<Value = Option<String>> {
        proptest::option::of("[ \\n]{0,3}|[ a-zőű\\n]{0,8}|[a-zőű]{2040,2050}")
    }

    proptest! {
        /// Every code is its category or the CHECK's refusal, never another
        /// category. The codes up to 8 come up in most cases, so that every
        /// known code and those just above 4 are tried on every run.
        #[test]
        fn a_code_is_its_category_or_refused(
            code in prop_oneof![3 => 0_u16..=8, 1 => any::<u16>()],
        ) {
            match legacy_category(Some(code)) {
                Ok(category) => prop_assert_eq!(i32::from(category.code()), i32::from(code)),
                Err(rule) => {
                    prop_assert!(code > 4);
                    prop_assert_eq!(rule.to_string(), "CHECK colleagues_category_known");
                }
            }
        }

        /// The import refuses what a save refuses, but for the length of an
        /// exempted text; what it stores is the legacy row byte for byte,
        /// but for a blank free text, which becomes NULL; and, trimmed as a
        /// save trims, it is what a save would store.
        #[test]
        fn the_import_keeps_the_rules_of_a_colleague_save(
            name in proptest::option::of("[ a-zőű]{0,3}|[a-zőű]{250,260}"),
            jobs in any_text(),
            subjects in any_text(),
            roles in any_text(),
            awards in any_text(),
            image in proptest::option::of("[0-9a-fA-F]{1,8}\\.(jpg|JPG)"),
            code in any_code(),
        ) {
            let legacy = LegacyColleague {
                id: NonZeroU32::new(9).expect("an id"),
                name: name.clone(),
                jobs: jobs.clone(),
                subjects: subjects.clone(),
                roles: roles.clone(),
                awards: awards.clone(),
                image: image.clone(),
                category: code,
            };
            let category = code.and_then(|code| ColleagueCategory::from_code(i16::try_from(code).ok()?));
            let saved = ColleagueInput::check(
                name.as_deref().unwrap_or_default(),
                jobs.as_deref(),
                subjects.as_deref(),
                roles.as_deref(),
                category,
                awards.as_deref(),
            );
            match legacy.import() {
                Ok((imported, exempted)) => {
                    prop_assert_eq!(Some(&imported.name), name.as_ref());
                    prop_assert_eq!(imported.jobs.as_deref(), kept(jobs.as_deref()));
                    prop_assert_eq!(imported.subjects.as_deref(), kept(subjects.as_deref()));
                    prop_assert_eq!(imported.roles.as_deref(), kept(roles.as_deref()));
                    prop_assert_eq!(imported.awards.as_deref(), kept(awards.as_deref()));
                    prop_assert_eq!(&imported.image, &image);
                    prop_assert_eq!(Some(imported.category), category);
                    match exempted.first() {
                        None => {
                            let saved = saved.expect("a save accepts it too");
                            prop_assert_eq!(trim(&imported.name), saved.name());
                            prop_assert_eq!(stored(imported.jobs.as_deref()), saved.jobs());
                            prop_assert_eq!(stored(imported.subjects.as_deref()), saved.subjects());
                            prop_assert_eq!(stored(imported.roles.as_deref()), saved.roles());
                            prop_assert_eq!(stored(imported.awards.as_deref()), saved.awards());
                            prop_assert_eq!(imported.category, saved.category());
                        }
                        Some(first) => prop_assert_eq!(
                            saved.map_err(|error| error.field),
                            Err(first.field)
                        ),
                    }
                }
                Err(TargetRule::Field(refused)) => prop_assert_eq!(saved, Err(refused)),
                // A save has no NULL name: the request's `""` is refused as
                // a missing one.
                Err(TargetRule::NotNull { column }) if column == "name" => {
                    prop_assert!(name.is_none());
                    prop_assert_eq!(saved, Err(FieldError::new("name", FieldRule::Required)));
                }
                // The category: a save refuses its absence, wherever the
                // texts before it stand.
                Err(rule) => {
                    prop_assert!(category.is_none(), "{rule}");
                    prop_assert!(name.as_deref().is_some_and(|name| !trim(name).is_empty()));
                    prop_assert!(saved.is_err());
                }
            }
        }
    }

    #[test]
    fn v4_expects_each_text_of_a_colleague_in_its_own_column() {
        let at = "2026-10-23T17:01:02Z".parse().expect("an instant");
        let legacy = LegacyColleague {
            jobs: Some("osztályfőnök\r\n".to_owned()),
            subjects: Some(" ".to_owned()),
            roles: Some("mentor".to_owned()),
            awards: Some("Pro Schola (2019)".to_owned()),
            image: Some("0F1e.JPG".to_owned()),
            category: Some(4),
            ..colleague(Some("Dr. Próba  Anna "))
        };
        assert_eq!(
            row_by_column(&DIGESTS, legacy.expected_cells(&imported(&legacy), at)),
            [
                ("id", DigestValue::Integer(9).into()),
                ("name", DigestValue::text("Dr. Próba  Anna ").into()),
                ("jobs", DigestValue::text("osztályfőnök\r\n").into()),
                // A blank text is stored as NULL.
                ("subjects", DigestValue::Null.into()),
                ("roles", DigestValue::text("mentor").into()),
                ("awards", DigestValue::text("Pro Schola (2019)").into()),
                ("image", DigestValue::text("0F1e.JPG").into()),
                ("category", DigestValue::Integer(4).into()),
                ("created_at", ExpectedCell::snapshot_at(at)),
                ("updated_at", ExpectedCell::snapshot_at(at)),
            ]
        );
    }

    proptest! {
        // Every colleague that the import takes is expected with the stored
        // name, image and category code and the texts of the revision.
        #[test]
        fn v4_expects_what_the_revision_of_a_colleague_records(
            name in "[^ ].{0,20}",
            texts in proptest::array::uniform4(proptest::option::of(any::<String>())),
            image in proptest::option::of(any::<String>()),
            category in 0_u16..5,
        ) {
            let [jobs, subjects, roles, awards] = texts;
            let legacy = LegacyColleague {
                jobs, subjects, roles, awards,
                image,
                category: Some(category),
                ..colleague(Some(&name))
            };
            let Ok((imported, _)) = legacy.import() else {
                return Err(TestCaseError::reject("a refused name"));
            };
            let row = row_by_column(
                &DIGESTS,
                legacy.expected_cells(&imported, DateTime::default()),
            );
            let texts = [
                Some(&name),
                imported.jobs.as_ref(),
                imported.subjects.as_ref(),
                imported.roles.as_ref(),
                imported.awards.as_ref(),
                legacy.image.as_ref(),
            ];
            for ((_, cell), text) in row[1..].iter().zip(texts) {
                let text = text.map(String::as_str);
                prop_assert_eq!(cell, &DigestValue::optional_text(text).into());
            }
            prop_assert_eq!(&row[7].1, &DigestValue::Integer(category.into()).into());
        }
    }
}
