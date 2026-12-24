//! D2 and D3, what a published post of the legacy data may lack and one of
//! backend3 may not (docs/design/data-migration.md §8.1): an author (parity
//! POS-H12) and an index image (parity POS-H13), as rules of the generic
//! defect detector ([`super::defects`], ADR 0017 §3, ADR 0047).
//!
//! The target's CHECKs `posts_published_has_author` and
//! [`INDEX_IMAGE_CHECK`] refuse such a post, but they only say that a row
//! breaks them. These rules find the posts first, so each one is a defect
//! with an entry, a line on the editors' sign-off sheet and one message that
//! says what to do. Neither rule finds a draft: a draft may lack both, and is
//! imported as it is.
//!
//! - **D2, no author** ([`MissingAuthors`]). The post's `[[post_author]]`
//!   entry gives it an author: the id of an existing one, or `"generic"`, the
//!   author called [`GENERIC_AUTHOR_NAME`](super::authors::GENERIC_AUTHOR_NAME).
//!   The generic author is also the default that a dry run proposes for a
//!   post without an entry; `apply` stops at such a post.
//! - **D3, no index image** ([`MissingIndexImages`]). The import cannot
//!   choose a picture, so the editors set one in the current admin before the
//!   final dump, and the post's `[[post_index_image]]` entry only pins the
//!   one that they set. Once the source has it, the rule no longer finds the
//!   post, the entry holds and there is nothing to apply. Until then, `apply`
//!   stops at the post. There is no default, so a dry run keeps the source
//!   value, NULL, which the target does not take: it leaves the row out, as
//!   §4.2 has it for every row that a target rule refuses
//!   ([`TargetRule::OpenDefect`]). The Defects part has the problem, and the
//!   Tables part accounts for the row without counting a second one.
//!
//! **An index image is missing only when it is NULL**, which is what the
//! CHECK reads. An empty string or another value that names no file is V7's,
//! which reports the file that is not there (§10).
//!
//! **D2 is decided before `authors` is written**, although it is about the
//! posts: the generic author may have to be added, and `posts` refers to it.
//! So the task runs the rule first ([`ChosenAuthors`]), the authors step adds
//! the author if a post needs it, and what that step wrote
//! ([`ImportedAuthors`]) turns every choice into an id ([`PostAuthors`]),
//! which the posts step gives to `LegacyPost::import`. An entry that names an
//! author who is not in the source, or whose row a dry run left out, refuses
//! its post ([`TargetRule::SetAuthor`]), because the foreign key would say
//! neither which entry is wrong nor what to write.
//!
//! The rules read only a post's id, its state and the two values
//! ([`PostNeeds`]), never a title, so nothing else can reach the report. A
//! value that no entry can name, the author 0 or a path of another form than
//! [`IndexImage`]'s, reaches it only as a SHA-256 ([`Value::digest_of`]).

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use super::{
    authors::ImportedAuthors,
    defects::{
        Decisions, DefectId, DefectRule, IndexImage, Instance, Proposal, PublicPath, SignedEntry,
        Subject, Value, Word,
    },
    posts::LegacyPost,
    resolutions::{AuthorChoice, PostAuthor, PostIndexImage},
    tables::TargetRule,
};

/// The CHECK of `posts` that takes no published post without an index image
/// (ADR 0009), which a dry run names for a post that D3 leaves open.
pub const INDEX_IMAGE_CHECK: &str = "posts_published_has_index_image";

/// What D2 and D3 read of a legacy post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostNeeds {
    /// The post's id (`posts_data.id`).
    pub id: NonZeroU32,
    /// Whether the post is published.
    pub published: bool,
    /// Its author as a precondition compares it: [`Value::Null`], the id, or
    /// the digest of a number that is no legacy id, such as 0
    /// ([`Value::digest_of`]).
    pub author: Value,
    /// Its index image as a precondition compares it: [`Value::Null`], the
    /// path, or the digest of a text that is no index image path.
    pub index_image: Value,
}

impl From<&LegacyPost> for PostNeeds {
    /// The values of `post` that D2 and D3 read.
    fn from(post: &LegacyPost) -> Self {
        let author = |number: i64| {
            u32::try_from(number)
                .ok()
                .and_then(NonZeroU32::new)
                .map_or_else(|| Value::digest_of(&number.to_string()), Value::Id)
        };
        let index_image = |path: &str| {
            IndexImage::new(path).map_or_else(|| Value::digest_of(path), Value::IndexImage)
        };
        Self {
            id: post.id,
            published: post.published,
            author: post.author_id.map_or(Value::Null, author),
            index_image: post.index_image.as_deref().map_or(Value::Null, index_image),
        }
    }
}

/// The post that `subject` names in `rows`, if any.
fn find<'a>(rows: &'a [PostNeeds], subject: &Subject) -> Option<&'a PostNeeds> {
    let Subject::Post(id) = subject else {
        return None;
    };
    rows.iter().find(|row| row.id == *id)
}

/// A choice of D2 as the report and the sign-off sheet show it: the author's
/// id, or the word for the generic author.
const fn proposal(choice: AuthorChoice) -> Proposal<AuthorChoice> {
    Proposal {
        resolution: choice,
        shown: match choice {
            AuthorChoice::Generic => Value::Choice(Word::Generic),
            AuthorChoice::Author(id) => Value::Id(id),
        },
    }
}

/// The D2 rule (data-migration.md §8.1, parity POS-H12): a published post
/// whose `author_id` is NULL. Its default is the generic author.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingAuthors;

impl DefectRule for MissingAuthors {
    type Row = PostNeeds;
    type Entry = PostAuthor;
    type Resolution = AuthorChoice;
    const DEFECT: DefectId = DefectId::D2;

    /// Every published post without an author, with its public page and the
    /// generic author as the proposed default.
    fn detect(&self, rows: &[PostNeeds]) -> Vec<Instance<AuthorChoice>> {
        rows.iter()
            .filter(|row| row.published && row.author == Value::Null)
            .map(|row| {
                Instance::new(Subject::Post(row.id), Value::Null)
                    .with_proposed(proposal(AuthorChoice::Generic))
            })
            .collect()
    }

    /// The post's author: the one it has got since the sign-off, or
    /// [`Value::Null`] for a draft without one; `None` when the post is gone.
    fn found(&self, rows: &[PostNeeds], subject: &Subject) -> Option<Value> {
        find(rows, subject).map(|row| row.author.clone())
    }

    /// The entry's `set_author`.
    fn resolution(&self, entry: &PostAuthor) -> Proposal<AuthorChoice> {
        proposal(entry.set_author)
    }
}

/// The D3 rule (data-migration.md §8.1, parity POS-H13): a published post
/// whose `index_image` is NULL. It has no default: only the editors can
/// choose the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingIndexImages;

impl DefectRule for MissingIndexImages {
    type Row = PostNeeds;
    type Entry = PostIndexImage;
    /// Nothing: the fix is in the source, and an entry only pins it.
    type Resolution = ();
    const DEFECT: DefectId = DefectId::D3;

    /// Every published post without an index image, with its public page.
    fn detect(&self, rows: &[PostNeeds]) -> Vec<Instance<()>> {
        rows.iter()
            .filter(|row| row.published && row.index_image == Value::Null)
            .map(|row| Instance::new(Subject::Post(row.id), Value::Null))
            .collect()
    }

    /// The post's index image, by which an entry holds or not, or `None` when
    /// the post is gone.
    fn found(&self, rows: &[PostNeeds], subject: &Subject) -> Option<Value> {
        find(rows, subject).map(|row| row.index_image.clone())
    }

    /// The post's page, or nothing for a post that has become a draft: the
    /// live site shows a draft only through its preview link, which never
    /// goes on the sign-off sheet (§8.2).
    fn paths(&self, rows: &[PostNeeds], subject: &Subject) -> Vec<PublicPath> {
        find(rows, subject)
            .filter(|row| row.published)
            .map(|row| PublicPath::Post(row.id))
            .into_iter()
            .collect()
    }

    /// Nothing to apply; shown as the pinned path. The detector never asks
    /// for it: an instance has no image, which no entry's precondition is.
    fn resolution(&self, entry: &PostIndexImage) -> Proposal<()> {
        Proposal {
            resolution: (),
            shown: entry.expected(),
        }
    }
}

/// The posts of `decisions`: every instance of D3, which no entry can resolve
/// while the post has no image. A dry run leaves them out; an `apply` run has
/// none, because it stops at the first.
///
/// - `decisions`: what the detector decided for [`MissingIndexImages`].
#[must_use]
pub fn posts_without_image(decisions: &Decisions<()>) -> BTreeSet<NonZeroU32> {
    decisions
        .iter()
        .filter_map(|(subject, _)| post_of(subject))
        .collect()
}

/// The id of the post that `subject` is, if it is one.
const fn post_of(subject: &Subject) -> Option<NonZeroU32> {
    match subject {
        Subject::Post(id) => Some(*id),
        _ => None,
    }
}

/// The authors that D2 chose, by post: what a run of [`MissingAuthors`]
/// decided, before `authors` is written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChosenAuthors(BTreeMap<NonZeroU32, AuthorChoice>);

impl ChosenAuthors {
    /// The choices of `decisions`: an entry's, or the default that a dry run
    /// applies to a post without one.
    ///
    /// - `decisions`: what the detector decided for [`MissingAuthors`].
    #[must_use]
    pub fn new(decisions: &Decisions<AuthorChoice>) -> Self {
        Self(
            decisions
                .iter()
                .filter_map(|(subject, decision)| {
                    Some((post_of(subject)?, *decision.resolution()?))
                })
                .collect(),
        )
    }

    /// Whether a post gets the generic author, so that the authors step has
    /// to find or add one.
    #[must_use]
    pub fn needs_generic(&self) -> bool {
        self.0
            .values()
            .any(|choice| *choice == AuthorChoice::Generic)
    }

    /// The author id that each choice stands for, or the rule that refuses
    /// the post when that author is not in `authors`.
    ///
    /// An id names an author of the source only, never the generic author
    /// that this run adds, although `authors` has a row of that id then. It is
    /// the next id that MySQL issues, so an entry that has it was written for
    /// an author created after the dump, or by mistake: it refuses its post
    /// instead of giving it to the generic author.
    ///
    /// - `authors`: what the authors step wrote.
    #[must_use]
    pub fn resolve(&self, authors: &ImportedAuthors) -> PostAuthors {
        let resolve = |choice: AuthorChoice| {
            let (id, written) = match choice {
                AuthorChoice::Generic => (
                    authors.generic,
                    authors
                        .generic
                        .is_some_and(|id| !authors.refused.contains(&id)),
                ),
                AuthorChoice::Author(id) => {
                    let id = i64::from(id.get());
                    (Some(id), authors.legacy.contains(&id))
                }
            };
            id.filter(|_| written).ok_or_else(|| TargetRule::SetAuthor {
                choice,
                left_out: id.is_some_and(|id| authors.refused.contains(&id)),
            })
        };
        PostAuthors(
            self.0
                .iter()
                .map(|(post, choice)| (*post, resolve(*choice)))
                .collect(),
        )
    }
}

/// The authors that D2 gives the posts it found, by post. The default gives
/// none, so every post keeps its legacy author.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostAuthors(BTreeMap<NonZeroU32, Result<i64, TargetRule>>);

impl PostAuthors {
    /// The author that the import writes for the post `id`: D2's, otherwise
    /// `legacy`.
    ///
    /// - `id`: the post.
    /// - `legacy`: its author as the source holds it. One that does not exist
    ///   is the foreign key's to refuse.
    ///
    /// # Errors
    ///
    /// [`TargetRule::SetAuthor`] when D2 chose an author who is not in
    /// `authors`.
    pub fn author_of(
        &self,
        id: NonZeroU32,
        legacy: Option<i64>,
    ) -> Result<Option<i64>, TargetRule> {
        self.0
            .get(&id)
            .map_or(Ok(legacy), |author| author.clone().map(Some))
    }

    /// The posts that D2 gave an author, for the posts' `import` activity
    /// entry (data-migration.md §5.4); empty when it gave none.
    #[must_use]
    pub fn resolved(&self) -> BTreeSet<i64> {
        self.0
            .iter()
            .filter(|(_, author)| author.is_ok())
            .map(|(post, _)| post.get().into())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use proptest::{collection, prelude::*};

    use super::*;
    use crate::domain::import_mysql::{
        defects::{DefectDetector, DefectOutcome, DefectRecord, DefectsPart},
        options::Mode,
        resolutions::{ResolutionFile, parse},
    };

    const IMAGE: &str = "index/0123456789abcdef0123456789abcdef.jpg";
    const OTHER_IMAGE: &str = "index/abcdefabcdefabcdefabcdefabcdef12.webp";

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("a row id")
    }

    fn image(path: &str) -> Value {
        Value::IndexImage(IndexImage::new(path).expect("a path of the legacy form"))
    }

    /// A post that lacks nothing.
    fn post(number: u32) -> PostNeeds {
        PostNeeds {
            id: id(number),
            published: true,
            author: Value::Id(id(4)),
            index_image: image(IMAGE),
        }
    }

    fn without_author(number: u32) -> PostNeeds {
        PostNeeds {
            author: Value::Null,
            ..post(number)
        }
    }

    fn without_image(number: u32) -> PostNeeds {
        PostNeeds {
            index_image: Value::Null,
            ..post(number)
        }
    }

    fn draft(post: PostNeeds) -> PostNeeds {
        PostNeeds {
            published: false,
            ..post
        }
    }

    /// A resolution file with one D2 entry per pair of a post and its
    /// `set_author`, as TOML writes it.
    fn authors_file(entries: &[(u32, &str)]) -> ResolutionFile {
        let entries: Vec<String> = entries
            .iter()
            .map(|(post, author)| {
                format!(
                    "[[post_author]]\npost_id = {post}\nexpect_author_id = \"none\"\nset_author \
                     = {author}\n"
                )
            })
            .collect();
        parse(&format!("version = 1\n{}", entries.concat())).expect("a valid synthetic file")
    }

    /// A resolution file whose one D3 entry pins [`IMAGE`] for post 70.
    fn image_file() -> ResolutionFile {
        parse(&format!(
            "version = 1\n[[post_index_image]]\npost_id = 70\nexpect_index_image = \"{IMAGE}\"\n"
        ))
        .expect("a valid synthetic file")
    }

    /// Runs `rule` in a dry run and returns its decisions with the one record.
    fn judge<D: DefectRule<Row = PostNeeds>>(
        rule: &D,
        rows: &[PostNeeds],
        file: &ResolutionFile,
    ) -> (Decisions<D::Resolution>, DefectRecord) {
        let mut part = DefectsPart::default();
        let decisions = DefectDetector::new(Mode::DryRun, file)
            .run(rule, rows, &mut part)
            .expect("a dry run goes on");
        let [record] = part.records() else {
            panic!("one record: {part:?}");
        };
        (decisions, record.clone())
    }

    /// The message with which `apply` stops at `rule`.
    fn stop<D: DefectRule<Row = PostNeeds>>(
        rule: &D,
        rows: &[PostNeeds],
        file: &ResolutionFile,
    ) -> String {
        DefectDetector::new(Mode::Apply, file)
            .run(rule, rows, &mut DefectsPart::default())
            .err()
            .expect("apply stops")
            .to_string()
    }

    /// The legacy authors 4 and 12, and `generic`, which the step added or
    /// found.
    fn imported(generic: Option<i64>) -> ImportedAuthors {
        ImportedAuthors {
            legacy: BTreeSet::from([4, 12]),
            refused: BTreeSet::from([9]),
            generic,
        }
    }

    #[test]
    fn the_rules_read_the_stored_values_and_never_show_one_of_another_form() {
        let read = |author_id, index_image: Option<&str>| {
            let needs = PostNeeds::from(&LegacyPost {
                id: id(55),
                title: "Próba".to_owned(),
                color: "#111111".to_owned(),
                description: None,
                content: None,
                index_image: index_image.map(ToOwned::to_owned),
                author_id,
                images: serde_json::json!([]),
                date: None,
                created_at: chrono::DateTime::default(),
                updated_at: chrono::DateTime::default(),
                featured: false,
                published: true,
                preview_token: None,
            });
            assert_eq!((needs.id, needs.published), (id(55), true));
            (needs.author, needs.index_image)
        };
        assert_eq!(read(None, None), (Value::Null, Value::Null));
        assert_eq!(read(Some(7), Some(IMAGE)), (Value::Id(id(7)), image(IMAGE)));
        for (author_id, path) in [
            (0, ""),
            (-1, "index/kep.jpg"),
            (1 << 32, "https://pelda.test/a.jpg"),
        ] {
            assert_eq!(
                read(Some(author_id), Some(path)),
                (
                    Value::digest_of(&author_id.to_string()),
                    Value::digest_of(path)
                )
            );
        }
    }

    #[test]
    fn only_a_published_post_without_an_author_is_a_d2_instance() {
        let rows = [
            post(54),
            without_author(55),
            draft(without_author(56)),
            without_image(57),
        ];
        let (decisions, record) = judge(&MissingAuthors, &rows, &ResolutionFile::default());
        assert_eq!(record.subject, Subject::Post(id(55)));
        assert_eq!(record.outcome, DefectOutcome::Uncovered);
        assert_eq!(record.paths, [PublicPath::Post(id(55))]);
        assert_eq!(record.proposed, Some(Value::Choice(Word::Generic)));
        let chosen = ChosenAuthors::new(&decisions);
        assert!(chosen.needs_generic());
        assert_eq!(
            chosen,
            ChosenAuthors(BTreeMap::from([(id(55), AuthorChoice::Generic)]))
        );
        assert_eq!(
            stop(&MissingAuthors, &rows, &ResolutionFile::default()),
            "refusing to import: D2 post 55 is not covered by the resolution file (its source \
             value is none): add a post_author entry for it once the editors have signed it \
             (data-migration.md §8.2)"
        );
    }

    #[test]
    fn a_d2_entry_gives_the_named_or_the_generic_author() {
        let file = authors_file(&[(55, "12"), (61, "\"generic\"")]);
        let mut part = DefectsPart::default();
        let decisions = DefectDetector::new(Mode::Apply, &file)
            .run(
                &MissingAuthors,
                &[without_author(55), without_author(61), post(62)],
                &mut part,
            )
            .expect("both posts are covered");
        assert_eq!(
            part.records()
                .iter()
                .map(|record| (record.outcome, record.proposed.clone()))
                .collect::<Vec<_>>(),
            [
                (DefectOutcome::Covered, Some(Value::Id(id(12)))),
                (DefectOutcome::Covered, Some(Value::Choice(Word::Generic))),
            ]
        );
        let authors = ChosenAuthors::new(&decisions).resolve(&imported(Some(58)));
        assert_eq!(authors.author_of(id(55), None), Ok(Some(12)));
        assert_eq!(authors.author_of(id(61), None), Ok(Some(58)));
        // A post that the rule did not find keeps what the source has.
        assert_eq!(authors.author_of(id(62), Some(4)), Ok(Some(4)));
        assert_eq!(authors.author_of(id(63), None), Ok(None));
        assert_eq!(authors.resolved(), BTreeSet::from([55, 61]));
    }

    #[test]
    fn a_named_author_alone_needs_no_generic_one() {
        let (decisions, _) = judge(
            &MissingAuthors,
            &[without_author(55)],
            &authors_file(&[(55, "12")]),
        );
        assert!(!ChosenAuthors::new(&decisions).needs_generic());
        assert!(!ChosenAuthors::default().needs_generic());
        assert_eq!(PostAuthors::default().resolved(), BTreeSet::new());
    }

    #[test]
    fn an_author_who_is_not_imported_refuses_the_post_and_says_why() {
        let chosen = ChosenAuthors(BTreeMap::from([
            (id(55), AuthorChoice::Author(id(912))),
            (id(61), AuthorChoice::Author(id(9))),
            (id(66), AuthorChoice::Generic),
        ]));
        // The generic author exists, and the dry run left its row out.
        let authors = chosen.resolve(&ImportedAuthors {
            generic: Some(9),
            ..imported(None)
        });
        let refused = |post| {
            authors
                .author_of(id(post), None)
                .expect_err("no such author")
                .to_string()
        };
        assert_eq!(
            refused(55),
            "author rule: its post_author entry sets author 912, whom posts_authors does not have"
        );
        assert_eq!(
            refused(61),
            "author rule: D2 gives it author 9, whose own row is refused"
        );
        assert_eq!(
            refused(66),
            "author rule: D2 gives it the generic author, whose own row is refused"
        );
        assert_eq!(authors.resolved(), BTreeSet::new());
    }

    /// The id of the generic author that the step adds is the next one that
    /// MySQL issues, so an entry may name it for an author who was created
    /// after the dump. `posts_authors` does not have that author, whether or
    /// not another post needs the generic one.
    #[test]
    fn an_entry_cannot_name_the_generic_author_that_the_import_adds() {
        for (other, generic) in [
            (AuthorChoice::Generic, Some(58)),
            (AuthorChoice::Author(id(4)), None),
        ] {
            let named = AuthorChoice::Author(id(58));
            let chosen = ChosenAuthors(BTreeMap::from([(id(55), named), (id(61), other)]));
            let authors = chosen.resolve(&imported(generic));
            assert_eq!(
                authors.author_of(id(55), None),
                Err(TargetRule::SetAuthor {
                    choice: named,
                    left_out: false,
                })
            );
            assert_eq!(
                authors.author_of(id(61), None),
                Ok(Some(generic.unwrap_or(4)))
            );
            assert_eq!(authors.resolved(), BTreeSet::from([61]));
        }
        // One that the source has is an author like any other.
        let found = ChosenAuthors(BTreeMap::from([(id(55), AuthorChoice::Author(id(12)))]));
        assert_eq!(
            found.resolve(&imported(Some(12))).author_of(id(55), None),
            Ok(Some(12))
        );
    }

    #[test]
    fn a_d2_entry_for_a_post_that_has_an_author_or_is_a_draft_is_stale() {
        let file = authors_file(&[(55, "\"generic\"")]);
        for (row, message) in [
            (
                post(55),
                "D2 post 55: post_author[1] covers it, but the D2 rule no longer finds it \
                 (expect_author_id is none, the source has 4): the row no longer has the defect, \
                 so remove the entry or sign it again (data-migration.md §8.2)",
            ),
            (
                draft(without_author(55)),
                "D2 post 55: post_author[1] covers it, but the post is a draft now, which the \
                 import takes without an author: remove the entry (data-migration.md §8.1, §8.2)",
            ),
            // The author 0, which is no id: the SHA-256 is that of the digit.
            (
                PostNeeds {
                    author: Value::digest_of("0"),
                    ..post(55)
                },
                "D2 post 55: post_author[1] covers it, but the D2 rule no longer finds it \
                 (expect_author_id is none, the source has a value that no entry can name, with \
                 the SHA-256 5feceb66ffc86f38d952786c6d696c79c2dbc239dd4e91b46729d73a27fb57e9): \
                 the row no longer has the defect, so remove the entry or sign it again \
                 (data-migration.md §8.2)",
            ),
        ] {
            let rows = [row];
            let (decisions, record) = judge(&MissingAuthors, &rows, &file);
            assert_eq!(record.outcome, DefectOutcome::Stale);
            assert_eq!(record.problem().as_deref(), Some(message));
            assert!(decisions.is_empty());
            assert_eq!(
                stop(&MissingAuthors, &rows, &file),
                format!("refusing to import: {message}")
            );
        }
    }

    #[test]
    fn a_published_post_without_an_index_image_stays_open_with_or_without_an_entry() {
        let rows = [
            post(69),
            without_image(70),
            draft(without_image(71)),
            // An empty path is V7's to report, not D3's.
            PostNeeds {
                index_image: Value::digest_of(""),
                ..post(72)
            },
        ];
        for (file, outcome, message) in [
            (
                ResolutionFile::default(),
                DefectOutcome::Uncovered,
                "D3 post 70 is not covered by the resolution file (its source value is none): the \
                 editors fix it in the current admin before the final dump, then add a \
                 post_index_image entry with the fixed value once they have signed it \
                 (data-migration.md §8.1, §8.2)"
                    .to_owned(),
            ),
            (
                image_file(),
                DefectOutcome::Changed,
                format!(
                    "D3 post 70: the precondition of post_index_image[1] does not hold: \
                     expect_index_image is {IMAGE}, but the source has none. The row changed \
                     since the sign-off: sign the entry again (data-migration.md §8.2)"
                ),
            ),
        ] {
            let (decisions, record) = judge(&MissingIndexImages, &rows, &file);
            assert_eq!(record.outcome, outcome);
            assert_eq!(record.problem(), Some(message.clone()));
            assert_eq!(record.proposed, None);
            assert_eq!(posts_without_image(&decisions), BTreeSet::from([id(70)]));
            assert_eq!(
                stop(&MissingIndexImages, &rows, &file),
                format!("refusing to import: {message}")
            );
        }
    }

    #[test]
    fn a_d3_entry_holds_while_the_post_has_the_signed_image() {
        // A draft has no page on the live site, so the sheet names none.
        for (row, paths) in [
            (post(70), vec![PublicPath::Post(id(70))]),
            (draft(post(70)), Vec::new()),
        ] {
            let (decisions, record) = judge(&MissingIndexImages, &[row], &image_file());
            assert_eq!(record.outcome, DefectOutcome::FixedInSource);
            assert_eq!((record.problem(), record.paths), (None, paths));
            assert!(posts_without_image(&decisions).is_empty());
        }
    }

    #[test]
    fn a_d3_entry_for_another_image_or_a_draft_without_one_is_stale() {
        let has = |index_image| PostNeeds {
            index_image,
            ..post(70)
        };
        let differs = |found: &str| {
            format!(
                "D3 post 70: the precondition of post_index_image[1], which pins the fix made in \
                 the source, does not hold: expect_index_image is {IMAGE}, but the source has \
                 {found}. The row changed since the sign-off: sign the entry again \
                 (data-migration.md §8.1, §8.2)"
            )
        };
        for (row, message) in [
            (has(image(OTHER_IMAGE)), differs(OTHER_IMAGE)),
            // A path of another form could be any text, so the message has its
            // SHA-256 instead (ADR 0047 §3).
            (
                has(Value::digest_of("kepek/a.jpg")),
                differs(
                    "a value that no entry can name, with the SHA-256 \
                     fceaab2ba9a9a23a122986174e819b4b64e510bdebeec6f02d503db98247ec13",
                ),
            ),
            (
                draft(without_image(70)),
                "D3 post 70: post_index_image[1] covers it, but the post is a draft now, which \
                 the import takes without an index image: remove the entry (data-migration.md \
                 §8.1, §8.2)"
                    .to_owned(),
            ),
        ] {
            let (_, record) = judge(&MissingIndexImages, &[row], &image_file());
            assert_eq!(record.outcome, DefectOutcome::Stale);
            assert_eq!(record.problem(), Some(message));
        }
    }

    proptest! {
        /// Whatever the posts are, the target's two CHECKs hold for every
        /// post that a dry run without an entry goes on with: D2 gives each
        /// published post an author, D3 names each one without an image, and
        /// no draft is touched.
        #[test]
        fn every_post_that_goes_on_meets_the_checks_and_no_draft_is_touched(
            posts in collection::btree_map(
                1_u32..200,
                (any::<bool>(), any::<bool>(), any::<bool>()),
                0..20,
            ),
        ) {
            let rows: Vec<PostNeeds> = posts
                .iter()
                .map(|(number, (published, author, index_image))| PostNeeds {
                    id: id(*number),
                    published: *published,
                    author: if *author { Value::Id(id(4)) } else { Value::Null },
                    index_image: if *index_image { image(IMAGE) } else { Value::Null },
                })
                .collect();
            let file = ResolutionFile::default();
            let detector = DefectDetector::new(Mode::DryRun, &file);
            let mut part = DefectsPart::default();
            let chosen = ChosenAuthors::new(
                &detector.run(&MissingAuthors, &rows, &mut part).expect("a dry run"),
            );
            let open = posts_without_image(
                &detector.run(&MissingIndexImages, &rows, &mut part).expect("a dry run"),
            );
            let authors = chosen.resolve(&imported(chosen.needs_generic().then_some(58)));
            for row in &rows {
                let legacy = (row.author != Value::Null).then_some(4);
                let author = authors.author_of(row.id, legacy).expect("an imported author");
                if row.published {
                    prop_assert_eq!(author, legacy.or(Some(58)));
                    prop_assert_eq!(open.contains(&row.id), row.index_image == Value::Null);
                } else {
                    prop_assert_eq!(author, legacy);
                    prop_assert!(!open.contains(&row.id));
                }
            }
            prop_assert_eq!(part.instances(), part.uncovered());
        }
    }
}
