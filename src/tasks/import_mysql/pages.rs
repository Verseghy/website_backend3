//! The pages step (docs/design/data-migration.md §6.10, §7): `pages` from the
//! legacy `pages`, with the bodies brought to their fixed point.
//!
//! The rules of a page are pure (`domain::import_mysql::pages`): the
//! assertions on the columns that the import drops, the internal note, the
//! slugs and D10. The bodies take the way that the posts' take
//! ([`super::bodies`]). The writing, V1 to V4 and V11, which compares every
//! stored audit instant, read back, with the legacy value, are the shared
//! [`TableWriter`]'s. A page names no file, so V7 looks only for the files of
//! its body's inline images.
//!
//! In this order, before a row is written:
//!
//! 1. **The assertions** on `template`, `extras` and `deleted_at`, over every
//!    page, when the rows are decoded ([`decode`]) and so before the first
//!    table of the run is written. A page that breaks one stops both modes
//!    (§4.2, §6.10).
//! 2. **D10** (§8.1): the pages that neither an item of the legacy menu nor
//!    the website's own templates link to go on the sign-off sheet; one that a
//!    signed `[[page_hidden]]` entry lists is imported as hidden, and every
//!    other page as published. The links are read from the same rows of the
//!    legacy menu that the menu step then imports ([`super::menu_items`]).
//! 3. **The bodies**: normalised, reported and reviewed (N7).
//! 4. **The rules of the row**: a title that a save would refuse, a slug that
//!    is no address or that several pages have, and a body that the
//!    normaliser refuses. `apply` stops at the first such row, and a dry run
//!    lists every one (ADR 0047 §2).
//! 5. **The inline images** of the bodies become files (§7.1 N4), once every
//!    rule has judged the rows.
//!
//! A page whose body the normaliser changed gets an `import_original`
//! revision with the legacy bytes before its `import` one (§5.4, decision
//! 19). The importer never makes a `content_text` of a page: a page has no
//! search text (ADR 0020 §2).

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result};
use sea_orm::ActiveValue::{NotSet, Set};

use super::{
    bodies::{BodyImport, NormalisedBodies, SourceBody},
    menu_items,
    row::{LegacyRow, Unread, decoded, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter, TimesPlan},
};
use crate::{
    domain::{
        import_mysql::{
            defects::DefectDetector,
            pages::{
                DIGESTS, HiddenPages, LEGACY_TABLE, LegacyPage, MenuLink, MenuLinks, PageFacts,
                SharedSlugs, TIME_COLUMNS, Unlinked, check_dropped_columns,
            },
            report::ReportParts,
            source_tables::SourceTable,
            times::ExpectedTimes,
        },
        rich_text::integrity::ContentEntity,
    },
    models::pages,
};

/// The columns of `pages` that the step reads, all of them.
pub const COLUMNS: [&str; 10] = [
    "id",
    "template",
    "name",
    "title",
    "slug",
    "content",
    "extras",
    "created_at",
    "updated_at",
    "deleted_at",
];

/// The legacy pages, decoded, with what the legacy menu links to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePages {
    /// The pages, in id order.
    pub pages: Vec<LegacyPage>,
    /// What the live items of the legacy menu link to, for D10.
    pub menu: MenuLinks,
}

/// Decodes the rows of `pages`, in id order, checks the assertions of
/// data-migration.md §6.10 on all of them, and reads the links of the legacy
/// menu, with what the session read of `pages`, which V1 and V2 compare the
/// target's `pages` with.
///
/// - `read`: what the source session read.
///
/// # Errors
///
/// Every row of either table with a value that breaks a global rule (§5.3),
/// naming the row and its first such column ([`decoded`]), and, once every page
/// can be read, every page that breaks an assertion
/// ([`check_dropped_columns`]). No mode can import either, so the run stops
/// before a table is written. A zero `deleted_at` counts as NULL (§5.3).
pub fn decode(read: &SourceRead) -> Result<Decoded<SourcePages>, Unread> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    let pages = decoded(read.pages.iter().map(|row| {
        let row = LegacyRow::new(table, row, &["id"])?;
        Ok(LegacyPage {
            id: row.id("id")?,
            template: row.text("template")?,
            name: row.text("name")?,
            title: row.text("title")?,
            slug: row.text("slug")?,
            content: row.text("content")?,
            extras: row.json("extras")?,
            created_at: row.utc_datetime("created_at")?,
            updated_at: row.utc_datetime("updated_at")?,
            deleted_at: row.optional_instant("deleted_at")?,
        })
    }))
    .and_then(|pages| {
        check_dropped_columns(&pages).map_err(Error::msg)?;
        Ok(pages)
    });
    // No `?` between the tables: a bad page must not hide a bad menu item.
    let mut unread = Unread::default();
    let (pages, items) = (
        unread.keep(pages),
        unread.keep(menu_items::decode_items(read)),
    );
    let (Some(pages), Some(items)) = (pages, items) else {
        return Err(unread);
    };
    let links: Vec<MenuLink> = items
        .into_iter()
        .map(|item| MenuLink {
            kind: item.kind,
            link: item.link,
            page_id: item.page_id,
            trashed: item.deleted_at.is_some(),
        })
        .collect();
    Ok(Decoded {
        read: source_rows(table, &read.pages)?,
        rows: SourcePages {
            pages,
            menu: MenuLinks::new(&links),
        },
    })
}

/// Resolves D10, normalises the bodies and reviews them (N7), writes the
/// files of their inline images (N4), then writes the legacy pages into
/// `pages` and checks their values (V4), their times (V11) and their bodies
/// (V5, V6).
///
/// - `writer`: the run's table writer.
/// - `detector`: the run's defect detector, which judges every D10 entry and
///   every N7 instance against the resolution file and lists D10's pages.
/// - `source`: the decoded source rows, with what the session read of the
///   table ([`decode`]).
/// - `import`: the content write service, and where the files of the inline
///   images are written.
/// - `parts`: the run's report, which gains the D10 and N7 records, the
///   pages' parts about the bodies, their inline images and their checks, and
///   the table report of `pages`, also when the step fails.
///
/// # Errors
///
/// In `apply`, a D10 entry whose precondition does not hold or whose page is
/// gone or linked now, or the first N7 problem, before a page is written; a
/// body for which the sanitiser had no permit; in both modes, an inline image
/// whose path is taken and every other error of
/// [`super::inline_images::store`]; and every error of
/// [`TableWriter::write`] and of [`super::body_checks::BodiesToCheck::check`].
pub async fn import(
    writer: &TableWriter<'_>,
    detector: &DefectDetector<'_>,
    source: &Decoded<SourcePages>,
    import: BodyImport<'_>,
    parts: &mut ReportParts,
) -> Result<()> {
    let SourcePages { pages, menu } = &source.rows;
    let facts: Vec<PageFacts> = pages
        .iter()
        .map(|page| PageFacts::new(page, menu))
        .collect();
    let decisions = detector
        .run(&Unlinked, &facts, &mut parts.defects)
        .map_err(Error::msg)?;
    let hidden = HiddenPages::new(&decisions);

    let bodies = pages
        .iter()
        .map(|page| SourceBody {
            id: page.id,
            path: page.path(),
            source: Some(&page.content),
        })
        .collect();
    let NormalisedBodies {
        bodies,
        mut stored,
        to_check,
    } = import
        .normalise_and_review(ContentEntity::Pages, bodies, detector, parts)
        .await?;

    let slugs = SharedSlugs::new(pages);
    let mut table = EntityTable::new(source.read.clone(), &DIGESTS);
    table.resolved.extend(hidden.resolved());
    let mut expected = ExpectedTimes::new(&TIME_COLUMNS);
    for (page, body) in pages.iter().zip(&bodies) {
        let (imported, exempted) = match page.import(&slugs, &hidden) {
            Ok(imported) => imported,
            Err(refused) => {
                table.refuse(page.id, refused);
                continue;
            }
        };
        // After the other fields: the bodies' part of the report names every
        // refused body, so a row that breaks both rules shows both.
        if let Some(refused) = body.refusal() {
            table.refuse(page.id, refused);
            continue;
        }
        let content = stored.take(page.id).ok_or_else(|| {
            // Every body is stored or refused, and a page always has one.
            Error::Message(format!("the import lost the body of page {}", page.id))
        })?;
        table.exempted.extend(exempted);
        table.exempted.extend(body.exemption());
        let id = i64::from(page.id.get());
        expected
            .insert(id, page.expected_times().to_vec())
            .map_err(Error::msg)?;
        let columns = pages::ActiveModel {
            id: Set(id),
            title: Set(imported.title.clone()),
            slug: Set(imported.slug.clone()),
            internal_note: Set(imported.internal_note.clone()),
            // The content write service sets a body's columns below (ADR
            // 0013 §6).
            content: NotSet,
            content_policy: NotSet,
            content_mac: NotSet,
            // `extras.meta_description` is null on every page (§6.10).
            seo_description: Set(None),
            published: Set(imported.published),
            created_at: Set(page.created_at.fixed_offset()),
            updated_at: Set(page.updated_at.fixed_offset()),
            created_by: Set(None),
            updated_by: Set(None),
            deleted_at: Set(None),
            deleted_by: Set(None),
        };
        let row = EntityRow {
            id: page.id,
            expected: page
                .expected_cells(&imported, &stored.expected_body(page.id, &content))
                .into(),
            // For the row whose id the body's tag binds.
            row: content.page_columns(id, columns),
            snapshot: imported.revision_snapshot(content.html().to_owned()),
        };
        if body.is_rewritten() {
            table.add_rewritten(row, imported.revision_snapshot(page.content.clone()));
        } else {
            table.add(row);
        }
    }
    // Before the first row, and only once every rule of the step has judged
    // the rows (`super::bodies`, stage 4).
    stored.store_inline_images(import.options, table.has_refused(), parts)?;
    let times: TimesPlan<pages::Model> = TimesPlan {
        expected,
        found: stored_times,
    };
    writer.write(table, Some(times), &mut parts.tables).await?;
    to_check.check(writer.txn, import.options.mode, parts).await
}

/// The id of a row read back from `pages`, and its instants in the order of
/// `TIME_COLUMNS`, for V11.
fn stored_times(row: &pages::Model) -> (i64, Vec<Option<DateTime<Utc>>>) {
    (
        row.id,
        vec![Some(row.created_at.to_utc()), Some(row.updated_at.to_utc())],
    )
}
