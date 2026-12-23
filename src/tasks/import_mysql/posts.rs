//! The posts step (docs/design/data-migration.md §6.1, §7): `posts` from the
//! legacy `posts_data`, with the bodies brought to their fixed point.
//!
//! The rules of a post are pure (`domain::import_mysql::posts`): the gallery
//! as an ordered array (SHR-16), the date as a Budapest midnight, the legacy
//! preview token kept and a missing one generated (POS-H05), a title without
//! an HTML tag, and the exemptions of §4.3. The writing, V1 to V4 and the
//! check that every index image and gallery file exists under
//! `storage_root` (V7) are the shared [`TableWriter`]'s.
//!
//! **A gallery of a shape that §6.1 does not know stops the run** in both
//! modes, when the rows are decoded ([`decode`]), before the first table is
//! written. Every other refusal is a rule of the target: the field rules that
//! the step checks, the form of a legacy preview token, a body that the
//! normaliser refuses, and the table's CHECKs, which refuse a published post
//! without an author, a date or an index image (D2, D3). A dry run lists
//! every such row and goes on without it; `apply` stops at the first (ADR
//! 0047 §2).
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
//! **Then the bodies.** Every body that is not NULL goes through the content
//! write service ([`ContentSanitising::renormalise_legacy`]), as in
//! `content_normalize`: the normaliser and the sanitiser on a blocking
//! thread, then the body with its search text (ADR 0020 §2), its policy and
//! its integrity tag. So an imported body is stored as an admin save stores
//! one: it is served verbatim at once, and `content_normalize` finds nothing
//! to do after an import (V13). The normaliser ends with N9's fixed-point
//! checks, and a body that fails them is refused, so a run that commits has
//! tagged every body and one that meets a failing body commits nothing
//! (editor.md §13, P7 (f)). What the outcomes mean, D4, N7 and the report's
//! part, is `domain::import_mysql::post_bodies`'. All bodies are done before
//! the first row is written, so that a dry run lists them all and `apply`
//! stops at N7 with `posts` still empty.
//!
//! **Then the inline images.** Only an import may turn a `data:` image into a
//! file, so this is where the service plans them (§7.1 N4), each in the
//! folder of its post, whose id is the legacy one. [`super::inline_images`]
//! writes them after every rule of the step has judged the rows and before
//! the first row is written, so that a run which stops at a rule leaves no
//! file behind, and a committed body never names a file that is not there. A
//! dry run writes them into a temporary folder instead (§4.3, §11.1).
//!
//! **The revisions are written with the table.** `revisions` is append-only
//! (ADR 0011 §5: no UPDATE, no TRUNCATE), and the writer appends every
//! post's revisions as soon as it writes `posts`, before the `post_labels`
//! step runs. So no later step can amend a snapshot, and this one has all it
//! needs before it writes: the dates after D1 and D5, the body, and the ids
//! of the post's labels after D8's merges ([`PostLinks`], which
//! [`super::post_labels`] writes afterwards). A post whose body changed gets
//! an `import_original` revision with the legacy bytes before its `import`
//! one (§5.4, decision 19: "original kept as a revision").

use std::{collections::BTreeMap, num::NonZeroU32};

use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    inline_images,
    row::{LegacyRow, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter},
};
use crate::{
    domain::{
        import_mysql::{
            defects::DefectDetector,
            inline_images::InlineImagesPart,
            labels::PostLinks,
            options::{ImportOptions, Mode},
            post_bodies::{BodiesPart, BodyOutcome, PostBody, review},
            post_dates::{EarlyDates, PostDates, PostDay, SentinelDates},
            posts::{DIGESTS, Gallery, ImportedBody, LEGACY_TABLE, LegacyPost},
            report::ReportParts,
            source_tables::SourceTable,
        },
        normalise::InlineImage,
        posts::PostRevision,
        revision::RevisionSnapshot as _,
        rich_text::{integrity::ContentEntity, policy::POLICY_VERSION},
    },
    models::{
        content::{ContentSanitising, Renormalised, StoredContent},
        posts,
    },
};

/// The columns of `posts_data` that the step reads, all of them.
pub const COLUMNS: [&str; 14] = [
    "id",
    "title",
    "color",
    "description",
    "content",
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
                content: row.optional_text("content")?,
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

/// What became of the bodies of the legacy posts.
struct NormalisedBodies<'a> {
    /// Every post, in the order of the source rows, with its body's outcome.
    bodies: Vec<PostBody<'a>>,
    /// What to store for each body that the normaliser did not refuse, by
    /// post.
    stored: BTreeMap<NonZeroU32, StoredContent>,
    /// The files that the inline images of these bodies become, in the order
    /// of the source rows. They hold the decoded pictures, which take no more
    /// room than their addresses in the source rows, three quarters of it in
    /// base64.
    inline_images: Vec<InlineImage>,
}

/// Brings the body of every post of `rows` to its fixed point, one after the
/// other: each runs on a blocking thread under one of the sanitiser's
/// permits, and the process that runs the import serves nothing else.
///
/// - `content`: the content write service.
/// - `rows`: the decoded posts.
///
/// # Errors
///
/// No permit was free in time, or the run panicked. A body that the
/// normaliser refuses is an outcome, not an error.
async fn normalise_bodies<'a>(
    content: &ContentSanitising,
    rows: &'a [SourcePost],
) -> Result<NormalisedBodies<'a>> {
    let mut bodies = Vec::with_capacity(rows.len());
    let mut stored = BTreeMap::new();
    let mut inline_images = Vec::new();
    for SourcePost { post, .. } in rows {
        let source = post.content.as_deref();
        let outcome = match source {
            None => BodyOutcome::NoBody,
            Some(source) => {
                let normalised = content
                    .renormalise_legacy(
                        ContentEntity::Posts,
                        post.id.get().into(),
                        source.to_owned(),
                    )
                    .await?
                    .map_err(|busy| {
                        Error::Message(format!(
                            "the import stopped at the body of post {}: {busy}",
                            post.id
                        ))
                    })?;
                match normalised {
                    Renormalised::Refused(refusal) => BodyOutcome::Refused(refusal),
                    Renormalised::Settled(body) => {
                        let changed = body.stored.html() != source;
                        stored.insert(post.id, body.stored);
                        inline_images.extend(body.inline_images);
                        BodyOutcome::Normalised {
                            changed,
                            report: body.report,
                        }
                    }
                }
            }
        };
        bodies.push(PostBody {
            id: post.id,
            published: post.published,
            source,
            outcome,
        });
    }
    Ok(NormalisedBodies {
        bodies,
        stored,
        inline_images,
    })
}

/// Normalises the bodies of `rows`, puts what became of them into the report
/// and reviews them (D4, N7).
///
/// - `content`: the content write service.
/// - `detector`: the run's defect detector.
/// - `rows`: the decoded posts.
/// - `parts`: the run's report, which gains the bodies' part, the inline
///   images' part and the D4 and N7 records.
///
/// # Errors
///
/// Those of [`normalise_bodies`], and in `apply` the first N7 problem.
async fn normalise_and_review<'a>(
    content: &ContentSanitising,
    detector: &DefectDetector<'_>,
    rows: &'a [SourcePost],
    parts: &mut ReportParts,
) -> Result<NormalisedBodies<'a>> {
    let normalised = normalise_bodies(content, rows).await?;
    // In the report before the review, so that a run which N7 stops still
    // shows every body's rule hits and every planned file.
    let mut reported = BodiesPart::new(PostRevision::ENTITY_TYPE, &normalised.bodies);
    parts.inline_images = Some(InlineImagesPart::new(&normalised.inline_images));
    let reviewed = review(detector, &normalised.bodies, &mut parts.defects);
    reported.n7 = reviewed.as_ref().ok().cloned();
    parts.bodies.push(reported);
    reviewed.map_err(Error::msg)?;
    Ok(normalised)
}

/// Writes the files of the bodies' inline images and runs V7 on them
/// ([`inline_images::store`]), with V7's outcome in the report, also when it
/// fails.
///
/// - `options`: the run's validated arguments, which say where.
/// - `images`: the planned files; the pictures are freed afterwards.
/// - `parts`: the run's report.
///
/// # Errors
///
/// Those of [`inline_images::store`].
fn store_inline_images(
    options: &ImportOptions,
    images: Vec<InlineImage>,
    parts: &mut ReportParts,
) -> Result<()> {
    let part = parts
        .inline_images
        .get_or_insert_with(|| InlineImagesPart::new(&images));
    let stored = inline_images::store(
        options.mode,
        &options.storage_root,
        &options.report,
        &images,
        part,
    );
    drop(images);
    stored
}

/// What the step needs for the bodies of the posts.
#[derive(Debug, Clone, Copy)]
pub struct BodyImport<'a> {
    /// The content write service, which makes the columns of each body, its
    /// integrity tag included.
    pub content: &'a ContentSanitising,
    /// The run's validated arguments: the mode, `storage_root` and the report
    /// directory say where the files of the inline images are written
    /// ([`inline_images::store`]).
    pub options: &'a ImportOptions,
}

/// Resolves D1 and D5, normalises the bodies and reviews them (D4, N7),
/// writes the files of their inline images (N4), then writes the legacy posts
/// into `posts`.
///
/// - `writer`: the run's table writer.
/// - `detector`: the run's defect detector, which judges every D1, D5 and N7
///   instance against the resolution file and lists D4's.
/// - `source`: the decoded source rows, with what the session read of the
///   table ([`decode`]).
/// - `links`: the posts' labels after D8, for the revision snapshots.
/// - `import`: the content write service, and where the files of the inline
///   images are written.
/// - `new_token`: the generator of the preview token of a draft that has
///   none (`models::posts::new_preview_token`); a test hands in its own.
/// - `parts`: the run's report, which gains the D1, D5, D4 and N7 records,
///   the bodies' part, the inline images' part and the table report of
///   `posts`, also when the step fails.
///
/// # Errors
///
/// In `apply`, the first D1, D5 or N7 problem (an instance that no entry
/// covers, or an entry whose precondition does not hold), before anything
/// is written; a body for which the sanitiser had no permit; in both modes,
/// an inline image whose path is taken and every other error of
/// [`inline_images::store`]; and every error of [`TableWriter::write`]. A
/// file that is missing is only
/// recorded, and fails the run at its end, as a D1, D5 or N7 problem of a
/// dry run does (`ReportParts::conclude`).
pub async fn import(
    writer: &TableWriter<'_>,
    detector: &DefectDetector<'_>,
    source: &Decoded<Vec<SourcePost>>,
    links: &PostLinks,
    import: BodyImport<'_>,
    mut new_token: impl FnMut() -> String,
    parts: &mut ReportParts,
) -> Result<()> {
    // Decided before a row is built: the revisions that the writer appends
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

    let NormalisedBodies {
        bodies,
        mut stored,
        inline_images,
    } = normalise_and_review(import.content, detector, &source.rows, parts).await?;

    let mut table = EntityTable::new(source.read.clone(), &DIGESTS);
    table.resolved.extend(dates.resolved());
    let mut any_refused = false;
    for (SourcePost { post, gallery }, body) in source.rows.iter().zip(&bodies) {
        let (imported, exempted) = match post.import(gallery.clone(), &dates, &mut new_token) {
            Ok(imported) => imported,
            Err(refused) => {
                table.refuse(post.id, refused);
                any_refused = true;
                continue;
            }
        };
        // After the other fields: the bodies' part of the report names every
        // refused body, so a row that breaks both rules shows both.
        if let Some(refused) = body.refusal() {
            table.refuse(post.id, refused);
            any_refused = true;
            continue;
        }
        table.exempted.extend(exempted);
        table.exempted.extend(body.exemption());
        let id = i64::from(post.id.get());
        let columns = posts::ActiveModel {
            id: Set(id),
            title: Set(imported.title.clone()),
            color: Set(imported.color.clone()),
            description: Set(imported.description.clone()),
            // A post without a body: NULL is kept (D4), with no search text,
            // no policy and no tag. A body sets the four columns below.
            content: Set(None),
            content_text: Set(String::new()),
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
        };
        let stored = stored.remove(&post.id);
        let stored_body = stored.as_ref().map(|stored| ImportedBody {
            html: stored.html(),
            text: stored.text(),
            policy: POLICY_VERSION,
            tag: stored.tag(ContentEntity::Posts, id),
        });
        let expected = post.expected_cells(&imported, stored_body.as_ref()).into();
        let row = EntityRow {
            id: post.id,
            // Only the content write service sets a body's columns (ADR 0013
            // §6), for the row whose id its tag binds.
            row: match &stored {
                Some(stored) => stored.post_columns(id, columns),
                None => columns,
            },
            snapshot: imported.revision_snapshot(
                links.label_ids(id),
                stored.as_ref().map(|stored| stored.html().to_owned()),
            ),
            expected,
        };
        if matches!(body.outcome, BodyOutcome::Normalised { changed: true, .. }) {
            let original = imported.revision_snapshot(links.label_ids(id), post.content.clone());
            table.add_rewritten(row, original);
        } else {
            table.add(row);
        }
    }
    // The writer stops `apply` at a refused row, so such a run leaves no file
    // behind. Of the rules, only the table's CHECKs come later.
    if import.options.mode == Mode::DryRun || !any_refused {
        store_inline_images(import.options, inline_images, parts)?;
    }
    writer.write(table, None, &mut parts.tables).await
}
