//! The posts step (docs/design/data-migration.md §6.1, §7): `posts` from the
//! legacy `posts_data`, with the bodies brought to their fixed point.
//!
//! The rules of a post are pure (`domain::import_mysql::posts`): the gallery
//! as an ordered array (SHR-16), the date as a Budapest midnight, the legacy
//! preview token kept and a missing one generated (POS-H05), a title without
//! an HTML tag, and the exemptions of §4.3. The writing, V1 to V4, the
//! check that every index image and gallery file exists under
//! `storage_root` (V7) and V11 over the post's date and audit instants are the
//! shared [`TableWriter`]'s.
//!
//! **A gallery of a shape that §6.1 does not know stops the run** in both
//! modes, when the rows are decoded ([`decode`]), before the first table is
//! written. Every other refusal is a rule of the target: the field rules that
//! the step checks, the form of a legacy preview token, a body that the
//! normaliser refuses, an author chosen by D2 who is not in `authors`, and the
//! table's CHECKs, which refuse a published post without a date. A dry run
//! lists every such row and goes on without it; `apply` stops at the first
//! (ADR 0047 §2).
//!
//! **D2 comes before the authors, D3 with the dates.** A published post
//! without an author or an index image is a defect, not a refused row
//! (`domain::import_mysql::published_posts`, §8.1; parity POS-H12, POS-H13).
//! [`choose_authors`] runs D2's rule before `authors` is written, because the
//! generic author may have to be added there, and this step writes the author
//! that it chose ([`PostReferences::authors`]). D3 has nothing to apply:
//! `apply` stops at a published post without an index image, before `posts` is
//! written, and a dry run, which has no default for it, leaves the row out.
//! It does so itself, before the CHECK would, so that the run counts one
//! problem and not two (`TargetRule::OpenDefect`). The post's links are then
//! refused by their foreign key, as those of every row that is left out. An
//! index image that the editors set as signed is an ordinary value: V7 finds
//! its file.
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
//! **Then the bodies**, with [`BodyImport`], which the pages step shares
//! ([`super::bodies`]): every body that is not NULL goes through the content
//! write service, with its search text (ADR 0020 §2). The normaliser ends
//! with N9's fixed-point checks, and a body that fails them is refused, so a
//! run that commits has tagged every body and one that meets a failing body
//! commits nothing (editor.md §13, P7 (f)). What the outcomes mean, D4, N7
//! and the report's part, is `domain::import_mysql::bodies`'. All bodies are
//! done before the first row is written, so that a dry run lists them all
//! and `apply` stops at N7 with `posts` still empty, and so are the files of
//! their inline images (§7.1 N4). Once the table is written, every body is read
//! back for V5 and V6 ([`super::body_checks`]).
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

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    bodies::{BodyImport, NormalisedBodies, SourceBody},
    row::{LegacyRow, Unread, decoded, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter, TimesPlan},
};
use crate::{
    domain::{
        import_mysql::{
            defects::{DefectDetector, DefectId, PublicPath},
            labels::PostLinks,
            post_dates::{EarlyDates, PostDates, PostDay, SentinelDates, SignedDates},
            posts::{DIGESTS, Gallery, ImportedPost, LEGACY_TABLE, LegacyPost, TIME_COLUMNS},
            published_posts::{
                ChosenAuthors, INDEX_IMAGE_CHECK, MissingAuthors, MissingIndexImages, PostAuthors,
                PostNeeds, posts_without_image,
            },
            report::ReportParts,
            source_tables::SourceTable,
            tables::TargetRule,
            times::ExpectedTimes,
        },
        rich_text::integrity::ContentEntity,
    },
    models::posts,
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
/// Every row with a value that breaks a global rule (data-migration.md §5.3),
/// naming the row and its first such column ([`decoded`]), or with a gallery of
/// a shape that §6.1 does not know. No mode can import either, so the run stops
/// before a table is written.
pub fn decode(read: &SourceRead) -> Result<Decoded<Vec<SourcePost>>, Unread> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    let rows = decoded(read.posts.iter().map(|row| {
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
    }))?;
    Ok(Decoded {
        read: source_rows(table, &read.posts)?,
        rows,
    })
}

/// What the steps before this one settled about the rows that a post refers
/// to.
#[derive(Debug, Clone, Copy)]
pub struct PostReferences<'a> {
    /// The posts' labels after D8, for the revision snapshots.
    pub links: &'a PostLinks,
    /// The authors that D2 gives the posts it found ([`choose_authors`]), by
    /// the ids that the authors step wrote.
    pub authors: &'a PostAuthors,
}

/// What D2 and D3 read of the decoded posts.
fn needs(source: &[SourcePost]) -> Vec<PostNeeds> {
    source
        .iter()
        .map(|row| PostNeeds::from(&row.post))
        .collect()
}

/// Runs D2 over the posts: which author each published post without one gets.
/// Called before the authors step, which adds the generic author if one of
/// them needs it (the module documentation).
///
/// - `detector`: the run's defect detector.
/// - `source`: the decoded source rows ([`decode`]).
/// - `parts`: the run's report, which gains the D2 records, also when it
///   fails.
///
/// # Errors
///
/// In `apply`, the first D2 problem: a published post without an author that
/// no entry covers, or an entry for a post that is no instance.
pub fn choose_authors(
    detector: &DefectDetector<'_>,
    source: &[SourcePost],
    parts: &mut ReportParts,
) -> Result<ChosenAuthors> {
    detector
        .run(&MissingAuthors, &needs(source), &mut parts.defects)
        .map(|decisions| ChosenAuthors::new(&decisions))
        .map_err(Error::msg)
}

/// Runs D1 and D5 over the posts: the day that each of them is imported with.
///
/// - `detector`: the run's defect detector.
/// - `source`: the decoded source rows.
/// - `parts`: the run's report, which gains the records of both rules.
fn resolve_dates(
    detector: &DefectDetector<'_>,
    source: &[SourcePost],
    parts: &mut ReportParts,
) -> Result<PostDates> {
    let days: Vec<PostDay> = source.iter().map(|row| PostDay::from(&row.post)).collect();
    let early = detector
        .run(&EarlyDates, &days, &mut parts.defects)
        .map_err(Error::msg)?;
    let sentinels = detector
        .run(&SentinelDates, &days, &mut parts.defects)
        .map_err(Error::msg)?;
    Ok(PostDates::new(&early, &sentinels))
}

/// The row of `imported`, without a body: NULL is kept (D4), with no search
/// text, no policy and no tag. For a post with a body, the content write
/// service sets those four columns.
///
/// - `id`: the post's id.
/// - `imported`: the values that the import gives the post.
fn columns_without_body(id: i64, imported: &ImportedPost) -> posts::ActiveModel {
    posts::ActiveModel {
        id: Set(id),
        title: Set(imported.title.clone()),
        color: Set(imported.color.clone()),
        description: Set(imported.description.clone()),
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
        // Reserved for scheduled publishing, which release 1 leaves off:
        // NULL on every row (ADR 0018 §1.6, §6.1).
        publish_at: Set(None),
        created_at: Set(imported.created_at.fixed_offset()),
        updated_at: Set(imported.updated_at.fixed_offset()),
        created_by: Set(None),
        updated_by: Set(None),
        deleted_at: Set(None),
        deleted_by: Set(None),
    }
}

/// Resolves D1 and D5, checks D3, normalises the bodies and reviews them (D4,
/// N7), writes the files of their inline images (N4), then writes the legacy
/// posts into `posts` and checks the stored bodies (V5, V6).
///
/// - `writer`: the run's table writer.
/// - `detector`: the run's defect detector, which judges every D1, D5, D3 and
///   N7 instance against the resolution file and lists D4's.
/// - `source`: the decoded source rows, with what the session read of the
///   table ([`decode`]).
/// - `references`: the labels and the authors that the steps before settled.
/// - `import`: the content write service, and where the files of the inline
///   images are written.
/// - `new_token`: the generator of the preview token of a draft that has
///   none (`models::posts::new_preview_token`); a test hands in its own.
/// - `parts`: the run's report, which gains the D1, D5, D3, D4 and N7 records,
///   the bodies' part, the inline images' part, the table report of `posts`
///   and the part of the body checks, also when the step fails.
///
/// # Errors
///
/// In `apply`, the first D1, D5, D3 or N7 problem (an instance that no entry
/// covers, or an entry whose precondition does not hold), before anything
/// is written; a body for which the sanitiser had no permit; in both modes,
/// an inline image whose path is taken and every other error of
/// [`super::inline_images::store`]; and every error of [`TableWriter::write`]
/// and of [`super::body_checks::BodiesToCheck::check`]. A file that is missing
/// is only recorded, and fails the run at its end, as a D1, D5, D3 or N7
/// problem of a dry run does (`ReportParts::conclude`).
pub async fn import(
    writer: &TableWriter<'_>,
    detector: &DefectDetector<'_>,
    source: &Decoded<Vec<SourcePost>>,
    references: PostReferences<'_>,
    import: BodyImport<'_>,
    mut new_token: impl FnMut() -> String,
    parts: &mut ReportParts,
) -> Result<()> {
    // Decided before a row is built: the revisions that the writer appends
    // with each row cannot be amended (the module documentation).
    let dates = resolve_dates(detector, &source.rows, parts)?;
    let without_image = posts_without_image(
        &detector
            .run(
                &MissingIndexImages,
                &needs(&source.rows),
                &mut parts.defects,
            )
            .map_err(Error::msg)?,
    );
    let PostReferences { links, authors } = references;

    let bodies = source
        .rows
        .iter()
        .map(|SourcePost { post, .. }| SourceBody {
            id: post.id,
            // The live site shows a draft only through its preview link.
            path: post.published.then_some(PublicPath::Post(post.id)),
            source: post.content.as_deref(),
        })
        .collect();
    let NormalisedBodies {
        bodies,
        mut stored,
        to_check,
    } = import
        .normalise_and_review(ContentEntity::Posts, bodies, detector, parts)
        .await?;

    let mut table = EntityTable::new(source.read.clone(), &DIGESTS);
    table.resolved.extend(dates.resolved());
    let with_author = authors.resolved();
    if !with_author.is_empty() {
        table.resolved.insert(DefectId::D2, with_author);
    }
    // For V11, from the legacy rows and the signed entries: `dates` is what
    // the check is there to judge.
    let signed = SignedDates::new(&detector.file().post_sentinel_date);
    let mut times = ExpectedTimes::new(&TIME_COLUMNS);
    for (SourcePost { post, gallery }, body) in source.rows.iter().zip(&bodies) {
        let (imported, exempted) =
            match post.import(gallery.clone(), &dates, authors, &mut new_token) {
                Ok(imported) => imported,
                Err(refused) => {
                    table.refuse(post.id, refused);
                    continue;
                }
            };
        // After the other fields: the bodies' part of the report names every
        // refused body, so a row that breaks both rules shows both.
        if let Some(refused) = body.refusal() {
            table.refuse(post.id, refused);
            continue;
        }
        // Last of all: D3's problem is reported already, so a row that breaks
        // another rule too shows that one here.
        if without_image.contains(&post.id) {
            table.refuse(
                post.id,
                TargetRule::OpenDefect {
                    defect: DefectId::D3,
                    constraint: INDEX_IMAGE_CHECK,
                },
            );
            continue;
        }
        table.exempted.extend(exempted);
        table.exempted.extend(body.exemption());
        let id = i64::from(post.id.get());
        times
            .insert(id, post.expected_times(&signed))
            .map_err(Error::msg)?;
        let columns = columns_without_body(id, &imported);
        let content = stored.take(post.id);
        let expected_body = content
            .as_ref()
            .map(|content| stored.expected_body(post.id, content));
        let expected = post
            .expected_cells(&imported, expected_body.as_ref())
            .into();
        let row = EntityRow {
            id: post.id,
            // Only the content write service sets a body's columns (ADR 0013
            // §6), for the row whose id its tag binds.
            row: match &content {
                Some(content) => content.post_columns(id, columns),
                None => columns,
            },
            snapshot: imported.revision_snapshot(
                links.label_ids(id),
                content.as_ref().map(|content| content.html().to_owned()),
            ),
            expected,
        };
        if body.is_rewritten() {
            let original = imported.revision_snapshot(links.label_ids(id), post.content.clone());
            table.add_rewritten(row, original);
        } else {
            table.add(row);
        }
    }
    // Before the first row, and only once every rule of the step has judged
    // the rows (`super::bodies`, stage 4).
    stored.store_inline_images(import.options, table.has_refused(), parts)?;
    let times: TimesPlan<posts::Model> = TimesPlan {
        expected: times,
        found: stored_times,
    };
    writer.write(table, Some(times), &mut parts.tables).await?;
    to_check.check(writer.txn, import.options.mode, parts).await
}

/// The id of a row read back from `posts`, and its instants in the order of
/// `TIME_COLUMNS`, for V11. A draft may have no date.
fn stored_times(row: &posts::Model) -> (i64, Vec<Option<DateTime<Utc>>>) {
    (
        row.id,
        vec![
            row.date.map(|date| date.to_utc()),
            Some(row.created_at.to_utc()),
            Some(row.updated_at.to_utc()),
        ],
    )
}
