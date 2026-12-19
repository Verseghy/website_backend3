//! The posts step (docs/design/data-migration.md §6.1): `posts` from the
//! legacy `posts_data`, without the bodies and the labels.
//!
//! The rules of a post are pure (`domain::import_mysql::posts`): the gallery
//! as an ordered array (SHR-16), the date as a Budapest midnight, the legacy
//! preview token kept and a missing one generated (POS-H05), and the
//! exemptions of §4.3. The writing, V1 to V4 and the check that every index
//! image and gallery file exists under `storage_root` (V7) are the shared
//! [`TableWriter`]'s.
//!
//! **A gallery of a shape that §6.1 does not know stops the run** in both
//! modes, when the rows are decoded ([`decode`]), before the first table is
//! written. Every other refusal is a rule of the target: the field rules that
//! the step checks, the form of a legacy preview token, and the table's
//! CHECKs, which refuse a published post without an author, a date or an
//! index image (D2, D3). A dry run lists every such row and goes on without
//! it; `apply` stops at the first (ADR 0047 §2).
//!
//! **D1 and D5 come first.** The step runs the two defect rules of a post's
//! date (`domain::import_mysql::post_dates`, §8.1) before it builds a row:
//! a post created before 2022-01-21 with a real date gets the day after it
//! (D1), a draft dated 1970-01-01 gets none, and a published post dated
//! 1970-01-01 the date that its entry gives, because a published post keeps
//! a date (D5; research: DECISIONS R53 (D233)). Each instance needs a
//! signed entry of the resolution file whose precondition, the source date
//! (for D5, on a post in the state the entry was signed in), still holds;
//! without one, a dry run applies the default above where there is one (a
//! published D5 post has none and keeps its source date in the rows that
//! the dry run rolls back), lists the post in the report and on the
//! sign-off sheet and fails at its end, while `apply` stops before `posts`
//! is written (ADR 0047). The posts that a resolution changed are named in
//! the table's `import` activity entry (§5.4).
//!
//! **What later steps add.** The bodies (`content`, `content_text`, N0-N9)
//! and the labels (`post_labels`, with D8's merges) have their own step;
//! until it is written, this step writes NULL as the body and `''` as its
//! search text, and the revision snapshots hold no label.
//!
//! **The revisions are written with the table.** `revisions` is append-only
//! (ADR 0011 §5: no UPDATE, no TRUNCATE), and the writer appends every
//! post's `import` revision as soon as it writes `posts`, before the
//! `post_labels` step runs. So no later step can amend a snapshot: D1 and D5
//! are decided before the rows are built, and the step that adds the labels
//! and the bodies gives this one what the snapshots need (the posts' label
//! ids after D8's merges, and each changed body's `import_original`
//! revision before its `import` one, §5.4) before `posts` is written.

use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    row::{LegacyRow, source_rows},
    session::SourceRead,
    writer::{Decoded, DigestPlan, EntityRow, EntityTable, TableWriter},
};
use crate::{
    domain::import_mysql::{
        defects::DefectDetector,
        digests::{DigestValue, ExpectedRows},
        post_dates::{EarlyDates, PostDates, PostDay, SentinelDates},
        posts::{DIGEST_COLUMNS, Gallery, LEGACY_TABLE, LegacyPost, PostColumns},
        report::ReportParts,
        source_tables::SourceTable,
    },
    models::posts,
};

/// The columns of `posts_data` that the step reads: every column but
/// `content`, the body, which its own step reads.
pub const COLUMNS: [&str; 13] = [
    "id",
    "title",
    "color",
    "description",
    "index_image",
    "author_id",
    "images",
    "date",
    "created_at",
    "updated_at",
    "featured",
    "published",
    "previewToken",
];

/// A legacy post, decoded, with its gallery as backend3 stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePost {
    /// The legacy row.
    pub post: LegacyPost,
    /// Its gallery, checked and ordered (`LegacyPost::gallery`).
    pub gallery: Gallery,
}

/// Decodes the rows of `posts_data`, in id order, each with its gallery, with
/// what the session read of the table, which V1 and V2 compare `posts` with.
///
/// - `read`: what the source session read.
///
/// # Errors
///
/// The first value that breaks a global rule (data-migration.md §5.3), or a
/// gallery of a shape that §6.1 does not know, naming the row and the
/// column. No mode can import either, so the run stops before a table is
/// written.
pub fn decode(read: &SourceRead) -> Result<Decoded<Vec<SourcePost>>> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    let rows = read
        .posts
        .iter()
        .map(|row| {
            let row = LegacyRow::new(table, row, &["id"])?;
            let post = LegacyPost {
                id: row.id("id")?,
                title: row.text("title")?,
                color: row.text("color")?,
                description: row.optional_text("description")?,
                index_image: row.optional_text("index_image")?,
                author_id: row.optional_reference("author_id")?,
                images: row.json("images")?,
                date: row.optional_date("date")?,
                created_at: row.utc_datetime("created_at")?,
                updated_at: row.utc_datetime("updated_at")?,
                featured: row.boolean("featured")?,
                published: row.boolean("published")?,
                preview_token: row.optional_text("previewToken")?,
            };
            let gallery = post.gallery().map_err(Error::msg)?;
            Ok(SourcePost { post, gallery })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Decoded {
        read: source_rows(table, &read.posts)?,
        rows,
    })
}

/// Resolves D1 and D5, then writes the legacy posts into `posts`.
///
/// - `writer`: the run's table writer.
/// - `detector`: the run's defect detector, which judges every D1 and D5
///   instance against the resolution file.
/// - `source`: the decoded source rows, with what the session read of the
///   table ([`decode`]).
/// - `new_token`: the generator of the preview token of a draft that has
///   none (`models::posts::new_preview_token`); a test hands in its own.
/// - `parts`: the run's report, which gains the D1 and D5 records and the
///   table report of `posts`, also when the step fails.
///
/// # Errors
///
/// In `apply`, the first D1 or D5 problem (an instance that no entry
/// covers, or an entry whose precondition does not hold), before anything
/// is written; and every error of [`TableWriter::write_with_digests`]. A
/// file that is missing is only recorded, and fails the run at its end, as
/// a D1 or D5 problem of a dry run does (`ReportParts::conclude`).
pub async fn import(
    writer: &TableWriter<'_>,
    detector: &DefectDetector<'_>,
    source: &Decoded<Vec<SourcePost>>,
    mut new_token: impl FnMut() -> String,
    parts: &mut ReportParts,
) -> Result<()> {
    // Decided before a row is built: the revision that the writer appends
    // with each row cannot be amended (the module documentation).
    let days: Vec<PostDay> = source
        .rows
        .iter()
        .map(|row| PostDay::from(&row.post))
        .collect();
    let early = detector
        .run(&EarlyDates, &days, &mut parts.defects)
        .map_err(Error::msg)?;
    let sentinels = detector
        .run(&SentinelDates, &days, &mut parts.defects)
        .map_err(Error::msg)?;
    let dates = PostDates::new(&early, &sentinels);

    let mut table = EntityTable::new(source.read.clone());
    table.resolved.extend(dates.resolved());
    let mut expected = ExpectedRows::new(&DIGEST_COLUMNS);
    for SourcePost { post, gallery } in &source.rows {
        let (imported, exempted) = match post.import(gallery.clone(), &dates, &mut new_token) {
            Ok(imported) => imported,
            Err(refused) => {
                table.refuse(post.id, refused);
                continue;
            }
        };
        table.exempted.extend(exempted);
        expected
            .insert(post.id.get().into(), post.expected_cells(&imported))
            .map_err(Error::msg)?;
        table.add(EntityRow {
            id: post.id,
            row: posts::ActiveModel {
                id: Set(post.id.get().into()),
                title: Set(imported.title.clone()),
                color: Set(imported.color.clone()),
                description: Set(imported.description.clone()),
                // The body and its search text come with their own step
                // (data-migration.md §7, ADR 0020).
                content: Set(None),
                content_text: Set(String::new()),
                // Only the content write service sets these, with the body
                // (ADR 0013 §6).
                content_policy: Set(None),
                content_mac: Set(None),
                index_image: Set(imported.index_image.clone()),
                author_id: Set(imported.author_id),
                images: Set(imported.gallery.to_json()),
                date: Set(imported.midnight.map(|midnight| midnight.fixed_offset())),
                featured: Set(imported.featured),
                published: Set(imported.published),
                preview_token: Set(imported.preview_token.as_str().to_owned()),
                // Reserved for scheduled publishing, which release 1 leaves
                // off: NULL on every row (ADR 0018 §1.6, §6.1).
                publish_at: Set(None),
                created_at: Set(imported.created_at.fixed_offset()),
                updated_at: Set(imported.updated_at.fixed_offset()),
                created_by: Set(None),
                updated_by: Set(None),
                deleted_at: Set(None),
                deleted_by: Set(None),
            },
            // No label yet: `post_labels` is still empty, so the snapshot
            // matches the row. The revision cannot be amended later (the
            // module documentation), so the step that writes `post_labels`
            // hands the label ids in here.
            snapshot: imported.revision_snapshot(Vec::new()),
        });
    }
    let digests: DigestPlan<posts::Model> = DigestPlan {
        expected,
        found: found_values,
    };
    writer
        .write_with_digests(table, digests, &mut parts.tables)
        .await
}

/// The id of a row read back from `posts`, and its values in the order of
/// `DIGEST_COLUMNS`, for V4.
fn found_values(row: &posts::Model) -> (i64, Vec<DigestValue>) {
    let columns = PostColumns {
        title: &row.title,
        color: &row.color,
        description: row.description.as_deref(),
        index_image: row.index_image.as_deref(),
        author_id: row.author_id,
        images: &row.images,
        date: row.date.map(|midnight| midnight.to_utc()),
        featured: row.featured,
        published: row.published,
        preview_token: &row.preview_token,
        created_at: row.created_at.to_utc(),
        updated_at: row.updated_at.to_utc(),
    };
    (row.id, columns.values().to_vec())
}
