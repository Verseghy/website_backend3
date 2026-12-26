//! The inline `data:` images of the legacy bodies as files
//! (data-migration.md §7.1 N4, §4.2, §4.3, §10 V7, §11.1 to §11.3, parity
//! POS-C05 and PLT-27).
//!
//! - The file writer alone (`tasks::import_mysql::inline_images::store`):
//!   the bytes and the modes, a second run, a dry run that leaves nothing
//!   behind, and everything that can be at a file's path instead of it.
//! - The whole import: the stored bodies, the files, the report of both
//!   modes, `content_normalize` afterwards (V13), a run that is rolled back
//!   after it wrote the files, and the refusals.
//!
//! The pictures are made for these tests: a few coloured pixels each.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink},
    path::{Path, PathBuf},
};

use backend3::{
    domain::{
        image_optimise::Dimensions,
        import_mysql::{
            inline_images::InlineImagesPart, options::Mode, resolutions::FileDigest,
            tables::CheckOutcome,
        },
        normalise::InlineImage,
        posts::PostRevision,
        rich_text::integrity::ContentEntity,
    },
    models::{posts, revisions},
    tasks::import_mysql::inline_images::{TEMPORARY_FOLDER, store},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use loco_rs::app::AppContext;
use rustix::fs::{CWD, FileType, Mode as FileMode, mknodat};
use sea_orm::EntityTrait;
use serde_json::{Value, json};

use super::{
    import_mysql::{Paths, Run, run_reported, start, with_source},
    import_post_bodies::{
        INDEX_IMAGE, assert_content_normalize_finds_nothing, assert_nothing_written, posts_sql,
    },
    legacy_rows::with_legacy_rows,
};
use crate::support::{ScratchDir, with_app_at};

/// A PNG of 2×2 px.
pub(super) const SQUARE: &[u8] =
    b"\x89PNG\x0d\x0a\x1a\x0a\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x02\x08\x02\0\0\0\xfd\xd4\x9as\0\0\
    \0\x0fIDATx\xdac`hh\0!\x08\x05\0\x1a\x0e\x04\x01B\x97\xe6y\0\0\0\0IEND\xaeB`\x82";

/// A PNG of 3×1 px.
pub(super) const STRIPE: &[u8] =
    b"\x89PNG\x0d\x0a\x1a\x0a\0\0\0\x0dIHDR\0\0\0\x03\0\0\0\x01\x08\x02\0\0\0\x94\x82\x83\xe3\
    \0\0\0\x0dIDATx\xdac8!'\x07A\0\x11D\x03\x0d\x0b\xa9.\x1b\0\0\0\0IEND\xaeB`\x82";

/// A GIF of 1×1 px, as a paste leaves one behind.
pub(super) const PIXEL: &[u8] =
    b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff!\xf9\x04\x01\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\
    \x02\x01D\0;";

/// The base64 of `picture`, as a `data:` address holds it. It is made here
/// and not written down, because a long base64 literal in a test reads as a
/// committed key (`tests/boot/published_keys.rs`).
pub(super) fn base64(picture: &[u8]) -> String {
    STANDARD.encode(picture)
}

/// A planned file at `path` with `bytes`; the writer does not look at the
/// picture.
fn planned(path: &str, bytes: &[u8]) -> InlineImage {
    InlineImage {
        path: path.to_owned(),
        bytes: bytes.to_vec(),
        sha256: FileDigest::of(bytes).0,
        dimensions: Dimensions::new(2, 2).expect("a size"),
    }
}

/// Two files of post 91 and one of post 92.
fn three_files() -> [InlineImage; 3] {
    [
        planned("uploads/posts/91/inline-1.jpg", b"first picture"),
        planned("uploads/posts/91/inline-2.png", b"second picture"),
        planned("uploads/posts/92/inline-1.png", b"third picture"),
    ]
}

/// The directories of one run of [`store`].
struct Folders {
    /// Holds both; removed when the test ends.
    root: ScratchDir,
}

impl Folders {
    fn new() -> Self {
        let root = ScratchDir::new("inline-images");
        fs::create_dir(root.path().join("storage")).expect("storage_root");
        fs::create_dir(root.path().join("report")).expect("report");
        Self { root }
    }

    fn storage(&self) -> PathBuf {
        self.root.path().join("storage")
    }

    fn report(&self) -> PathBuf {
        self.root.path().join("report")
    }

    /// Runs the writer; returns its error and V7's outcome.
    fn store(&self, mode: Mode, images: &[InlineImage]) -> (Option<String>, CheckOutcome) {
        let mut part = InlineImagesPart::new(ContentEntity::Posts, images);
        let result = store(mode, &self.storage(), &self.report(), images, &mut part);
        (result.err().map(|error| error.to_string()), part.v7)
    }
}

/// Everything below `root`, by path: a file with its bytes, a folder or
/// anything else without.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).expect("list a folder") {
            let path = entry.expect("an entry").path();
            let kind = fs::symlink_metadata(&path).expect("metadata").file_type();
            let bytes = kind.is_file().then(|| fs::read(&path).expect("a file"));
            if kind.is_dir() {
                folders.push(path.clone());
            }
            let below = path.strip_prefix(root).expect("below the root");
            found.insert(below.to_path_buf(), bytes);
        }
    }
    found
}

/// The files among [`tree`]'s entries, by path.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    tree(root)
        .into_iter()
        .filter_map(|(path, bytes)| Some((path.to_str().expect("UTF-8").to_owned(), bytes?)))
        .collect()
}

/// The permission bits of `path`.
fn mode_of(path: &Path) -> u32 {
    let metadata = fs::symlink_metadata(path).expect("metadata");
    metadata.permissions().mode() & 0o7777
}

/// ADR 0015 §3, data-migration.md §4.3: the files and folders have the modes
/// of an admin's upload, whatever the umask is, so that the media server can
/// read everything in the served tree alike; nothing but the files is left.
#[test]
fn apply_writes_every_file_for_the_media_server_to_read() {
    let folders = Folders::new();
    let images = three_files();
    // nextest runs each test in a process of its own, so no other test sees
    // the umask.
    let umask = rustix::process::umask(FileMode::from_raw_mode(0o077));
    let stored = folders.store(Mode::Apply, &images);
    rustix::process::umask(umask);
    assert_eq!(stored, (None, CheckOutcome::Passed));
    let storage = folders.storage();
    assert_eq!(
        files(&storage),
        images
            .iter()
            .map(|image| (image.path.clone(), image.bytes.clone()))
            .collect()
    );
    for image in &images {
        assert_eq!(mode_of(&storage.join(&image.path)), 0o644, "{}", image.path);
    }
    for folder in [
        "uploads",
        "uploads/posts",
        "uploads/posts/91",
        "uploads/posts/92",
    ] {
        assert_eq!(mode_of(&storage.join(folder)), 0o755, "{folder}");
    }
    assert!(tree(&folders.report()).is_empty());
}

/// data-migration.md §11.2: a second run, and a run after one that was cut
/// off between two files, find the same bytes and write only what is
/// missing.
#[test]
fn a_file_that_is_there_already_is_accepted_and_kept() {
    let folders = Folders::new();
    let images = three_files();
    assert_eq!(folders.store(Mode::Apply, &images[..2]).0, None);
    let inode = |image: &InlineImage| {
        fs::metadata(folders.storage().join(&image.path))
            .expect("the file")
            .ino()
    };
    let before = [inode(&images[0]), inode(&images[1])];
    for mode in [Mode::DryRun, Mode::Apply, Mode::Apply] {
        assert_eq!(
            folders.store(mode, &images),
            (None, CheckOutcome::Passed),
            "{mode:?}"
        );
        assert_eq!([inode(&images[0]), inode(&images[1])], before, "{mode:?}");
    }
    assert_eq!(files(&folders.storage()).len(), 3);
}

/// data-migration.md §11.1: not even an empty folder below `storage_root`,
/// and no picture in the report directory.
#[test]
fn a_dry_run_leaves_nothing_behind() {
    let folders = Folders::new();
    assert_eq!(
        folders.store(Mode::DryRun, &three_files()),
        (None, CheckOutcome::Passed)
    );
    assert!(tree(&folders.storage()).is_empty());
    assert!(tree(&folders.report()).is_empty());
}

#[test]
fn a_dry_run_that_cannot_make_its_temporary_folder_says_so() {
    let folders = Folders::new();
    let taken = folders.report().join(TEMPORARY_FOLDER);
    fs::write(&taken, "somebody's file").expect("a file");
    let (error, v7) = folders.store(Mode::DryRun, &three_files());
    let error = error.expect("refused");
    assert!(
        error.starts_with("the dry run cannot make its temporary folder "),
        "{error}"
    );
    assert_eq!(v7, CheckOutcome::NotRun);
    assert_eq!(fs::read(&taken).expect("kept"), b"somebody's file");
}

/// Bodies without an inline image need no folder and no storage root.
#[test]
fn no_image_writes_nothing_and_passes() {
    for mode in [Mode::DryRun, Mode::Apply] {
        let folders = Folders::new();
        assert_eq!(folders.store(mode, &[]), (None, CheckOutcome::Passed));
        // The storage root and the report directory themselves.
        assert_eq!(tree(folders.root.path()).len(), 2, "{mode:?}");
    }
}

/// The path of the picture of post 92 below `storage`, whose folder is made.
fn path_in_folder_92(storage: &Path) -> PathBuf {
    let folder = storage.join("uploads/posts/92");
    fs::create_dir_all(&folder).expect("folders");
    folder.join("inline-1.png")
}

/// data-migration.md §4.2: whatever else is at the path stops the run in both
/// modes, is named, and stays; no other file of the run is written. A
/// symbolic link is refused even when it leads to the same bytes, and nothing
/// is written through a linked folder.
#[test]
fn anything_else_at_a_path_stops_both_modes_before_a_file_is_written() {
    type Prepare = fn(&Path);
    let cases: [(&str, Prepare, &str); 8] = [
        (
            "other bytes of the same length",
            |storage| {
                fs::write(path_in_folder_92(storage), b"THIRD picture").expect("a file");
            },
            "a file with other bytes is there",
        ),
        (
            "the bytes and more",
            |storage| {
                fs::write(path_in_folder_92(storage), b"third picture!").expect("a file");
            },
            "a file with other bytes is there",
        ),
        (
            "a folder",
            |storage| {
                fs::create_dir(path_in_folder_92(storage)).expect("a folder");
            },
            "what is there is no regular file; a symbolic link does not count",
        ),
        (
            // Opening it to read would wait for a writer for ever.
            "a named pipe",
            |storage| {
                let mode = FileMode::from_raw_mode(0o600);
                mknodat(CWD, path_in_folder_92(storage), FileType::Fifo, mode, 0).expect("a pipe");
            },
            "what is there is no regular file; a symbolic link does not count",
        ),
        (
            "a link to the same bytes",
            |storage| {
                let same = storage.join("same.png");
                fs::write(&same, b"third picture").expect("a file");
                symlink(same, path_in_folder_92(storage)).expect("a link");
            },
            "what is there is no regular file; a symbolic link does not count",
        ),
        (
            "a linked record folder",
            |storage| {
                fs::create_dir_all(storage.join("uploads/posts")).expect("folders");
                fs::create_dir_all(storage.join("elsewhere")).expect("folders");
                symlink(storage.join("elsewhere"), storage.join("uploads/posts/92"))
                    .expect("a link");
            },
            "a folder of the path is a symbolic link or no folder",
        ),
        (
            "a dangling link in the place of `uploads`",
            |storage| {
                symlink(storage.join("nowhere"), storage.join("uploads")).expect("a link");
            },
            "a folder of the path is a symbolic link or no folder",
        ),
        (
            "a file in the place of a folder",
            |storage| {
                fs::create_dir_all(storage.join("uploads")).expect("folders");
                fs::write(storage.join("uploads/posts"), b"").expect("a file");
            },
            "a folder of the path is a symbolic link or no folder",
        ),
    ];
    for (case, prepare, problem) in cases {
        let folders = Folders::new();
        prepare(&folders.storage());
        let before = tree(&folders.storage());
        for mode in [Mode::DryRun, Mode::Apply] {
            let (error, v7) = folders.store(mode, &three_files());
            let error = error.unwrap_or_else(|| panic!("{case}, {mode:?}: refused"));
            assert!(
                error.starts_with("refusing to import: ")
                    && error.contains(&format!("\n- uploads/posts/92/inline-1.png: {problem}")),
                "{case}, {mode:?}: {error}"
            );
            assert!(!error.contains("picture"), "{case}, {mode:?}: {error}");
            assert_eq!(v7, CheckOutcome::NotRun, "{case}, {mode:?}");
            assert_eq!(tree(&folders.storage()), before, "{case}, {mode:?}");
            assert!(tree(&folders.report()).is_empty(), "{case}, {mode:?}");
        }
    }
}

/// data-migration.md §10, V7: a file that does not read back with the
/// SHA-256 of its picture stops the run in both modes and is named. Here the
/// digest is another picture's, as if the volume had changed the bytes after
/// they were written.
#[test]
fn a_file_that_does_not_read_back_fails_v7() {
    for mode in [Mode::DryRun, Mode::Apply] {
        let folders = Folders::new();
        let mut images = three_files();
        images[1].sha256 = images[2].sha256;
        let (error, v7) = folders.store(mode, &images);
        assert_eq!(
            error.as_deref(),
            Some(
                "V7 failed: the inline image uploads/posts/91/inline-2.png was written and does \
                 not read back: a file with other bytes is there (data-migration.md §10)"
            ),
            "{mode:?}"
        );
        assert_eq!(v7, CheckOutcome::Failed, "{mode:?}");
        assert!(tree(&folders.report()).is_empty(), "{mode:?}");
        // What `apply` wrote stays, whole and under the final names, for
        // somebody to look at; a dry run wrote nothing there.
        let written = match mode {
            Mode::DryRun => BTreeMap::new(),
            Mode::Apply => images
                .into_iter()
                .map(|image| (image.path, image.bytes))
                .collect(),
        };
        assert_eq!(files(&folders.storage()), written, "{mode:?}");
    }
}

/// The temporary file that a run left which was cut off, once while it wrote
/// and once before it took the temporary name away: the next run removes it,
/// and the name is one that the media server refuses (deploy/media/nginx.conf
/// denies names with a leading dot).
#[test]
fn a_temporary_file_of_a_run_that_was_cut_off_does_not_stop_the_next() {
    let folders = Folders::new();
    let images = three_files();
    let folder = folders.storage().join("uploads/posts/91");
    fs::create_dir_all(&folder).expect("folders");
    fs::write(folder.join(".inline-1.jpg.import-mysql.tmp"), b"first pi").expect("a file");
    fs::write(folder.join("inline-2.png"), b"second picture").expect("a file");
    fs::hard_link(
        folder.join("inline-2.png"),
        folder.join(".inline-2.png.import-mysql.tmp"),
    )
    .expect("a second name");
    assert_eq!(
        folders.store(Mode::Apply, &images),
        (None, CheckOutcome::Passed)
    );
    assert_eq!(
        files(&folders.storage()).into_keys().collect::<Vec<_>>(),
        images.map(|image| image.path)
    );
}

/// `storage_root` may itself be a link, as a mount can be; what is below it
/// may not.
#[test]
fn the_storage_root_itself_may_be_a_link() {
    let folders = Folders::new();
    let link = folders.root.path().join("link");
    symlink(folders.storage(), &link).expect("a link");
    let images = three_files();
    let mut part = InlineImagesPart::new(ContentEntity::Posts, &images);
    store(Mode::Apply, &link, &folders.report(), &images, &mut part).expect("written");
    assert_eq!(files(&folders.storage()).len(), 3);
}

/// The published post 91: a picture in a paragraph with text, one whose type
/// is in upper case and whose base64 is broken into lines and lacks its
/// padding, and a pixel in a paragraph of its own.
fn body_91() -> String {
    let (square, pixel, stripe) = (base64(SQUARE), base64(PIXEL), base64(STRIPE));
    let unpadded = stripe.trim_end_matches('=');
    assert_ne!(unpadded, stripe, "the base64 has padding to lack");
    let (start, end) = unpadded.split_at(40);
    format!(
        r#"<p>Egy <img src="data:image/png;base64,{square}" alt="Négyzet"></p><p><img src="data:image/GIF;base64,{pixel}"></p><p><img src="DATA:IMAGE/PNG;base64,{start}
{end}" alt="Csík"></p>"#
    )
}

/// The draft 92: the first picture of 91 again, and a stored one.
fn body_92() -> String {
    let square = base64(SQUARE);
    format!(
        r#"<p><img src="data:image/png;base64,{square}" alt="Négyzet"></p><p><img src="/storage/uploads/a.jpg" alt="Kép"></p>"#
    )
}

/// The rows of posts 91 and 92.
fn legacy_rows() -> String {
    posts_sql(&[
        (91, true, "Képes", Some(&body_91())),
        (92, false, "Piszkozat", Some(&body_92())),
    ])
}

/// The paths and the bytes of the files that [`legacy_rows`] gives.
fn expected_files() -> BTreeMap<String, Vec<u8>> {
    [
        ("uploads/posts/91/inline-1.png", SQUARE),
        ("uploads/posts/91/inline-2.png", STRIPE),
        ("uploads/posts/92/inline-1.png", SQUARE),
    ]
    .into_iter()
    .map(|(path, picture)| (path.to_owned(), picture.to_vec()))
    .collect()
}

/// Puts the index image of the posts below the storage root of `paths`.
fn add_index_image(paths: &Paths) {
    let index = paths.storage_root().join("posts_images").join("index");
    fs::create_dir_all(&index).expect("posts_images/index");
    fs::write(index.join(INDEX_IMAGE), b"an image").expect("the index image");
}

/// Runs the task in `mode` over the source `url` and the storage root of
/// `paths`, with a report directory that is emptied first.
async fn import(ctx: &AppContext, url: &str, mode: &str, paths: &Paths) -> Run {
    fs::remove_dir_all(paths.report()).expect("the old report");
    fs::create_dir(paths.report()).expect("a new report directory");
    run_reported(&with_source(ctx, url), mode, paths).await
}

/// The files below `uploads/` of the storage root of `paths`.
fn uploads(paths: &Paths) -> BTreeMap<String, Vec<u8>> {
    let mut found = files(&paths.storage_root());
    found.retain(|path, _| path.starts_with("uploads/"));
    found
}

/// The committed body of post `id`.
async fn body_of(ctx: &AppContext, id: i64) -> String {
    posts::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("a query")
        .expect("the post")
        .content
        .expect("a body")
}

/// Asserts the Files part of the report of [`legacy_rows`].
fn assert_files_part(run: &Run, mode: &str) {
    let file = |path: &str, bytes: &[u8], (width, height): (u32, u32)| {
        json!({
            "path": path, "bytes": bytes.len(), "sha256": FileDigest::of(bytes).to_string(),
            "width": width, "height": height,
        })
    };
    assert_eq!(
        run.summary["inline_images"],
        json!({
            "v7": "passed",
            "files": [
                file("uploads/posts/91/inline-1.png", SQUARE, (2, 2)),
                file("uploads/posts/91/inline-2.png", STRIPE, (3, 1)),
                file("uploads/posts/92/inline-1.png", SQUARE, (2, 2)),
            ],
        }),
        "{mode}"
    );
    assert!(
        run.markdown
            .contains("\nInline images of the bodies that became files: 3. V7,"),
        "{mode}: {}",
        run.markdown
    );
    // The rows with N4 hits, whose no-break spaces may differ (V5 (e)).
    let rows = &run.summary["bodies"][0]["rows"];
    assert_eq!(rows[0]["id"], 91, "{mode}: {rows}");
    assert_eq!(rows[0]["rules"]["inline_image_extracted"], 2, "{mode}");
    assert_eq!(rows[0]["rules"]["inline_pixel_removed"], 1, "{mode}");
    assert_eq!(rows[1]["rules"]["inline_image_extracted"], 1, "{mode}");
    for text in [&run.summary.to_string(), &run.markdown, &run.sheet] {
        assert!(!text.contains("iVBORw0KGgo"), "{mode}: the data: {text}");
    }
}

/// data-migration.md §7.1 N4, §4.3, §10 V7, §11: the dry run writes nothing
/// below `storage_root` and reports what `apply` reports; `apply` writes the
/// files with the bytes of the addresses and stores bodies that name them;
/// the legacy bytes stay in the first revision; and `content_normalize` has
/// nothing to do (V13).
#[tokio::test]
async fn an_import_turns_the_inline_images_into_files() {
    with_legacy_rows(&legacy_rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let paths = Paths::new();
            add_index_image(&paths);
            let before = tree(&paths.storage_root());
            let dry_run = import(&ctx, &url, "dry-run", &paths).await;
            assert_eq!(dry_run.error, None);
            assert_eq!(tree(&paths.storage_root()), before);
            assert_eq!(
                paths.report_files(),
                [
                    "pages.diff",
                    "posts.diff",
                    "report.md",
                    "signoff.md",
                    "summary.json"
                ]
            );
            assert_files_part(&dry_run, "dry-run");
            assert_nothing_written(&ctx, "the dry run").await;

            let run = import(&ctx, &url, "apply", &paths).await;
            assert_eq!(run.error, None);
            assert_files_part(&run, "apply");
            for part in ["tables", "defects", "bodies", "inline_images"] {
                assert_eq!(run.summary[part], dry_run.summary[part], "{part}");
            }
            assert_eq!(uploads(&paths), expected_files());

            let style =
                "display: block; height: auto; margin: 0 auto; max-width: 100%";
            let body = body_of(&ctx, 91).await;
            assert!(
                body.contains(r#"src="/storage/uploads/posts/91/inline-1.png" alt="Négyzet""#),
                "{body}"
            );
            assert!(
                body.ends_with(&format!(
                    r#"<p><img src="/storage/uploads/posts/91/inline-2.png" alt="Csík" style="{style}"></p>"#
                )),
                "{body}"
            );
            // Two images and no third: the pixel left with its paragraph.
            assert_eq!(body.matches("<img").count(), 2, "{body}");
            assert!(!body.contains("data:"), "{body}");
            assert_eq!(
                body_of(&ctx, 92).await,
                format!(
                    r#"<p><img src="/storage/uploads/posts/92/inline-1.png" alt="Négyzet" style="{style}"></p><p><img src="/storage/uploads/a.jpg" alt="Kép" style="{style}"></p>"#
                )
            );
            let mut history = revisions::Model::for_record(&ctx.db, "posts", 91)
                .await
                .expect("revisions");
            history.sort_by_key(|revision| revision.revision_no);
            let original: PostRevision = history[0].read_snapshot().expect("a post snapshot");
            assert_eq!(history[0].reason, "import_original");
            assert_eq!(original.content, Some(body_91()));
            Box::pin(assert_content_normalize_finds_nothing(&ctx, 2, 0)).await;
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.3: the files are written before the rows and survive
/// a rollback. Here the index image is missing, which V7 finds after the
/// last table; the next run accepts the files as they are and commits.
#[tokio::test]
async fn a_run_that_is_rolled_back_after_the_files_can_run_again() {
    with_legacy_rows(&legacy_rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let paths = Paths::new();
            let failed = import(&ctx, &url, "apply", &paths).await;
            let message = failed.error.clone().expect("V7 fails the run");
            assert!(message.contains("`index_image`"), "{message}");
            assert_files_part(&failed, "the failed run");
            assert_nothing_written(&ctx, "the failed run").await;
            assert_eq!(uploads(&paths), expected_files());

            add_index_image(&paths);
            let run = import(&ctx, &url, "apply", &paths).await;
            assert_eq!(run.error, None);
            assert_eq!(
                run.summary["inline_images"],
                failed.summary["inline_images"]
            );
            assert_eq!(uploads(&paths), expected_files());
            let body = body_of(&ctx, 91).await;
            assert!(
                body.contains("/storage/uploads/posts/91/inline-1.png"),
                "{body}"
            );
        })
        .await;
    })
    .await;
}

/// data-migration.md §4.2: another file under a target path stops both modes
/// before `posts` is written, and is kept.
#[tokio::test]
async fn an_import_never_overwrites_another_file() {
    with_legacy_rows(&legacy_rows(), |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let paths = Paths::new();
            add_index_image(&paths);
            let folder = paths.storage_root().join("uploads/posts/91");
            fs::create_dir_all(&folder).expect("folders");
            fs::write(folder.join("inline-2.png"), b"an editor's upload").expect("a file");
            let before = tree(&paths.storage_root());
            for mode in ["dry-run", "apply"] {
                let run = import(&ctx, &url, mode, &paths).await;
                let message = run.error.clone().expect(mode);
                assert!(
                    message.contains(
                        "\n- uploads/posts/91/inline-2.png: a file with other bytes is there"
                    ) && !message.contains("inline-1.png"),
                    "{mode}: {message}"
                );
                assert_eq!(run.summary["inline_images"]["v7"], "not_run", "{mode}");
                assert_eq!(run.table("posts"), Value::Null, "{mode}");
                assert_eq!(tree(&paths.storage_root()), before, "{mode}");
                assert_nothing_written(&ctx, mode).await;
            }
        })
        .await;
    })
    .await;
}

/// data-migration.md §7.1 N4: an SVG, which can hold a script, and a picture
/// of another type than its address says are refused with their row. The dry
/// run lists both and goes on; `apply` stops and leaves no file of the other
/// posts behind. No message holds the data.
#[tokio::test]
async fn an_inline_image_that_is_no_picture_refuses_its_row() {
    let svg =
        STANDARD.encode(r#"<svg xmlns="http://www.w3.org/2000/svg"><script>x()</script></svg>"#);
    let vector = format!(r#"<p><img src="data:image/svg+xml;base64,{svg}"></p>"#);
    let disguised = format!(
        r#"<p><img src="data:image/jpeg;base64,{}"></p>"#,
        base64(SQUARE)
    );
    let rows = posts_sql(&[
        (91, true, "Képes", Some(&body_91())),
        (93, true, "Vektor", Some(&vector)),
        (94, false, "Más típus", Some(&disguised)),
    ]);
    with_legacy_rows(&rows, |url| async move {
        with_app_at(start(), |_router, ctx, _clock| async move {
            let paths = Paths::new();
            add_index_image(&paths);
            let before = tree(&paths.storage_root());
            let run = import(&ctx, &url, "dry-run", &paths).await;
            let listed = run.error.clone().expect("the dry run fails at its end");
            for (id, named) in [(93, "of the type image/svg+xml"), (94, "holds a PNG image")] {
                let line = listed
                    .lines()
                    .find(|line| {
                        line.starts_with(&format!("- `posts` id {id} is refused by body rule: "))
                    })
                    .unwrap_or_else(|| panic!("post {id}: {listed}"));
                assert!(line.contains(named), "{line}");
            }
            // The other post's files were checked nevertheless.
            assert_eq!(run.summary["inline_images"]["v7"], "passed");
            assert_eq!(
                run.summary["inline_images"]["files"]
                    .as_array()
                    .map(Vec::len),
                Some(2)
            );
            assert_eq!(tree(&paths.storage_root()), before);

            let stopped = import(&ctx, &url, "apply", &paths).await;
            let message = stopped.error.clone().expect("apply stops");
            assert!(
                message.starts_with("refusing to import: `posts` id 93 is refused by body rule: "),
                "{message}"
            );
            assert_eq!(stopped.summary["inline_images"]["v7"], "not_run");
            assert_eq!(tree(&paths.storage_root()), before);
            assert_nothing_written(&ctx, "apply").await;
            for text in [&listed, &message, &run.summary.to_string(), &run.markdown] {
                assert!(
                    !text.contains(&svg) && !text.contains("iVBORw0KGgo"),
                    "{text}"
                );
            }
        })
        .await;
    })
    .await;
}
