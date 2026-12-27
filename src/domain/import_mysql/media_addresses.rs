//! V15, the addresses of the pictures and files of the imported rows
//! (docs/design/data-migration.md §10; public-api.md §2.3, §16.4): the
//! address that the public API makes of each stored value is the one that
//! backend2 made of the legacy row.
//!
//! V4 says that the import stored the legacy value, V7 that a file of that
//! name is there. Neither says what a visitor's browser is sent, and the
//! search engines, the service worker of the site and the links that people
//! kept all hold backend2's addresses. So V15 makes both addresses for every
//! real row, in each nightly rehearsal and in the cut-over window, and fails
//! the run where they differ. The smoke suite cannot: it sees the answers and
//! never the legacy rows.
//!
//! **The two sides share no code.**
//!
//! - [`served`] is the public API's: the one function that every handler uses
//!   ([`entity_media_url`], and [`gallery`] over it), with the folder of the
//!   file-owner registry, over the value read back from the target.
//! - [`legacy`] is backend2's rule, written out once more on purpose:
//!   `{base}/{disk}/{stored value}` without an encoding, the disks as words,
//!   and an object gallery in the order in which MySQL stores the keys of a
//!   JSON object. It calls nothing of the API or of the import, because an
//!   expectation that is computed with the code under test never fails. Do not
//!   replace it by a call.
//!
//! **Percent-encoding is no difference.** backend2 put the stored value into
//! the address as it is, and the public API encodes each segment (§2.3), so
//! for the hexadecimal names of the old admin the two are the same bytes. For
//! a name with a space or an accent they name the same file in two spellings,
//! and only the encoded one is an address at all.
//!
//! **What V15 does not say.** Both sides start with the same base, the
//! configured `media.public_base_url`: whether that is the right one is what the
//! smoke suite asks (`media_base_url`, cutover.md §5.2). A value that names no
//! file has no address in the public API and so fails here as well as in V7: the two
//! then name one row for one reason.
//!
//! A failure holds the table, the column and the first ids, never a value of a
//! row or an address: the legacy file names are not all random
//! (`domain::owned_files`). It fails either mode at the end of the run
//! ([`super::report::ReportParts::conclude`]).

use std::{collections::BTreeMap, fmt};

use percent_encoding::percent_decode_str;
use serde_json::Value;

use super::{
    authors::LegacyAuthor,
    colleagues::LegacyColleague,
    posts::LegacyPost,
    tables::{CheckOutcome, first_ids},
};
use crate::domain::{
    authors, base_url::BaseUrl, colleagues, owned_files::FileOwner, posts,
    public_media::entity_media_url, public_posts::gallery,
};

/// How many ids of differing rows the report shows for a column.
pub const SHOWN_IDS: usize = 10;

/// The value of one column by the id of its row: a text, or a gallery, or
/// `null`.
pub type Values = BTreeMap<i64, Value>;

/// A column whose value becomes the address of a file in a public answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AddressColumn {
    /// `authors.image`: `image` of an author, also of a post's.
    AuthorImage,
    /// `colleagues.image`: `image` of a colleague.
    ColleagueImage,
    /// `posts.index_image`: `indexImage` of a post.
    PostIndexImage,
    /// `posts.images`: `images` of a post, a gallery.
    PostImages,
}

impl AddressColumn {
    /// Every column, in the order of the file-owner registry, which a test
    /// holds this list to: a new column of that registry is an address too.
    pub const ALL: [Self; 4] = [
        Self::AuthorImage,
        Self::ColleagueImage,
        Self::PostIndexImage,
        Self::PostImages,
    ];

    /// The column's line in the file-owner registry: its table, its name and
    /// the folder that the public API makes the address with.
    #[must_use]
    pub const fn owner(self) -> FileOwner {
        match self {
            Self::AuthorImage => authors::IMAGE_OWNER,
            Self::ColleagueImage => colleagues::IMAGE_OWNER,
            Self::PostIndexImage => posts::INDEX_IMAGE_OWNER,
            Self::PostImages => posts::GALLERY_OWNER,
        }
    }

    /// The disk that backend2 put between the base and the stored value. The
    /// words of its three resolvers and not
    /// `media_rules::EntityImageFolder::disk`, which is what the API uses
    /// (the module documentation).
    const fn legacy_disk(self) -> &'static str {
        match self {
            Self::AuthorImage => "authors_images",
            Self::ColleagueImage => "colleagues_images",
            Self::PostIndexImage | Self::PostImages => "posts_images",
        }
    }
}

/// The addresses that backend2 made of a legacy value, in the order in which
/// it answered them: its own rule, written out (the module documentation).
///
/// - `base`: the address of the media server, backend2's `STORAGE_BASE_URL`.
/// - `column`: the column.
/// - `value`: the legacy value. A gallery is an array or an object of file
///   names, of which backend2 left out what is no text; an object goes by its
///   keys as MySQL stores them, the shorter first and those of one length by
///   their bytes, which is the numeric order of whole numbers.
fn legacy(base: &str, column: AddressColumn, value: &Value) -> Vec<String> {
    let files: Vec<&Value> = match value {
        Value::Array(entries) => entries.iter().collect(),
        Value::Object(entries) => {
            let mut entries: Vec<_> = entries.iter().collect();
            entries.sort_by_key(|(key, _)| (key.len(), key.as_bytes()));
            entries.into_iter().map(|(_, file)| file).collect()
        }
        value => vec![value],
    };
    files
        .into_iter()
        .filter_map(Value::as_str)
        .map(|file| format!("{base}/{}/{file}", column.legacy_disk()))
        .collect()
}

/// The addresses that the public API answers for a stored value, made by the
/// functions of its handlers.
///
/// - `base`: `media.public_base_url`.
/// - `column`: the column.
/// - `value`: the value as the target stores it.
fn served(base: &BaseUrl, column: AddressColumn, value: &Value) -> Vec<String> {
    if column == AddressColumn::PostImages {
        return gallery(base, value).urls;
    }
    value
        .as_str()
        .and_then(|stored| entity_media_url(base, column.owner().folder, stored).ok())
        .into_iter()
        .collect()
}

/// Whether `served` is the address `legacy`, or its percent-encoded spelling.
///
/// - `base`: the base of both. Only what follows it is decoded: an escape in the
///   base's own path is configured text, which stands in both addresses as it
///   is.
fn is_same(base: &str, served: &str, legacy: &str) -> bool {
    let (Some(served), Some(legacy)) = (served.strip_prefix(base), legacy.strip_prefix(base))
    else {
        return false;
    };
    served == legacy
        || percent_decode_str(served)
            .decode_utf8()
            .is_ok_and(|decoded| decoded == legacy)
}

/// The legacy values of every column, as the source session read them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacyValues(BTreeMap<AddressColumn, Values>);

impl LegacyValues {
    /// Takes the values out of the decoded rows.
    ///
    /// - `posts`: the rows of `posts_data`.
    /// - `authors`: those of `posts_authors`.
    /// - `colleagues`: those of `colleagues_data`.
    #[must_use]
    pub fn new<'a>(
        posts: impl Iterator<Item = &'a LegacyPost> + Clone,
        authors: &[LegacyAuthor],
        colleagues: &[LegacyColleague],
    ) -> Self {
        let text = |value: &Option<String>| Value::from(value.clone());
        Self(BTreeMap::from([
            (
                AddressColumn::AuthorImage,
                authors
                    .iter()
                    .map(|row| (row.id.get().into(), text(&row.image)))
                    .collect(),
            ),
            (
                AddressColumn::ColleagueImage,
                colleagues
                    .iter()
                    .map(|row| (row.id.get().into(), text(&row.image)))
                    .collect(),
            ),
            (
                AddressColumn::PostIndexImage,
                posts
                    .clone()
                    .map(|row| (row.id.get().into(), text(&row.index_image)))
                    .collect(),
            ),
            (
                AddressColumn::PostImages,
                posts
                    .map(|row| (row.id.get().into(), row.images.clone()))
                    .collect(),
            ),
        ]))
    }

    /// The legacy values of `column`.
    fn of(&self, column: AddressColumn) -> Option<&Values> {
        self.0.get(&column)
    }
}

/// V15 for one column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnAddresses {
    /// The column.
    pub column: AddressColumn,
    /// How many addresses backend2 made of the legacy values of the rows that
    /// the target holds, so that a reader sees that there was something to
    /// compare.
    pub addresses: usize,
    /// How many rows have other addresses in the public API, or none, or more.
    pub differing: usize,
    /// The first of their ids, at most [`SHOWN_IDS`].
    pub first: Vec<i64>,
}

impl ColumnAddresses {
    /// Compares the addresses of every stored value with those of its legacy
    /// row.
    ///
    /// - `base`: `media.public_base_url`.
    /// - `column`: the column.
    /// - `legacy_values`: what the source session read. A stored row without a
    ///   legacy one, such as the author that D2 adds, must have no address.
    ///   A legacy row that the target does not hold, because a dry run left it
    ///   out, has none to compare: V1 and V2 count the rows.
    /// - `stored`: the column read back from the target.
    #[must_use]
    pub fn compare(
        base: &BaseUrl,
        column: AddressColumn,
        legacy_values: &LegacyValues,
        stored: &Values,
    ) -> Self {
        let mut found = Self {
            column,
            addresses: 0,
            differing: 0,
            first: Vec::new(),
        };
        for (id, value) in stored {
            let expected = legacy_values
                .of(column)
                .and_then(|values| values.get(id))
                .map_or_else(Vec::new, |value| legacy(base.as_str(), column, value));
            let served = served(base, column, value);
            found.addresses += expected.len();
            let same = served.len() == expected.len()
                && served
                    .iter()
                    .zip(&expected)
                    .all(|(served, legacy)| is_same(base.as_str(), served, legacy));
            if !same {
                found.differing += 1;
                if found.first.len() < SHOWN_IDS {
                    found.first.push(*id);
                }
            }
        }
        found
    }
}

impl fmt::Display for ColumnAddresses {
    /// The line of a column with a difference: its table and name, the count
    /// and the first ids.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let FileOwner { entity, column, .. } = self.column.owner();
        write!(
            f,
            "{entity}: {column}: {} row{}: id {}",
            self.differing,
            if self.differing == 1 { "" } else { "s" },
            first_ids(&self.first),
        )?;
        match self.differing.saturating_sub(self.first.len()) {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// What V15 found: one result per column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaAddressesPart {
    columns: Vec<ColumnAddresses>,
}

impl MediaAddressesPart {
    /// The part of `columns`.
    ///
    /// - `columns`: what was compared, in any order.
    ///
    /// Returns `None` unless every column has exactly one result, so that a
    /// column that nobody looked at can never look like one without a
    /// difference.
    #[must_use]
    pub fn new(mut columns: Vec<ColumnAddresses>) -> Option<Self> {
        columns.sort_by_key(|result| result.column);
        columns
            .iter()
            .map(|result| result.column)
            .eq(AddressColumn::ALL)
            .then_some(Self { columns })
    }

    /// The result of every column, in the order of [`AddressColumn::ALL`].
    #[must_use]
    pub fn columns(&self) -> &[ColumnAddresses] {
        &self.columns
    }

    /// The columns with a difference.
    pub fn differing(&self) -> impl Iterator<Item = &ColumnAddresses> {
        self.columns.iter().filter(|result| result.differing > 0)
    }

    /// The outcome of V15 as a whole.
    #[must_use]
    pub fn outcome(&self) -> CheckOutcome {
        if self.differing().next().is_none() {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        }
    }
}

#[cfg(test)]
pub(super) mod testing {
    use super::{AddressColumn, ColumnAddresses, MediaAddressesPart};

    /// V15 with the rows `differing` of one column, or with none.
    pub(crate) fn part(differing: Option<(AddressColumn, &[i64])>) -> MediaAddressesPart {
        let columns = AddressColumn::ALL
            .map(|column| {
                let first = differing
                    .filter(|(of, _)| *of == column)
                    .map(|(_, ids)| ids.to_vec())
                    .unwrap_or_default();
                ColumnAddresses {
                    column,
                    addresses: 3,
                    differing: first.len(),
                    first,
                }
            })
            .to_vec();
        MediaAddressesPart::new(columns).expect("one result per column")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::{testing::part, *};
    use crate::domain::owned_files::FILE_OWNERS;

    /// A name as the old admin made them.
    const NAME: &str = "0123456789abcdef0123456789ABCDEF.JPG";

    fn base() -> BaseUrl {
        BaseUrl::parse("https://media.example.org/storage").expect("a base")
    }

    /// The comparison of one row, 5, whose legacy value is `source` (`None`
    /// for no such row) and whose stored one is `stored`.
    fn compared(column: AddressColumn, source: Option<Value>, stored: Value) -> ColumnAddresses {
        compared_below(&base(), column, source, stored)
    }

    /// [`compared`] with the addresses below `base`.
    fn compared_below(
        base: &BaseUrl,
        column: AddressColumn,
        source: Option<Value>,
        stored: Value,
    ) -> ColumnAddresses {
        let legacy_values = LegacyValues(BTreeMap::from([(
            column,
            source.into_iter().map(|value| (5, value)).collect(),
        )]));
        ColumnAddresses::compare(base, column, &legacy_values, &Values::from([(5, stored)]))
    }

    /// The registry decides which columns name files, so V15 forgets none.
    #[test]
    fn every_column_of_the_registry_is_compared() {
        assert_eq!(AddressColumn::ALL.map(AddressColumn::owner), FILE_OWNERS);
    }

    /// The addresses in full, as backend2 answered them and as public-api.md
    /// §2.3 writes them.
    #[test]
    fn both_rules_give_the_addresses_of_section_2_3() {
        let media = "https://media.example.org/storage";
        for (column, value, addresses) in [
            (
                AddressColumn::AuthorImage,
                json!(NAME),
                vec![format!("{media}/authors_images/{NAME}")],
            ),
            (
                AddressColumn::ColleagueImage,
                json!(NAME),
                vec![format!("{media}/colleagues_images/{NAME}")],
            ),
            (
                AddressColumn::PostIndexImage,
                json!(format!("index/{NAME}")),
                vec![format!("{media}/posts_images/index/{NAME}")],
            ),
            (
                AddressColumn::PostImages,
                json!([NAME, "b.pdf"]),
                vec![
                    format!("{media}/posts_images/{NAME}"),
                    format!("{media}/posts_images/b.pdf"),
                ],
            ),
        ] {
            assert_eq!(legacy(base().as_str(), column, &value), addresses);
            assert_eq!(served(&base(), column, &value), addresses);
        }
        for column in AddressColumn::ALL {
            let none = if column == AddressColumn::PostImages {
                json!([])
            } else {
                Value::Null
            };
            assert_eq!(legacy(base().as_str(), column, &none), [] as [String; 0]);
            assert_eq!(served(&base(), column, &none), [] as [String; 0]);
        }
    }

    /// backend2 served an object gallery in MySQL's own order of the keys.
    #[test]
    fn an_object_gallery_goes_by_the_length_and_then_the_bytes_of_its_keys() {
        let gallery = json!({ "191": "d.jpg", "10": "c.jpg", "2": "b.jpg", "0": "a.jpg" });
        assert_eq!(
            legacy("b", AddressColumn::PostImages, &gallery),
            ["a", "b", "c", "d"].map(|name| format!("b/posts_images/{name}.jpg"))
        );
        // Nothing else of a gallery was an address.
        assert_eq!(
            legacy(
                "b",
                AddressColumn::PostImages,
                &json!(["a.jpg", 1, null, {}])
            ),
            ["b/posts_images/a.jpg"]
        );
    }

    #[test]
    fn equal_values_pass_and_every_kind_of_difference_is_found() {
        use AddressColumn::{AuthorImage, PostImages, PostIndexImage};
        for (column, source, stored, addresses) in [
            (AuthorImage, Some(json!("a.jpg")), json!("a.jpg"), 1),
            (AuthorImage, Some(Value::Null), Value::Null, 0),
            // The author that D2 adds has no picture.
            (AuthorImage, None, Value::Null, 0),
            // Two spellings of one address.
            (
                AuthorImage,
                Some(json!("új kép.jpg")),
                json!("új kép.jpg"),
                1,
            ),
            (AuthorImage, Some(json!("50%20.jpg")), json!("50%20.jpg"), 1),
            (
                PostImages,
                Some(json!({ "10": "b.pdf", "2": "a.jpg" })),
                json!(["a.jpg", "b.pdf"]),
                2,
            ),
        ] {
            let found = compared(column, source.clone(), stored);
            assert_eq!(
                (found.addresses, found.differing),
                (addresses, 0),
                "{source:?}"
            );
            assert_eq!(found.first, [] as [i64; 0]);
        }
        for (column, source, stored) in [
            // Another file, another case, another folder, none, and one more.
            (AuthorImage, Some(json!("a.jpg")), json!("b.jpg")),
            (AuthorImage, Some(json!("a.JPG")), json!("a.jpg")),
            (PostIndexImage, Some(json!("index/a.jpg")), json!("a.jpg")),
            (AuthorImage, Some(json!("a.jpg")), Value::Null),
            (AuthorImage, Some(Value::Null), json!("a.jpg")),
            (AuthorImage, None, json!("a.jpg")),
            // A value that names no file has an address in backend2 alone.
            (AuthorImage, Some(json!("")), json!("")),
            (AuthorImage, Some(json!("../a.jpg")), json!("../a.jpg")),
            // The order of a gallery, and an entry less.
            (
                PostImages,
                Some(json!(["a.jpg", "b.jpg"])),
                json!(["b.jpg", "a.jpg"]),
            ),
            (
                PostImages,
                Some(json!({ "10": "b.jpg", "2": "a.jpg" })),
                json!(["b.jpg", "a.jpg"]),
            ),
            (
                PostImages,
                Some(json!(["a.jpg", "b.jpg"])),
                json!(["a.jpg"]),
            ),
            (PostImages, Some(json!(["a.jpg"])), json!({ "0": "a.jpg" })),
        ] {
            let found = compared(column, source.clone(), stored.clone());
            assert_eq!(
                (found.differing, found.first),
                (1, vec![5]),
                "{source:?} and {stored}"
            );
        }
    }

    /// A base may have an escape in its own path. Both sides hold it as it is
    /// configured, so it is neither a difference nor a way past one.
    #[test]
    fn an_encoded_path_of_the_base_is_no_difference() {
        let base = BaseUrl::parse("https://media.example.org/k%C3%A9pek").expect("a base");
        for column in AddressColumn::ALL {
            let value = |name: &str| match column {
                AddressColumn::PostImages => json!([name]),
                _ => json!(name),
            };
            for name in ["a.jpg", "új kép.jpg", "50%20.jpg"] {
                let same = compared_below(&base, column, Some(value(name)), value(name));
                assert_eq!((same.addresses, same.differing), (1, 0), "{name}");
                let other = compared_below(&base, column, Some(value(name)), value("b.jpg"));
                assert_eq!(other.differing, 1, "{name}");
            }
        }
    }

    #[test]
    fn a_part_needs_a_result_of_every_column() {
        let whole = part(None);
        assert_eq!(whole.outcome(), CheckOutcome::Passed);
        let mut columns = whole.columns().to_vec();
        columns.reverse();
        assert_eq!(MediaAddressesPart::new(columns.clone()), Some(whole));
        columns.pop();
        assert_eq!(MediaAddressesPart::new(columns.clone()), None);
        columns.push(columns[0].clone());
        assert_eq!(MediaAddressesPart::new(columns), None);
        let differing = part(Some((AddressColumn::PostImages, &[3])));
        assert_eq!(differing.outcome(), CheckOutcome::Failed);
        assert_eq!(differing.differing().count(), 1);
    }

    #[test]
    fn a_line_names_the_column_the_count_and_the_first_ids() {
        let differing = part(Some((AddressColumn::PostIndexImage, &[7])));
        let line = differing.differing().next().expect("one").to_string();
        assert_eq!(line, "posts: index_image: 1 row: id 7");
        let many: Values = (1..=12).map(|id| (id, json!("b.jpg"))).collect();
        let found = ColumnAddresses::compare(
            &base(),
            AddressColumn::ColleagueImage,
            &LegacyValues::default(),
            &many,
        );
        assert_eq!(
            found.to_string(),
            "colleagues: image: 12 rows: id 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 and 2 more"
        );
    }

    proptest! {
        /// A name of any form that names a file has backend2's address, but
        /// for the encoding, and the line of a difference shows no name.
        #[test]
        fn a_stored_name_keeps_its_address_and_another_never_does(
            name in "[a-zA-Z0-9 áűŐ()%#?_-]{1,20}\\.[a-zA-Z]{1,4}",
            other in "[a-z]{12}\\.jpg",
        ) {
            for column in AddressColumn::ALL {
                let value = |name: &str| {
                    if column == AddressColumn::PostImages { json!([name]) } else { json!(name) }
                };
                let same = compared(column, Some(value(&name)), value(&name));
                prop_assert_eq!((same.addresses, same.differing), (1, 0), "{}", name);
                let differing = compared(column, Some(value(&name)), value(&other));
                prop_assert_eq!(differing.differing, 1);
                prop_assert!(!differing.to_string().contains(&other));
            }
        }

        /// Any legacy value is read without a panic.
        #[test]
        fn any_value_is_compared_without_a_panic(source in "\\PC{0,40}", stored in "\\PC{0,40}") {
            for column in AddressColumn::ALL {
                let _ = compared(column, Some(json!(&source)), json!(&stored));
                let _ = compared(column, Some(json!([&source])), json!([&stored]));
            }
        }
    }
}
