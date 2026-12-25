//! The pure part of the pages step (docs/design/data-migration.md §6.10):
//! from a row of the legacy `pages` to a row of `pages`. The body is the
//! normaliser's (§7, [`super::bodies`]); this module puts it into the
//! revision snapshot ([`ImportedPage::revision_snapshot`]), beside the
//! values it computes.
//!
//! `id`, `title`, `slug` and the two audit instants, which Laravel wrote as
//! UTC wall time and the import reads as UTC (§5.2), are copied verbatim
//! (§5.3). `seo_description` is NULL on every row. The rest:
//!
//! - **The assertions** ([`check_dropped_columns`]). The import drops three
//!   legacy columns, and may do so only while they say nothing: `template`
//!   is `page`, `extras` is the object whose three keys `meta_title`,
//!   `meta_keywords` and `meta_description` are all null and which has no
//!   other key, and `deleted_at` is NULL, on every row. `extras` is compared
//!   as JSON, so the order of its keys and its white space mean nothing,
//!   while a missing key, a further one, an empty text in place of a null, or
//!   another value than an object breaks the rule: each is a value that §6.10
//!   does not know and the import would lose. Any broken rule stops both
//!   modes before a table is written, naming every row by its id and never a
//!   value.
//! - **The internal note**: the legacy `name` when it differs from the
//!   title, compared byte for byte, and NULL when the two are equal, which
//!   loses nothing. White space makes a difference, so a name that is the
//!   title with a space after it is kept as the note it is. A name that is
//!   empty or only white space is no note and becomes NULL, the one form of
//!   an empty optional text that backend3 stores (parity SHR-09), as the
//!   authors', posts', colleagues' and events' steps do (research: DECISIONS
//!   R88 (D399)).
//! - **Whether the page is published**: every page is, because the live site
//!   serves every legacy page, but for those that the editors list as hidden
//!   (D10, below).
//!
//! The copied values still have to meet the rules of a page save
//! ([`crate::domain::pages`]), with the differences that §4.3 makes for an
//! imported row: nothing is trimmed, and a title or an internal note over
//! its length limit is imported and reported, not refused
//! ([`super::tables::Exemption::LengthLimit`]). A title that a save would
//! refuse as empty or too short refuses the row. So does a slug that is not
//! what the target takes (`pages_slug_format`, [`SLUG_FORM`]), and one that
//! several pages have, which the target's unique index would refuse
//! (`pages_live_slug_key`; [`SharedSlugs`]). Both are checked here, before a
//! row is written, so that the report names every such page and not only the
//! second one of a pair.
//!
//! **D10** (§8.1, [`Unlinked`]): the pages linked from nowhere, which visitors
//! reach by their address alone. Each is imported as published, as the live
//! site serves it, unless a signed `[[page_hidden]]` entry lists it, whose
//! precondition is the page's `updated_at` at the sign-off. Two kinds of links
//! count:
//!
//! - **The menu's**, which the rule reads from the legacy `menu_items`
//!   ([`MenuLinks`]), the rows that the menu step imports after the pages
//!   ([`super::menu_items`]): a `page_link` names the page's id, and an
//!   `internal_link` the page's path, `/information/<slug>` or
//!   `/pages/<slug>`, the two addresses at which the site serves every page
//!   (ADR 0018, Context). An `internal_link` keeps the `page_id` that the old
//!   edit form left there (§6.11), so its `page_id` counts for nothing. A menu
//!   item in the trash links nothing here, and stops the run before its first
//!   table (§6.11).
//! - **The website's own** ([`SITE_LINKED_SLUGS`]), which are in its templates
//!   and not in the source. Those pages must stay published (public-api.md
//!   §3), so the rule never lists them, and an entry that would hide one is a
//!   problem like any other whose page is linked: it stops `apply`.
//!
//! The rule does not read the links in the bodies of posts and pages
//! (research: DECISIONS R88 (D398)). The sign-off sheet says so above the
//! table (`super::signoff`), because a page that an editor hides is gone
//! behind such a link too.
//!
//! **V11** (§10, [`super::times`]): the stored `created_at` and `updated_at`
//! are the legacy instants ([`LegacyPage::expected_times`], [`TIME_COLUMNS`]).
//!
//! No message shows a stored value: a refusal names the field and its rule.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    num::NonZeroU32,
};

use chrono::{DateTime, Utc};
use serde_json::Value as Json;

use super::{
    bodies::ImportedBody,
    defects::{
        Decisions, DefectId, DefectRule, Instance, PageSlug, Proposal, PublicPath, Subject, Value,
        Word,
    },
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail, RunValue},
    resolutions::PageHidden,
    tables::{ExemptedRow, ResolvedIds, TargetRule, first_ids},
    times::SourceTime,
};
use crate::domain::{
    input,
    pages::{
        CONTENT_FIELD, INTERNAL_NOTE_FIELD, INTERNAL_NOTE_MAX_CHARS, PUBLISHED_FIELD, PageRevision,
        SEO_DESCRIPTION_FIELD, SLUG_FIELD, TITLE_FIELD, TITLE_MAX_CHARS, TITLE_MIN_CHARS,
    },
};

/// The legacy table of the pages.
pub const LEGACY_TABLE: &str = "pages";

/// The slugs of the pages that the website's own templates link to, from its
/// header, its footer and the partner banners of its home page: the list of
/// public-api.md §3, in its order (`tests/domain/import_site_linked_slugs.rs`
/// compares the two). The source holds none of these links, and the pages
/// must stay published, or the links lead to a 404 and the cut-over's smoke
/// check fails (cutover.md §7), so D10 counts them as linked.
pub const SITE_LINKED_SLUGS: [&str; 7] = [
    "menza-tajekoztatok-nyilatkozatok",
    "menza-ugyintezes-etkezes-lemondas",
    "akadalymentesitesi-nyilatkozat",
    "hatartalanul",
    "nemzeti-tehetseg-program",
    "bazisintezmeny",
    "beiskolazas",
];

/// The paths below which the live site serves every page by its slug.
const PAGE_PATHS: [&str; 2] = ["information/", "pages/"];

/// The columns of `pages` that V11 compares with the source (§10), in the
/// order of [`LegacyPage::expected_times`].
pub const TIME_COLUMNS: [&str; 2] = ["created_at", "updated_at"];

/// The form of a slug that the target takes, as the end of a refusal that
/// starts with "slug is not".
pub const SLUG_FORM: &str = "1 to 191 of the lowercase letters a to z, digits and hyphens";

/// The keys of `extras`, whose values are all null on every legacy page.
pub const EXTRAS_KEYS: [&str; 3] = ["meta_title", "meta_keywords", "meta_description"];

/// The one `template` of the legacy pages.
pub const TEMPLATE: &str = "page";

/// How V4 compares `pages` ([`LegacyPage::expected_cells`]). The rows are
/// listed in the report: the live site serves every page.
pub const DIGESTS: DigestedTable = DigestedTable {
    table: "pages",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::source(TITLE_FIELD),
        DigestColumn::source(SLUG_FIELD),
        DigestColumn::transform(INTERNAL_NOTE_FIELD),
        DigestColumn::transform(CONTENT_FIELD),
        DigestColumn::transform("content_policy"),
        DigestColumn::transform("content_mac"),
        // NULL on every row: `extras.meta_description` is (§6.10).
        DigestColumn::transform(SEO_DESCRIPTION_FIELD),
        DigestColumn::transform(PUBLISHED_FIELD),
        DigestColumn::source("created_at"),
        DigestColumn::source("updated_at"),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// A row of the legacy `pages`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyPage {
    /// The page's id, which it keeps.
    pub id: NonZeroU32,
    /// The page manager's template, dropped after the assertion.
    pub template: String,
    /// The name in the old admin, as stored.
    pub name: String,
    /// The title, as stored.
    pub title: String,
    /// The slug, as stored.
    pub slug: String,
    /// The body, the bytes as stored. An empty body is a body.
    pub content: String,
    /// The page manager's further fields, dropped after the assertion.
    pub extras: Json,
    /// When the page was created, a UTC instant (§5.2).
    pub created_at: DateTime<Utc>,
    /// When the page was last changed, a UTC instant (§5.2).
    pub updated_at: DateTime<Utc>,
    /// When the page was deleted, dropped after the assertion that it is
    /// NULL.
    pub deleted_at: Option<DateTime<Utc>>,
}

/// The legacy pages that break an assertion about a column that the import
/// drops ([`check_dropped_columns`]), by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PagesRefusal {
    /// The pages whose `template` is not [`TEMPLATE`].
    pub template: Vec<NonZeroU32>,
    /// The pages whose `extras` is not the object of three nulls.
    pub extras: Vec<NonZeroU32>,
    /// The pages whose `deleted_at` is not NULL.
    pub deleted_at: Vec<NonZeroU32>,
}

impl fmt::Display for PagesRefusal {
    /// What to do, then one line per broken rule with the first ids and a
    /// count of the rest, and never a value of a row.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "refusing to import: `{LEGACY_TABLE}` holds values in columns that the import drops \
             only while they say nothing (data-migration.md §6.10, §4.2). The editors fix the \
             pages in the current admin before the final dump, or the importer gets a rule for \
             these values. Never edit the legacy database (ADR 0017 §4):"
        )?;
        for (rule, ids) in [
            (format!("`template` is not `{TEMPLATE}`"), &self.template),
            (
                format!(
                    "`extras` is not the object with exactly the keys {}, each null",
                    EXTRAS_KEYS.map(|key| format!("`{key}`")).join(", ")
                ),
                &self.extras,
            ),
            ("`deleted_at` is not NULL".to_owned(), &self.deleted_at),
        ] {
            if !ids.is_empty() {
                write!(f, "\n- {rule}: `{LEGACY_TABLE}` id {}", first_ids(ids))?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for PagesRefusal {}

/// Checks the assertions of data-migration.md §6.10 on every page, as the
/// module documentation says, before the import drops the three columns.
///
/// - `pages`: every row of the legacy table.
///
/// # Errors
///
/// [`PagesRefusal`], with every row that breaks a rule, under each rule that
/// it breaks.
pub fn check_dropped_columns(pages: &[LegacyPage]) -> Result<(), PagesRefusal> {
    let breaking = |broken: fn(&LegacyPage) -> bool| {
        pages
            .iter()
            .filter(|page| broken(page))
            .map(|page| page.id)
            .collect()
    };
    let refusal = PagesRefusal {
        template: breaking(|page| page.template != TEMPLATE),
        extras: breaking(|page| !page.has_empty_extras()),
        deleted_at: breaking(|page| page.deleted_at.is_some()),
    };
    if refusal == PagesRefusal::default() {
        Ok(())
    } else {
        Err(refusal)
    }
}

/// Whether `extras` is the object with exactly [`EXTRAS_KEYS`], each null.
fn says_nothing(extras: &Json) -> bool {
    extras.as_object().is_some_and(|members| {
        members.len() == EXTRAS_KEYS.len()
            && EXTRAS_KEYS
                .iter()
                .all(|key| members.get(*key).is_some_and(Json::is_null))
    })
}

/// The slugs that more than one legacy page has, each with its pages. The
/// target's index compares the bytes, and so does this.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharedSlugs(BTreeMap<String, Vec<NonZeroU32>>);

impl SharedSlugs {
    /// The shared slugs of `pages`.
    ///
    /// - `pages`: every row of the legacy table: none is in the trash
    ///   ([`check_dropped_columns`]), and only live pages share the index.
    #[must_use]
    pub fn new(pages: &[LegacyPage]) -> Self {
        let mut by_slug: BTreeMap<String, Vec<NonZeroU32>> = BTreeMap::new();
        for page in pages {
            by_slug.entry(page.slug.clone()).or_default().push(page.id);
        }
        by_slug.retain(|_, ids| ids.len() > 1);
        Self(by_slug)
    }

    /// The other pages with the slug of `page`; empty when it is its own.
    fn others(&self, page: &LegacyPage) -> Vec<NonZeroU32> {
        self.0
            .get(&page.slug)
            .into_iter()
            .flatten()
            .copied()
            .filter(|id| *id != page.id)
            .collect()
    }
}

/// A legacy page as backend3 stores it, but for its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedPage {
    /// The title, verbatim.
    pub title: String,
    /// The slug, verbatim.
    pub slug: String,
    /// The legacy name, verbatim, where it says something that the title
    /// does not.
    pub internal_note: Option<String>,
    /// Whether the page is published: `false` for a page that a D10 entry
    /// lists.
    pub published: bool,
}

impl LegacyPage {
    /// Checks the page against the rules of a page save, as the module
    /// documentation says, and returns its imported state, which the row and
    /// its revisions hold (§5.4), with the rules it is exempted from.
    ///
    /// - `slugs`: the slugs that several legacy pages have.
    /// - `hidden`: the pages that D10's entries hide.
    ///
    /// # Errors
    ///
    /// The first rule that the row breaks and the import keeps, in the order
    /// of the page form: a title that is empty, only white space or shorter
    /// than [`TITLE_MIN_CHARS`] characters, a slug of another form than
    /// [`SLUG_FORM`] ([`TargetRule::LegacyForm`]), or one that another page
    /// has too ([`TargetRule::Shared`]).
    pub fn import(
        &self,
        slugs: &SharedSlugs,
        hidden: &HiddenPages,
    ) -> Result<(ImportedPage, Vec<ExemptedRow>), TargetRule> {
        // No upper limits here: the lengths are only reported.
        input::required_text_between(TITLE_FIELD, &self.title, TITLE_MIN_CHARS, usize::MAX)
            .map_err(TargetRule::Field)?;
        // Not trimmed: the CHECK `pages_slug_format` sees the stored value.
        if PageSlug::new(&self.slug).is_none() {
            return Err(TargetRule::LegacyForm {
                column: SLUG_FIELD,
                form: SLUG_FORM,
            });
        }
        let with = slugs.others(self);
        if !with.is_empty() {
            return Err(TargetRule::Shared {
                column: SLUG_FIELD,
                with,
            });
        }
        let internal_note = self.internal_note();
        let title = ExemptedRow::over_length(self.id, TITLE_FIELD, &self.title, TITLE_MAX_CHARS);
        let note = internal_note.and_then(|note| {
            ExemptedRow::over_length(self.id, INTERNAL_NOTE_FIELD, note, INTERNAL_NOTE_MAX_CHARS)
        });
        let imported = ImportedPage {
            title: self.title.clone(),
            slug: self.slug.clone(),
            internal_note: internal_note.map(ToOwned::to_owned),
            published: !hidden.0.contains(&self.id),
        };
        Ok((imported, title.into_iter().chain(note).collect()))
    }

    /// Whether `extras` holds nothing: the object with exactly
    /// [`EXTRAS_KEYS`], each null.
    #[must_use]
    pub fn has_empty_extras(&self) -> bool {
        says_nothing(&self.extras)
    }

    /// The legacy name as the internal note, or `None` when it says no more
    /// than the title or nothing at all.
    fn internal_note(&self) -> Option<&str> {
        (self.name != self.title && !input::trim(&self.name).is_empty())
            .then_some(self.name.as_str())
    }

    /// Where the live site shows the page, `/information/<slug>`, or `None`
    /// for a slug that is no address.
    #[must_use]
    pub fn path(&self) -> Option<PublicPath> {
        PageSlug::new(&self.slug).map(PublicPath::Page)
    }

    /// What V4 expects the page's row to hold, in the order of [`DIGESTS`].
    /// The body's tag is a value of the run (§11.2).
    ///
    /// - `imported`: what [`Self::import`] made of the row.
    /// - `body`: what the content write service made of the legacy body. A
    ///   page has no search text (ADR 0020 §2), so its `text` is not read.
    #[must_use]
    pub fn expected_cells(
        &self,
        imported: &ImportedPage,
        body: &ImportedBody<'_>,
    ) -> Vec<ExpectedCell> {
        let mut cells: Vec<ExpectedCell> = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            DigestValue::text(&self.title).into(),
            DigestValue::text(&self.slug).into(),
            DigestValue::optional_text(imported.internal_note.as_deref()).into(),
            DigestValue::text(body.html).into(),
            DigestValue::text(body.policy).into(),
            ExpectedCell::Run(RunValue::ContentMac, DigestValue::text(&body.tag)),
            DigestValue::Null.into(),
            DigestValue::Flag(imported.published).into(),
            DigestValue::Instant(self.created_at).into(),
            DigestValue::Instant(self.updated_at).into(),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }

    /// The source's side of V11 for this page, in the order of
    /// [`TIME_COLUMNS`]: the two audit instants of the legacy row.
    #[must_use]
    pub const fn expected_times(&self) -> [SourceTime; TIME_COLUMNS.len()] {
        [
            SourceTime::Instant(self.created_at),
            SourceTime::Instant(self.updated_at),
        ]
    }
}

impl ImportedPage {
    /// The snapshot of a revision of the imported page (data-migration.md
    /// §5.4): of its `import` revision, with the body that the row stores,
    /// or of its `import_original` one, with the legacy body, when the
    /// normaliser changed it. The two differ in the body alone.
    ///
    /// - `content`: the body.
    #[must_use]
    pub fn revision_snapshot(&self, content: String) -> PageRevision {
        PageRevision {
            title: self.title.clone(),
            slug: self.slug.clone(),
            internal_note: self.internal_note.clone(),
            seo_description: None,
            published: self.published,
            content,
        }
    }
}

/// A row of the legacy `menu_items`, as far as D10 reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuLink {
    /// The item's kind, `page_link`, `internal_link` or `external_link`.
    pub kind: Option<String>,
    /// The path of an `internal_link` or the address of an `external_link`.
    pub link: Option<String>,
    /// The page of a `page_link`; meaningless for another kind (§6.11).
    pub page_id: Option<i64>,
    /// Whether the item is in the trash.
    pub trashed: bool,
}

/// What the live items of the legacy menu link to: pages by id and by slug.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuLinks {
    ids: BTreeSet<i64>,
    slugs: BTreeSet<String>,
}

impl MenuLinks {
    /// The links of `items`.
    ///
    /// - `items`: every row of the legacy menu.
    #[must_use]
    pub fn new(items: &[MenuLink]) -> Self {
        let mut links = Self::default();
        for item in items.iter().filter(|item| !item.trashed) {
            match item.kind.as_deref() {
                Some("page_link") => links.ids.extend(item.page_id),
                Some("internal_link") => {
                    links
                        .slugs
                        .extend(item.link.as_deref().and_then(page_slug).map(str::to_owned));
                }
                _ => {}
            }
        }
        links
    }

    /// Whether an item links to `page`.
    ///
    /// - `page`: a legacy page.
    #[must_use]
    pub fn reach(&self, page: &LegacyPage) -> bool {
        self.ids.contains(&page.id.get().into()) || self.slugs.contains(&page.slug)
    }
}

/// The slug of the page that the path `link` names, or `None` for a path to
/// something else: `/information/<slug>` or `/pages/<slug>` ([`PAGE_PATHS`]),
/// with or without the first `/`, a `/` at the end, a query or a fragment.
fn page_slug(link: &str) -> Option<&str> {
    let path = input::trim(link);
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let path = path.strip_prefix('/').unwrap_or(path);
    let slug = PAGE_PATHS
        .iter()
        .find_map(|below| path.strip_prefix(below))?;
    let slug = slug.strip_suffix('/').unwrap_or(slug);
    (!slug.is_empty() && !slug.contains('/')).then_some(slug)
}

/// What D10 reads of a legacy page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageFacts {
    /// The page's id.
    pub id: NonZeroU32,
    /// Its path on the live site, if its slug gives one.
    pub path: Option<PublicPath>,
    /// Whether a live menu item or the website's own templates link to it.
    pub linked: bool,
    /// When it was last changed: the precondition of an entry.
    pub updated_at: DateTime<Utc>,
}

impl PageFacts {
    /// What D10 reads of `page`.
    ///
    /// - `page`: a legacy page.
    /// - `menu`: what the legacy menu links to.
    #[must_use]
    pub fn new(page: &LegacyPage, menu: &MenuLinks) -> Self {
        Self {
            id: page.id,
            path: page.path(),
            linked: menu.reach(page) || SITE_LINKED_SLUGS.contains(&page.slug.as_str()),
            updated_at: page.updated_at,
        }
    }
}

/// D10's rule: a page that neither a menu item nor the website's own templates
/// link to ([`PageFacts::linked`]), found as its `updated_at`, which an entry
/// pins. Its default is to publish it, as the live site does; an entry hides
/// it.
pub struct Unlinked;

impl DefectRule for Unlinked {
    type Row = PageFacts;
    type Entry = PageHidden;
    type Resolution = Word;
    const DEFECT: DefectId = DefectId::D10;

    fn detect(&self, rows: &[PageFacts]) -> Vec<Instance<Word>> {
        rows.iter()
            .filter(|page| !page.linked)
            .map(|page| {
                Instance::new(Subject::Page(page.id), Value::Instant(page.updated_at))
                    .with_paths(page.path.iter().cloned().collect())
                    .with_proposed(proposal(Word::Published))
            })
            .collect()
    }

    fn found(&self, rows: &[PageFacts], subject: &Subject) -> Option<Value> {
        rows.iter()
            .find(|page| Subject::Page(page.id) == *subject)
            .map(|page| Value::Instant(page.updated_at))
    }

    fn resolution(&self, _entry: &PageHidden) -> Proposal<Word> {
        proposal(Word::Hidden)
    }
}

/// `word` as a resolution of D10, shown as itself.
const fn proposal(word: Word) -> Proposal<Word> {
    Proposal {
        resolution: word,
        shown: Value::Choice(word),
    }
}

/// The pages that D10's entries hide.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HiddenPages(BTreeSet<NonZeroU32>);

impl HiddenPages {
    /// The pages that `decisions` hide. A page without a valid entry is
    /// published, also one whose entry a dry run found changed.
    ///
    /// - `decisions`: what the detector decided for [`Unlinked`].
    #[must_use]
    pub fn new(decisions: &Decisions<Word>) -> Self {
        Self(
            decisions
                .iter()
                .filter(|(_, decision)| decision.resolution() == Some(&Word::Hidden))
                .filter_map(|(subject, _)| match subject {
                    Subject::Page(id) => Some(*id),
                    _ => None,
                })
                .collect(),
        )
    }

    /// The ids that D10 changed, for the pages' `import` activity entry
    /// (data-migration.md §5.4); empty when it hid none, because a published
    /// page is as the live site has it.
    #[must_use]
    pub fn resolved(&self) -> ResolvedIds {
        if self.0.is_empty() {
            return ResolvedIds::new();
        }
        let ids = self.0.iter().map(|id| id.get().into()).collect();
        ResolvedIds::from([(DefectId::D10, ids)])
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use proptest::{collection, prelude::*};
    use serde_json::json;

    use super::*;
    use crate::domain::{
        import_mysql::{
            defects::{DefectDetector, DefectOutcome, DefectRecord, DefectsPart},
            digests::testing::row_by_column,
            options::Mode,
            resolutions::{ResolutionFile, parse},
            tables::Exemption,
            values::RowKey,
        },
        input::{FieldError, FieldRule},
        pages::{PageInput, PageInputError, PageSave},
        slug,
    };

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("a row id")
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("a test instant")
    }

    /// Page `number` at `/information/oldal-<number>`, as the page manager
    /// stores one.
    fn page(number: u32) -> LegacyPage {
        LegacyPage {
            id: id(number),
            template: "page".to_owned(),
            name: "Próba oldal".to_owned(),
            title: "Próba oldal".to_owned(),
            slug: format!("oldal-{number}"),
            content: "<p>Szöveg</p>".to_owned(),
            extras: json!({ "meta_title": null, "meta_keywords": null, "meta_description": null }),
            created_at: instant("2020-01-08T09:00:00Z"),
            updated_at: instant("2023-05-04T10:20:30Z"),
            deleted_at: None,
        }
    }

    /// `page` imported when no other page has its slug and no entry hides it.
    fn import(page: &LegacyPage) -> Result<(ImportedPage, Vec<ExemptedRow>), TargetRule> {
        page.import(&SharedSlugs::default(), &HiddenPages::default())
    }

    // ----- the assertions -----

    #[test]
    fn a_page_as_the_page_manager_stores_it_passes_the_assertions() {
        assert_eq!(check_dropped_columns(&[]), Ok(()));
        assert_eq!(check_dropped_columns(&[page(3), page(7)]), Ok(()));
        // The order of the keys and the white space of the JSON text say
        // nothing.
        let extras = serde_json::from_str(
            "{\n  \"meta_description\" : null, \"meta_title\":null,\t\"meta_keywords\": null }",
        )
        .expect("JSON");
        let spaced = LegacyPage { extras, ..page(3) };
        assert_eq!(check_dropped_columns(&[spaced]), Ok(()));
    }

    #[test]
    fn extras_of_any_other_shape_break_the_assertion() {
        for extras in [
            // A missing key, one more, one of another name.
            json!({}),
            json!({ "meta_title": null, "meta_keywords": null }),
            json!({ "meta_title": null, "meta_keywords": null, "meta_description": null,
                    "robots": null }),
            json!({ "meta_title": null, "meta_keywords": null, "Meta_description": null }),
            // A value, an empty one included.
            json!({ "meta_title": "Cím", "meta_keywords": null, "meta_description": null }),
            json!({ "meta_title": null, "meta_keywords": "", "meta_description": null }),
            json!({ "meta_title": null, "meta_keywords": null, "meta_description": false }),
            // No object: a JSON null, a list, a text with the object in it.
            Json::Null,
            json!([]),
            json!([null, null, null]),
            json!("{\"meta_title\": null, \"meta_keywords\": null, \"meta_description\": null}"),
        ] {
            let broken = LegacyPage {
                extras: extras.clone(),
                ..page(3)
            };
            assert_eq!(
                check_dropped_columns(&[page(1), broken]),
                Err(PagesRefusal {
                    extras: vec![id(3)],
                    ..PagesRefusal::default()
                }),
                "{extras}"
            );
        }
    }

    #[test]
    fn a_template_is_compared_byte_for_byte() {
        for template in ["", "Page", "page ", "contact"] {
            let broken = LegacyPage {
                template: template.to_owned(),
                ..page(3)
            };
            assert_eq!(
                check_dropped_columns(&[broken]),
                Err(PagesRefusal {
                    template: vec![id(3)],
                    ..PagesRefusal::default()
                }),
                "{template:?}"
            );
        }
    }

    #[test]
    fn the_refusal_names_every_page_under_each_rule_and_no_value() {
        let secret = "Titkos érték";
        let mut pages: Vec<LegacyPage> = (1..=14).map(page).collect();
        for page in &mut pages[..12] {
            page.template = secret.to_owned();
        }
        pages[2].extras = json!({ "meta_title": secret });
        pages[2].deleted_at = Some(instant("2024-01-02T03:04:05Z"));
        pages[13].deleted_at = Some(instant("2024-01-02T03:04:05Z"));
        let refusal = check_dropped_columns(&pages).expect_err("three rules are broken");
        let message = refusal.to_string();
        assert_eq!(
            message,
            "refusing to import: `pages` holds values in columns that the import drops only while \
             they say nothing (data-migration.md §6.10, §4.2). The editors fix the pages in the \
             current admin before the final dump, or the importer gets a rule for these values. \
             Never edit the legacy database (ADR 0017 §4):\n\
             - `template` is not `page`: `pages` id 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 and 2 more\n\
             - `extras` is not the object with exactly the keys `meta_title`, `meta_keywords`, \
             `meta_description`, each null: `pages` id 3\n\
             - `deleted_at` is not NULL: `pages` id 3, 14"
        );
        // A rule that no page breaks is not mentioned.
        let trashed = LegacyPage {
            deleted_at: Some(instant("2024-01-02T03:04:05Z")),
            ..page(8)
        };
        let message = check_dropped_columns(&[trashed])
            .expect_err("a page in the trash")
            .to_string();
        assert!(message.ends_with("§4):\n- `deleted_at` is not NULL: `pages` id 8"));
        assert!(!message.contains("template"));
    }

    // ----- the row -----

    #[test]
    fn a_page_is_imported_verbatim_and_published() {
        let legacy = LegacyPage {
            name: "Belső név ".to_owned(),
            title: " Próba  &amp; oldal ".to_owned(),
            slug: "-a--b-".to_owned(),
            ..page(7)
        };
        let imported = ImportedPage {
            title: " Próba  &amp; oldal ".to_owned(),
            slug: "-a--b-".to_owned(),
            internal_note: Some("Belső név ".to_owned()),
            published: true,
        };
        assert_eq!(import(&legacy), Ok((imported.clone(), Vec::new())));
        assert_eq!(
            imported.revision_snapshot("<p>Szöveg</p>".to_owned()),
            PageRevision {
                title: " Próba  &amp; oldal ".to_owned(),
                slug: "-a--b-".to_owned(),
                internal_note: Some("Belső név ".to_owned()),
                seo_description: None,
                published: true,
                content: "<p>Szöveg</p>".to_owned(),
            }
        );
    }

    #[test]
    fn the_name_is_the_internal_note_unless_it_says_nothing_more() {
        let title = "Próba oldal";
        for (name, note) in [
            // Equal byte for byte: nothing is lost.
            ("Próba oldal", None),
            // Any other byte makes a note, white space and case included.
            ("Próba oldal ", Some("Próba oldal ")),
            (" Próba oldal", Some(" Próba oldal")),
            ("Próba  oldal", Some("Próba  oldal")),
            ("próba oldal", Some("próba oldal")),
            // The same letters in another normal form (NFD).
            ("Pro\u{301}ba oldal", Some("Pro\u{301}ba oldal")),
            ("Eredmények <-- ide", Some("Eredmények <-- ide")),
            // No note at all.
            ("", None),
            (" \u{a0}\t\r\n", None),
        ] {
            let legacy = LegacyPage {
                name: name.to_owned(),
                title: title.to_owned(),
                ..page(7)
            };
            let (imported, exempted) = import(&legacy).expect("imported");
            assert_eq!(imported.internal_note.as_deref(), note, "{name:?}");
            assert_eq!(exempted, Vec::new());
        }
    }

    #[test]
    fn a_title_that_a_save_refuses_as_too_short_refuses_the_row() {
        for (title, rule) in [
            ("", FieldRule::Required),
            (" \u{a0}\n", FieldRule::Required),
            ("Á", FieldRule::TooShort { min: 2 }),
            (" x ", FieldRule::TooShort { min: 2 }),
        ] {
            let legacy = LegacyPage {
                title: title.to_owned(),
                ..page(7)
            };
            assert_eq!(
                import(&legacy),
                Err(TargetRule::Field(FieldError::new(TITLE_FIELD, rule))),
                "{title:?}"
            );
        }
    }

    #[test]
    fn a_title_and_a_note_over_their_limits_are_exempted() {
        let exempted = |field| ExemptedRow {
            key: RowKey::id(7),
            field,
            exemption: Exemption::LengthLimit {
                chars: 256,
                max: 255,
            },
        };
        let mut legacy = LegacyPage {
            name: "ő".repeat(255),
            title: "Ű".repeat(255),
            ..page(7)
        };
        assert_eq!(import(&legacy).map(|(_, rows)| rows), Ok(Vec::new()));
        legacy.name.push('x');
        legacy.title.push('x');
        assert_eq!(
            import(&legacy).map(|(_, rows)| rows),
            Ok(vec![exempted(TITLE_FIELD), exempted(INTERNAL_NOTE_FIELD)])
        );
    }

    #[test]
    fn a_slug_that_is_no_address_is_refused_with_its_form() {
        let long = "a".repeat(192);
        for slug in [
            "", " oldal", "oldal\n", "Oldal", "őszi", "a/b", "a_b", &long,
        ] {
            let legacy = LegacyPage {
                slug: slug.to_owned(),
                ..page(7)
            };
            let refused = import(&legacy).expect_err("no slug");
            assert_eq!(
                refused.to_string(),
                "legacy form rule: slug is not 1 to 191 of the lowercase letters a to z, digits \
                 and hyphens",
                "{slug:?}"
            );
            assert_eq!(legacy.path(), None, "{slug:?}");
        }
        let longest = LegacyPage {
            slug: "a".repeat(191),
            ..page(7)
        };
        assert!(import(&longest).is_ok());
        assert!(longest.path().is_some());
    }

    #[test]
    fn pages_with_one_slug_are_refused_together_and_name_each_other() {
        let with_slug = |number, slug: &str| LegacyPage {
            slug: slug.to_owned(),
            ..page(number)
        };
        let pages = [
            with_slug(3, "tanev"),
            with_slug(5, "tanev-1"),
            with_slug(8, "tanev"),
            with_slug(9, "tanev"),
        ];
        let slugs = SharedSlugs::new(&pages);
        let shared = |with: [u32; 2]| {
            Err(TargetRule::Shared {
                column: "slug",
                with: with.map(id).to_vec(),
            })
        };
        let judged: Vec<Result<(), TargetRule>> = pages
            .iter()
            .map(|page| page.import(&slugs, &HiddenPages::default()).map(|_| ()))
            .collect();
        assert_eq!(
            judged,
            [shared([8, 9]), Ok(()), shared([3, 9]), shared([3, 8])]
        );
        // The form comes first: the editors change that slug anyway.
        let pages = [with_slug(3, "A"), with_slug(8, "A")];
        assert!(matches!(
            pages[0].import(&SharedSlugs::new(&pages), &HiddenPages::default()),
            Err(TargetRule::LegacyForm { .. })
        ));
    }

    #[test]
    fn v4_and_v11_expect_the_legacy_values_and_the_stored_body() {
        let legacy = LegacyPage {
            name: "Belső név".to_owned(),
            ..page(7)
        };
        let (imported, _) = import(&legacy).expect("imported");
        let body = ImportedBody {
            html: "<p>Új szöveg</p>",
            text: "Új szöveg",
            policy: "content-v1",
            tag: "címke".to_owned(),
        };
        assert_eq!(
            row_by_column(&DIGESTS, legacy.expected_cells(&imported, &body)),
            [
                ("id", DigestValue::Integer(7).into()),
                ("title", DigestValue::text("Próba oldal").into()),
                ("slug", DigestValue::text("oldal-7").into()),
                ("internal_note", DigestValue::text("Belső név").into()),
                ("content", DigestValue::text("<p>Új szöveg</p>").into()),
                ("content_policy", DigestValue::text("content-v1").into()),
                (
                    "content_mac",
                    ExpectedCell::Run(RunValue::ContentMac, DigestValue::text("címke"))
                ),
                ("seo_description", DigestValue::Null.into()),
                ("published", DigestValue::Flag(true).into()),
                (
                    "created_at",
                    DigestValue::Instant(instant("2020-01-08T09:00:00Z")).into()
                ),
                (
                    "updated_at",
                    DigestValue::Instant(instant("2023-05-04T10:20:30Z")).into()
                ),
            ]
        );
        assert_eq!(
            legacy.expected_times(),
            [
                SourceTime::Instant(instant("2020-01-08T09:00:00Z")),
                SourceTime::Instant(instant("2023-05-04T10:20:30Z")),
            ]
        );
    }

    // ----- D10 -----

    fn item(kind: &str, link: Option<&str>, page_id: Option<i64>) -> MenuLink {
        MenuLink {
            kind: Some(kind.to_owned()),
            link: link.map(ToOwned::to_owned),
            page_id,
            trashed: false,
        }
    }

    #[test]
    fn a_page_is_linked_by_the_id_of_a_page_link_or_the_path_of_an_internal_link() {
        for (item, linked) in [
            (item("page_link", None, Some(7)), true),
            (item("page_link", None, Some(8)), false),
            (item("page_link", None, None), false),
            // The page of a page_link is its id: what its link holds is
            // nothing to visitors.
            (
                item("page_link", Some("/information/oldal-7"), Some(8)),
                false,
            ),
            // §6.11: an internal_link keeps the page_id of the old edit form.
            (item("internal_link", Some("/archivum"), Some(7)), false),
            (item("internal_link", None, Some(7)), false),
            (
                item("internal_link", Some("/information/oldal-7"), Some(1)),
                true,
            ),
            (
                item("internal_link", Some("information/oldal-7"), None),
                true,
            ),
            (
                item("internal_link", Some(" /information/oldal-7/ "), None),
                true,
            ),
            (
                item("internal_link", Some("/information/oldal-7?a=1#b"), None),
                true,
            ),
            // The site's second address of the same pages.
            (item("internal_link", Some("/pages/oldal-7"), Some(1)), true),
            (item("internal_link", Some("pages/oldal-7/#b"), None), true),
            (item("internal_link", Some("/pages/oldal-70"), None), false),
            (item("internal_link", Some("/pages/"), None), false),
            (item("internal_link", Some("/pages"), None), false),
            (
                item("internal_link", Some("/pages/information/oldal-7"), None),
                false,
            ),
            (item("internal_link", Some("/oldal-7"), None), false),
            (
                item("internal_link", Some("/information/oldal-70"), None),
                false,
            ),
            (
                item("internal_link", Some("/information/oldal-7/x"), None),
                false,
            ),
            (item("internal_link", Some("/information/"), None), false),
            (item("internal_link", Some("/posts/7"), None), false),
            (
                item("external_link", Some("/information/oldal-7"), Some(7)),
                false,
            ),
            (
                MenuLink {
                    trashed: true,
                    ..item("page_link", None, Some(7))
                },
                false,
            ),
            (
                MenuLink {
                    kind: None,
                    ..item("", Some("/information/oldal-7"), Some(7))
                },
                false,
            ),
        ] {
            assert_eq!(
                MenuLinks::new(std::slice::from_ref(&item)).reach(&page(7)),
                linked,
                "{item:?}"
            );
        }
        assert!(!MenuLinks::new(&[]).reach(&page(7)));
    }

    #[test]
    fn a_page_that_the_website_s_templates_link_is_linked_without_a_menu_item() {
        let with_slug = |slug: &str| LegacyPage {
            slug: slug.to_owned(),
            ..page(7)
        };
        let linked = |slug: &str| PageFacts::new(&with_slug(slug), &MenuLinks::new(&[])).linked;
        for slug in SITE_LINKED_SLUGS {
            assert!(linked(slug), "{slug}");
            // Every one is a slug that the target takes.
            assert!(with_slug(slug).path().is_some(), "{slug}");
            // A copy that the editors made of the page is a page of its own.
            assert!(!linked(&format!("{slug}-1")), "{slug}");
        }
        assert_eq!(BTreeSet::from(SITE_LINKED_SLUGS).len(), 7);
        assert!(!linked("oldal-7"));
    }

    /// D10 over pages 3, linked by the menu, 5 and 7, linked by nothing, 9,
    /// linked by nothing and at no address, and 11, linked by the website's
    /// templates, with the entries of `file`.
    fn judge(
        mode: Mode,
        file: &ResolutionFile,
        part: &mut DefectsPart,
    ) -> Result<HiddenPages, String> {
        let menu = MenuLinks::new(&[item("page_link", None, Some(3))]);
        let nowhere = LegacyPage {
            slug: "Nem cím".to_owned(),
            ..page(9)
        };
        let in_the_footer = LegacyPage {
            slug: "akadalymentesitesi-nyilatkozat".to_owned(),
            ..page(11)
        };
        let facts: Vec<PageFacts> = [page(3), page(5), page(7), nowhere, in_the_footer]
            .iter()
            .map(|page| PageFacts::new(page, &menu))
            .collect();
        DefectDetector::new(mode, file)
            .run(&Unlinked, &facts, part)
            .map(|decisions| HiddenPages::new(&decisions))
            .map_err(|problem| problem.to_string())
    }

    /// The outcome of each D10 record, in order.
    fn outcomes(part: &DefectsPart) -> Vec<(Subject, DefectOutcome)> {
        part.records()
            .iter()
            .map(|record: &DefectRecord| (record.subject.clone(), record.outcome))
            .collect()
    }

    /// A resolution file that hides `pages`, each with its precondition.
    fn hiding(pages: &[(u32, &str)]) -> ResolutionFile {
        let mut text = "version = 1\n".to_owned();
        for (page, updated_at) in pages {
            // Writing into a `String` cannot fail.
            let _ = writeln!(
                text,
                "[[page_hidden]]\npage_id = {page}\nexpect_updated_at = {updated_at}"
            );
        }
        parse(&text).expect("a valid synthetic file")
    }

    #[test]
    fn a_page_that_nothing_links_is_listed_and_published_in_both_modes() {
        for mode in [Mode::DryRun, Mode::Apply] {
            let mut part = DefectsPart::default();
            let hidden = judge(mode, &hiding(&[]), &mut part).expect("D10 needs no entry");
            assert_eq!(hidden, HiddenPages::default());
            assert_eq!(hidden.resolved(), ResolvedIds::new());
            assert_eq!(
                outcomes(&part),
                [5, 7, 9].map(|page| (Subject::Page(id(page)), DefectOutcome::Defaulted))
            );
            assert_eq!(part.conclude(), Ok(()));
            let paths: Vec<Vec<String>> = part
                .records()
                .iter()
                .map(|record| record.paths.iter().map(ToString::to_string).collect())
                .collect();
            assert_eq!(
                paths,
                [
                    vec!["/information/oldal-5".to_owned()],
                    vec!["/information/oldal-7".to_owned()],
                    vec![],
                ]
            );
        }
    }

    #[test]
    fn a_signed_entry_hides_its_page_alone() {
        for mode in [Mode::DryRun, Mode::Apply] {
            let mut part = DefectsPart::default();
            let file = hiding(&[(7, "2023-05-04T10:20:30Z")]);
            let hidden = judge(mode, &file, &mut part).expect("the precondition holds");
            assert_eq!(
                outcomes(&part)[1],
                (Subject::Page(id(7)), DefectOutcome::Covered)
            );
            assert_eq!(
                hidden.resolved(),
                ResolvedIds::from([(DefectId::D10, BTreeSet::from([7]))])
            );
            for (number, published) in [(5, true), (7, false)] {
                let (imported, _) = page(number)
                    .import(&SharedSlugs::default(), &hidden)
                    .expect("imported");
                assert_eq!(imported.published, published, "{number}");
            }
        }
    }

    #[test]
    fn an_entry_for_a_page_that_changed_was_linked_or_is_gone_is_a_problem() {
        for (entry, outcome) in [
            ((5, "2023-05-04T10:20:31Z"), DefectOutcome::Changed),
            // Page 3 is in the menu now, page 4 is gone, and page 11 must
            // stay published for the link in the footer.
            ((3, "2023-05-04T10:20:30Z"), DefectOutcome::Stale),
            ((4, "2023-05-04T10:20:30Z"), DefectOutcome::Stale),
            ((11, "2023-05-04T10:20:30Z"), DefectOutcome::Stale),
        ] {
            let file = hiding(&[entry]);
            let stopped =
                judge(Mode::Apply, &file, &mut DefectsPart::default()).expect_err("apply stops");
            assert!(
                stopped.starts_with(&format!("refusing to import: D10 page {}: ", entry.0)),
                "{stopped}"
            );
            // A dry run goes on, publishes the page and fails at its end.
            let mut part = DefectsPart::default();
            let hidden = judge(Mode::DryRun, &file, &mut part).expect("a dry run goes on");
            assert_eq!(hidden, HiddenPages::default());
            assert!(
                outcomes(&part).contains(&(Subject::Page(id(entry.0)), outcome)),
                "{part:?}"
            );
            assert!(part.conclude().is_err());
        }
    }

    // ----- properties -----

    /// Texts with what the rules look at: white space, accents, capitals,
    /// slug characters and lengths over the limits.
    fn any_text() -> impl Strategy<Value = String> {
        prop_oneof![
            "[ a-zA-ZőÁ0-9\u{a0}\n<>&-]{0,12}",
            "[a-z0-9-]{1,8}",
            (190_usize..260).prop_map(|length| "ő".repeat(length)),
            (188_usize..195).prop_map(|length| "a".repeat(length)),
        ]
    }

    proptest! {
        // The step refuses exactly the pages whose title or slug an edit
        // refuses for another reason than white space around it or a length
        // over the limit, and stores what it accepts byte for byte.
        #[test]
        fn a_page_is_refused_or_stored_as_an_edit_would_judge_it(
            title in any_text(),
            name in any_text(),
            slug in any_text(),
        ) {
            let legacy = LegacyPage {
                title: title.clone(),
                name: name.clone(),
                slug: slug.clone(),
                ..page(7)
            };
            let note = (name != title).then_some(name.as_str());
            let saved = PageInput::check(PageSave::Edit, &title, Some(&slug), note, None, true);
            match import(&legacy) {
                Ok((imported, exempted)) => {
                    prop_assert_eq!(&imported.title, &title);
                    prop_assert_eq!(&imported.slug, &slug);
                    prop_assert!(slug::is_slug(&imported.slug));
                    match (&imported.internal_note, note) {
                        (Some(stored), Some(note)) => prop_assert_eq!(stored, note),
                        (None, note) => {
                            prop_assert!(note.is_none_or(|note| input::trim(note).is_empty()));
                        }
                        (stored, None) => prop_assert_eq!(stored, &None),
                    }
                    match saved {
                        Ok(saved) => {
                            prop_assert_eq!(exempted, Vec::new());
                            prop_assert_eq!(saved.title(), input::trim(&title));
                            prop_assert_eq!(saved.slug(), Some(slug.as_str()));
                        }
                        Err(PageInputError::Field(FieldError {
                            field,
                            rule: FieldRule::TooLong { .. },
                        })) => prop_assert_eq!(exempted[0].field, field),
                        Err(other) => prop_assert!(false, "the save refuses {other}"),
                    }
                }
                Err(TargetRule::Field(refused)) => {
                    prop_assert_eq!(saved, Err(PageInputError::Field(refused)));
                }
                Err(TargetRule::LegacyForm { column, .. }) => {
                    prop_assert_eq!(column, SLUG_FIELD);
                    prop_assert!(!slug::is_slug(&slug) || slug.len() > 191);
                }
                Err(other) => prop_assert!(false, "{other}"),
            }
        }

        // The accepted slugs are distinct, as the target's index asks, and a
        // refused page names exactly the others that have its slug.
        #[test]
        fn the_accepted_slugs_are_distinct(
            chosen in collection::vec(prop::sample::select(vec!["a", "b", "c", "d-1"]), 0..8),
        ) {
            let pages: Vec<LegacyPage> = (1_u32..)
                .zip(&chosen)
                .map(|(number, slug)| LegacyPage {
                    slug: (*slug).to_owned(),
                    ..page(number)
                })
                .collect();
            let slugs = SharedSlugs::new(&pages);
            let mut accepted = BTreeSet::new();
            for page in &pages {
                let others: Vec<NonZeroU32> = pages
                    .iter()
                    .filter(|other| other.id != page.id && other.slug == page.slug)
                    .map(|other| other.id)
                    .collect();
                match page.import(&slugs, &HiddenPages::default()) {
                    Ok(_) => {
                        prop_assert_eq!(others, Vec::new());
                        prop_assert!(accepted.insert(&page.slug));
                    }
                    Err(refused) => prop_assert_eq!(
                        refused,
                        TargetRule::Shared { column: SLUG_FIELD, with: others }
                    ),
                }
            }
        }

        // Every page is either linked or an instance, once, whatever the menu
        // holds, and no menu text makes the reading fail. A page that the
        // website's templates link is never an instance.
        #[test]
        fn d10_lists_every_page_that_the_menu_does_not_reach(
            items in collection::vec(
                (
                    prop::option::of(prop::sample::select(vec![
                        "page_link", "internal_link", "external_link", "x",
                    ])),
                    prop::option::of(
                        "[ /?#a-z0-9-]{0,12}|/?(information|pages)/oldal-[1-4]/?",
                    ),
                    prop::option::of(0_i64..6),
                    any::<bool>(),
                ),
                0..6,
            ),
            in_the_templates in prop::sample::select(SITE_LINKED_SLUGS.to_vec()),
        ) {
            let items: Vec<MenuLink> = items
                .into_iter()
                .map(|(kind, link, page_id, trashed)| MenuLink {
                    kind: kind.map(ToOwned::to_owned),
                    link,
                    page_id,
                    trashed,
                })
                .collect();
            let menu = MenuLinks::new(&items);
            let mut pages: Vec<LegacyPage> = (1..5).map(page).collect();
            pages.push(LegacyPage {
                slug: in_the_templates.to_owned(),
                ..page(6)
            });
            let facts: Vec<PageFacts> =
                pages.iter().map(|page| PageFacts::new(page, &menu)).collect();
            let listed: Vec<Subject> = Unlinked
                .detect(&facts)
                .into_iter()
                .map(|instance| instance.subject)
                .collect();
            let expected: Vec<Subject> = pages
                .iter()
                .filter(|page| page.id != id(6) && !menu.reach(page))
                .map(|page| Subject::Page(page.id))
                .collect();
            prop_assert_eq!(listed, expected);
            // A live page_link always reaches its page, and so does a live
            // internal_link to either of its addresses.
            for item in items.iter().filter(|item| !item.trashed) {
                for page in &pages {
                    let named = match item.kind.as_deref() {
                        Some("page_link") => item.page_id == Some(page.id.get().into()),
                        Some("internal_link") => ["information", "pages"].iter().any(|below| {
                            item.link.as_deref() == Some(&format!("/{below}/{}", page.slug))
                        }),
                        _ => false,
                    };
                    prop_assert!(!named || menu.reach(page));
                }
            }
        }

        // The assertions name exactly the pages that break them.
        #[test]
        fn the_assertions_name_every_broken_page(
            broken in collection::vec((any::<bool>(), any::<bool>(), any::<bool>()), 0..16),
        ) {
            let pages: Vec<LegacyPage> = (1_u32..)
                .zip(&broken)
                .map(|(number, &(template, extras, deleted))| {
                    let mut page = page(number);
                    if template {
                        page.template = "contact".to_owned();
                    }
                    if extras {
                        page.extras = json!({ "meta_title": "x" });
                    }
                    if deleted {
                        page.deleted_at = Some(page.updated_at);
                    }
                    page
                })
                .collect();
            let ids = |which: fn(&(bool, bool, bool)) -> bool| -> Vec<NonZeroU32> {
                (1_u32..)
                    .zip(&broken)
                    .filter(|(_, rules)| which(rules))
                    .map(|(number, _)| id(number))
                    .collect()
            };
            let expected = PagesRefusal {
                template: ids(|rules| rules.0),
                extras: ids(|rules| rules.1),
                deleted_at: ids(|rules| rules.2),
            };
            let found = check_dropped_columns(&pages).err().unwrap_or_default();
            prop_assert_eq!(&found, &expected);
            prop_assert!(!found.to_string().contains("contact"));
        }
    }
}
