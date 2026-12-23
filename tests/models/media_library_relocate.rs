//! A file or a folder of the media library renamed or moved
//! (`src/models/media_library/relocate.rs`, ADR 0015 §5; parity FILE-01):
//! with its `media_rename` or `media_move` entry or not at all, below
//! `uploads/` only, never through a symbolic link, never over another entry,
//! also when two requests race for one name, and the posts and pages whose
//! body names it (`models::media_library::references`; the other records are
//! in `media_library_references.rs`). Every test has a volume of its own
//! ([`TempMedia`]).

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{FileTypeExt as _, symlink},
    path::{Path, PathBuf},
};

use backend3::{
    domain::{
        activity::Actor,
        media_paths::{FolderName, RelocationError, UploadsPath},
    },
    models::{
        activity_log,
        media_library::{
            Entry, LibraryError, create_folder,
            references::{Reference, ReferenceTable, references_of},
            relocate::{RelocateError, move_entry, rename},
        },
    },
    settings::MediaSettings,
};
use loco_rs::app::AppContext;
use rustix::fs::{self as at, FileType, Mode};
use sea_orm::{
    ConnectionTrait as _, DatabaseConnection, EntityTrait as _, QueryOrder as _, Statement,
    prelude::Uuid,
};
use serde_json::{Value, json};

use super::media_library_upload::{identity, lock_entries, refuse_commits, run_into_lock};
use crate::support::{TempMedia, admin_probe::account_with, with_app};

/// The checked path `text`.
fn path(text: &str) -> UploadsPath {
    UploadsPath::parse(text).expect(text)
}

/// The checked name `text`.
fn name(text: &str) -> FolderName {
    FolderName::parse(text).expect(text)
}

/// A volume whose `uploads/` holds an invented tree, and the path of that
/// folder: `a.pdf`, `ke\u{301}p.jpg` (in NFD), `README`, and the folders
/// `docs` with `docs/terv.pdf` and `docs/belső/b.pdf`, and `üres`.
pub(super) fn volume() -> (TempMedia, PathBuf) {
    let volume = TempMedia::new();
    let uploads = volume.settings().root.join("uploads");
    fs::create_dir_all(uploads.join("docs/belső")).expect("create");
    fs::create_dir(uploads.join("üres")).expect("create");
    for (file, content) in [
        ("a.pdf", "a"),
        ("ke\u{301}p.jpg", "kép"),
        ("README", "olvass"),
        ("docs/terv.pdf", "terv"),
        ("docs/belső/b.pdf", "b"),
    ] {
        fs::write(uploads.join(file), content).expect("write");
    }
    (volume, uploads)
}

/// Every entry below `dir`, without following a link: a file's content, a
/// folder as `/`, and a link as `-> ` and its target.
pub(super) fn tree(dir: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for item in fs::read_dir(&folder).expect("read") {
            let item = item.expect("an entry").path();
            let relative = item
                .strip_prefix(dir)
                .expect("below")
                .to_string_lossy()
                .into_owned();
            let kind = fs::symlink_metadata(&item).expect("stat").file_type();
            let shown = if kind.is_symlink() {
                format!("-> {}", fs::read_link(&item).expect("link").display())
            } else if kind.is_dir() {
                stack.push(item.clone());
                "/".to_owned()
            } else {
                fs::read_to_string(&item).expect("read")
            };
            found.insert(relative, shown);
        }
    }
    found
}

/// The entries of the activity log: actor, request id, action and details,
/// oldest first; none has a label or a client address (ADR 0053).
async fn entries(ctx: &AppContext) -> Vec<(Option<i64>, Option<String>, String, Value)> {
    activity_log::Entity::find()
        .order_by_asc(activity_log::Column::Id)
        .all(&ctx.db)
        .await
        .expect("read the entries")
        .into_iter()
        .map(|entry| {
            assert_eq!(
                (entry.entity_type, entry.entity_id, entry.label),
                (None, None, None)
            );
            assert_eq!(entry.ip, None);
            (
                entry.actor_id,
                entry.request_id,
                entry.action,
                entry.details.expect("details"),
            )
        })
        .collect()
}

/// Why `path` was not renamed to `to`. Every refusal here comes before the
/// activity entry, so this has no database.
async fn rename_refused(settings: &MediaSettings, path: &str, to: &str) -> RelocateError {
    let no_database = DatabaseConnection::default();
    rename(
        &no_database,
        Actor::System,
        None,
        settings,
        &self::path(path),
        &name(to),
    )
    .await
    .expect_err("refused")
}

/// Why `path` was not moved into `folder`, as [`rename_refused`].
async fn move_refused(settings: &MediaSettings, path: &str, folder: &str) -> RelocateError {
    let no_database = DatabaseConnection::default();
    move_entry(
        &no_database,
        Actor::System,
        None,
        settings,
        &self::path(path),
        &self::path(folder),
    )
    .await
    .expect_err("refused")
}

#[tokio::test]
async fn a_file_and_a_folder_are_renamed_and_moved_with_their_entries() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let user = account_with(&ctx, "mozgat@example.test", &[], &[], |_| {}).await;
        let actor = Actor::User(user.id);
        let request = || Some("an-invented-request".to_owned());
        let rename_to = async |from: &str, to: &str| {
            rename(&ctx.db, actor, request(), settings, &path(from), &name(to))
                .await
                .expect("renamed")
        };
        let move_into = async |from: &str, folder: &str| {
            move_entry(
                &ctx.db,
                actor,
                request(),
                settings,
                &path(from),
                &path(folder),
            )
            .await
            .expect("moved")
        };

        // The name is trimmed, and the extension compared without case.
        let renamed = rename_to("uploads/a.pdf", " Meghívó 2026.PDF ").await;
        assert_eq!(
            (renamed.path.as_str(), renamed.size),
            ("uploads/Meghívó 2026.PDF", Some(1))
        );
        let folder = rename_to("uploads/docs", "Dokumentumok").await;
        assert_eq!(
            (folder.path.as_str(), folder.size),
            ("uploads/Dokumentumok", None)
        );
        let moved = move_into("uploads/Meghívó 2026.PDF", "uploads/Dokumentumok/belső").await;
        assert_eq!(
            moved.path.as_str(),
            "uploads/Dokumentumok/belső/Meghívó 2026.PDF"
        );
        // A folder with what it holds, to the top.
        let up = move_into("uploads/Dokumentumok/belső", "uploads").await;
        assert_eq!(up.path.as_str(), "uploads/belső");
        // An NFD name keeps its bytes on a move, and a file without an
        // extension may be renamed to another one without.
        let nfd = move_into("uploads/ke\u{301}p.jpg", "uploads/üres").await;
        assert_eq!(nfd.path.as_str(), "uploads/üres/ke\u{301}p.jpg");
        rename_to("uploads/README", "OLVASS").await;

        assert_eq!(
            tree(&uploads),
            BTreeMap::from(
                [
                    ("Dokumentumok", "/"),
                    ("Dokumentumok/terv.pdf", "terv"),
                    ("belső", "/"),
                    ("belső/b.pdf", "b"),
                    ("belső/Meghívó 2026.PDF", "a"),
                    ("üres", "/"),
                    ("üres/ke\u{301}p.jpg", "kép"),
                    ("OLVASS", "olvass"),
                ]
                .map(|(path, shown)| (path.to_owned(), shown.to_owned()))
            )
        );
        let entry = |action: &str, old: &str, new: &str, size: Option<u64>| {
            (
                Some(user.id),
                request(),
                action.to_owned(),
                json!({"old_path": old, "new_path": new, "size": size}),
            )
        };
        assert_eq!(
            entries(&ctx).await,
            [
                entry(
                    "media_rename",
                    "uploads/a.pdf",
                    "uploads/Meghívó 2026.PDF",
                    Some(1)
                ),
                entry("media_rename", "uploads/docs", "uploads/Dokumentumok", None),
                entry(
                    "media_move",
                    "uploads/Meghívó 2026.PDF",
                    "uploads/Dokumentumok/belső/Meghívó 2026.PDF",
                    Some(1)
                ),
                entry(
                    "media_move",
                    "uploads/Dokumentumok/belső",
                    "uploads/belső",
                    None
                ),
                entry(
                    "media_move",
                    "uploads/ke\u{301}p.jpg",
                    "uploads/üres/ke\u{301}p.jpg",
                    Some(4)
                ),
                entry("media_rename", "uploads/README", "uploads/OLVASS", Some(6)),
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_name_only_given_its_nfc_form_is_renamed() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let renamed = rename(
            &ctx.db,
            Actor::System,
            None,
            volume.settings(),
            &path("uploads/ke\u{301}p.jpg"),
            &name("kép.jpg"),
        )
        .await
        .expect("renamed");
        assert_eq!(renamed.path.as_str(), "uploads/kép.jpg");
        assert_eq!(
            fs::read(uploads.join("kép.jpg")).expect("read"),
            "kép".as_bytes()
        );
        assert!(!uploads.join("ke\u{301}p.jpg").exists());
    })
    .await;
}

#[tokio::test]
async fn every_refusal_leaves_the_volume_as_it_was() {
    let (volume, uploads) = volume();
    let settings = volume.settings();
    let outside = volume.base().join("outside");
    fs::create_dir_all(outside.join("inner")).expect("create");
    fs::write(outside.join("secret.pdf"), "titok").expect("write");
    symlink(&outside, uploads.join("link")).expect("link a folder");
    symlink(outside.join("secret.pdf"), uploads.join("link.pdf")).expect("link a file");
    // The NFC twin of `ke\u{301}p.jpg`, and the Diáktoll issues' PDF folder.
    fs::write(uploads.join("docs/kép.jpg"), "másik kép").expect("write");
    fs::create_dir(uploads.join("diaktoll")).expect("create");
    fs::write(uploads.join("diaktoll/2021 ősz.pdf"), "újság").expect("write");
    let before = tree(&uploads);
    let outside_before = tree(&outside);

    let top = RelocateError::Path(RelocationError::TopFolder);
    let fixed = RelocateError::Path(RelocationError::FixedFolder);
    let into_itself = RelocateError::Path(RelocationError::IntoItself);
    for (refusal, expected) in [
        // `uploads` itself.
        (
            rename_refused(settings, "uploads", "feltöltések").await,
            &top,
        ),
        (
            move_refused(settings, "uploads", "uploads/docs").await,
            &top,
        ),
        // The folder that every Diáktoll issue's PDF is in.
        (
            rename_refused(settings, "uploads/diaktoll", "Diáktoll").await,
            &fixed,
        ),
        (
            move_refused(settings, "uploads/diaktoll", "uploads/docs").await,
            &fixed,
        ),
        // A folder into itself, or below it.
        (
            move_refused(settings, "uploads/docs", "uploads/docs").await,
            &into_itself,
        ),
        (
            move_refused(settings, "uploads/docs", "uploads/docs/belső").await,
            &into_itself,
        ),
    ] {
        assert_eq!(refusal.to_string(), expected.to_string());
    }
    for (old, new, extension) in [
        ("uploads/a.pdf", "a.html", Some("pdf")),
        ("uploads/a.pdf", "a", Some("pdf")),
        ("uploads/README", "README.pdf", None),
    ] {
        let refusal = rename_refused(settings, old, new).await;
        assert!(
            matches!(&refusal, RelocateError::ExtensionChanged { extension: got } if got.as_deref() == extension),
            "{old} -> {new}: {refusal:?}"
        );
    }
    let taken = [
        // Another entry's name, a folder's, a link's, and one that differs
        // only in its Unicode form.
        rename_refused(settings, "uploads/üres", "README").await,
        rename_refused(settings, "uploads/docs", "üres").await,
        rename_refused(settings, "uploads/üres", "link").await,
        rename_refused(settings, "uploads/a.pdf", "link.pdf").await,
        rename_refused(settings, "uploads/üres", "kép.jpg").await,
        // A moved NFD name next to its NFC twin, and the other way round.
        move_refused(settings, "uploads/ke\u{301}p.jpg", "uploads/docs").await,
        move_refused(settings, "uploads/docs/kép.jpg", "uploads").await,
        // Its own name, and its own folder.
        rename_refused(settings, "uploads/a.pdf", "a.pdf").await,
        move_refused(settings, "uploads/a.pdf", "uploads").await,
        move_refused(settings, "uploads/docs/belső", "uploads/docs").await,
    ];
    for refusal in taken {
        assert!(
            matches!(refusal, RelocateError::Library(LibraryError::NameTaken)),
            "{refusal:?}"
        );
    }
    // The extension's case may change; the name is taken all the same.
    fs::write(uploads.join("b.PDF"), "b").expect("write");
    assert!(matches!(
        rename_refused(settings, "uploads/b.PDF", "a.pdf").await,
        RelocateError::Library(LibraryError::NameTaken)
    ));
    fs::remove_file(uploads.join("b.PDF")).expect("remove");
    let not_found = [
        // Missing.
        rename_refused(settings, "uploads/nincs.pdf", "van.pdf").await,
        move_refused(settings, "uploads/a.pdf", "uploads/nincs").await,
        move_refused(settings, "uploads/docs/terv.pdf", "uploads/a.pdf").await,
        // A symbolic link as the entry, as its folder, and as the target.
        rename_refused(settings, "uploads/link.pdf", "másik.pdf").await,
        rename_refused(settings, "uploads/link", "másik").await,
        rename_refused(settings, "uploads/link/secret.pdf", "lopott.pdf").await,
        move_refused(settings, "uploads/link/secret.pdf", "uploads").await,
        move_refused(settings, "uploads/a.pdf", "uploads/link").await,
        move_refused(settings, "uploads/a.pdf", "uploads/link/inner").await,
    ];
    for refusal in not_found {
        assert!(
            matches!(refusal, RelocateError::Library(LibraryError::NotFound)),
            "{refusal:?}"
        );
    }
    assert_eq!(tree(&uploads), before);
    assert_eq!(tree(&outside), outside_before);
}

/// The entry is held open from its first look (`O_PATH`), and a named pipe
/// opened to be read would wait for a writer that never comes.
#[tokio::test]
async fn a_named_pipe_is_no_entry_and_holds_nothing_up() {
    let (volume, uploads) = volume();
    let settings = volume.settings();
    let pipe = uploads.join("cső.pdf");
    at::mknodat(
        at::CWD,
        &pipe,
        FileType::Fifo,
        Mode::from_raw_mode(0o644),
        0,
    )
    .expect("mkfifo");
    let no_database = DatabaseConnection::default();
    let refusals = [
        rename_refused(settings, "uploads/cső.pdf", "másik.pdf").await,
        move_refused(settings, "uploads/cső.pdf", "uploads/üres").await,
        references_of(&no_database, settings, &path("uploads/cső.pdf"))
            .await
            .expect_err("refused"),
    ];
    for refusal in refusals {
        assert!(
            matches!(refusal, RelocateError::Library(LibraryError::NotFound)),
            "{refusal:?}"
        );
    }
    let kind = fs::symlink_metadata(&pipe).expect("stat").file_type();
    assert!(kind.is_fifo(), "{kind:?}");
    assert!(!uploads.join("másik.pdf").exists());
    assert!(!uploads.join("üres/cső.pdf").exists());
}

#[tokio::test]
async fn paths_outside_uploads_are_no_paths_of_the_library() {
    // The entity image folders, `..` and absolute paths never reach the
    // model: they are not `UploadsPath`s.
    for text in [
        "posts_images/a.jpg",
        "posts_images/index/a.jpg",
        "authors_images/a.jpg",
        "colleagues_images/a.jpg",
        "uploads/../posts_images/a.jpg",
        "uploads/./a.jpg",
        "/uploads/a.jpg",
        "uploads/a%2F..%2Fb.jpg",
        "",
    ] {
        assert!(UploadsPath::parse(text).is_err(), "{text}");
    }
}

#[tokio::test]
async fn a_change_without_its_entry_is_undone() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let before = tree(&uploads);
        // First the insert fails, for an account that does not exist, and
        // then the commit.
        for actor in [Actor::User(i64::from(i32::MAX)), Actor::System] {
            if actor == Actor::System {
                refuse_commits(&ctx.db).await;
            }
            let renamed = rename(
                &ctx.db,
                actor,
                None,
                volume.settings(),
                &path("uploads/docs"),
                &name("új"),
            )
            .await;
            assert!(
                matches!(renamed, Err(RelocateError::Library(LibraryError::Entry(_)))),
                "{actor:?}: {renamed:?}"
            );
            let moved = move_entry(
                &ctx.db,
                actor,
                None,
                volume.settings(),
                &path("uploads/a.pdf"),
                &path("uploads/üres"),
            )
            .await;
            assert!(
                matches!(moved, Err(RelocateError::Library(LibraryError::Entry(_)))),
                "{actor:?}: {moved:?}"
            );
            assert_eq!(tree(&uploads), before, "{actor:?}");
        }
        assert_eq!(entries(&ctx).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_dropped_request_renames_back_only_its_own_entry() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        for meanwhile in ["nothing", "old name taken", "replaced"] {
            fs::write(uploads.join("mozgó.pdf"), meanwhile).expect("write");
            let lock = lock_entries(&ctx.db).await;
            let entry = path("uploads/mozgó.pdf");
            let folder = path("uploads/üres");
            let mut moving = Box::pin(move_entry(
                &ctx.db,
                Actor::System,
                None,
                volume.settings(),
                &entry,
                &folder,
            ));
            run_into_lock(&mut moving, &lock).await;
            let moved = uploads.join("üres/mozgó.pdf");
            assert!(moved.exists(), "{meanwhile}");
            match meanwhile {
                "old name taken" => fs::write(uploads.join("mozgó.pdf"), "új").expect("write"),
                "replaced" => {
                    let moved_file = identity(&moved);
                    fs::remove_file(&moved).expect("remove");
                    fs::write(&moved, "más").expect("write");
                    // The move holds its file open, so its number is no
                    // other file's, whatever the file system reuses.
                    assert_ne!(identity(&moved), moved_file);
                }
                _ => {}
            }
            drop(moving);
            lock.rollback().await.expect("rollback");
            let (old, new) = match meanwhile {
                "nothing" => (Some("nothing"), None),
                "old name taken" => (Some("új"), Some("old name taken")),
                _ => (None, Some("más")),
            };
            let read = |path: PathBuf| fs::read_to_string(path).ok();
            assert_eq!(
                read(uploads.join("mozgó.pdf")).as_deref(),
                old,
                "{meanwhile}"
            );
            assert_eq!(read(moved.clone()).as_deref(), new, "{meanwhile}");
            let _ = fs::remove_file(uploads.join("mozgó.pdf"));
            let _ = fs::remove_file(&moved);
        }
        assert_eq!(entries(&ctx).await, []);
    })
    .await;
}

/// The outcome of one race for a name: whether each side got it.
fn won<T: std::fmt::Debug, E: std::fmt::Debug>(
    result: &Result<T, E>,
    taken: fn(&E) -> bool,
) -> bool {
    match result {
        Ok(_) => true,
        Err(error) => {
            assert!(taken(error), "{error:?}");
            false
        }
    }
}

#[tokio::test]
async fn of_two_requests_for_one_name_exactly_one_gets_it() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        let renamed_taken = |error: &RelocateError| {
            matches!(error, RelocateError::Library(LibraryError::NameTaken))
        };
        let folder_taken = |error: &LibraryError| matches!(error, LibraryError::NameTaken);
        // Each round starts both on the blocking pool at once.
        for round in 0..20 {
            for (file, content) in [("x.pdf", "x"), ("y.pdf", "y")] {
                fs::write(uploads.join(file), content).expect("write");
            }
            let target = name("cél.pdf");
            let (x, y) = (path("uploads/x.pdf"), path("uploads/y.pdf"));
            let (first, second) = tokio::join!(
                rename(&ctx.db, Actor::System, None, settings, &x, &target),
                rename(&ctx.db, Actor::System, None, settings, &y, &target),
            );
            let wins = [won(&first, renamed_taken), won(&second, renamed_taken)];
            assert_eq!(wins.iter().filter(|won| **won).count(), 1, "round {round}");
            let winner = if wins[0] { "x" } else { "y" };
            let loser = if wins[0] { "y" } else { "x" };
            assert_eq!(
                fs::read_to_string(uploads.join("cél.pdf")).expect("read"),
                winner
            );
            assert_eq!(
                fs::read_to_string(uploads.join(format!("{loser}.pdf"))).expect("read"),
                loser
            );
            fs::remove_file(uploads.join("cél.pdf")).expect("remove");
            fs::remove_file(uploads.join(format!("{loser}.pdf"))).expect("remove");

            // A rename and a new folder that want one name.
            let (empty, top, common) = (path("uploads/üres"), UploadsPath::root(), name("közös"));
            let (renamed, created) = tokio::join!(
                rename(&ctx.db, Actor::System, None, settings, &empty, &common),
                create_folder(&ctx.db, Actor::System, None, settings, &top, &common),
            );
            let wins = [won(&renamed, renamed_taken), won(&created, folder_taken)];
            assert_eq!(wins.iter().filter(|won| **won).count(), 1, "round {round}");
            if wins[0] {
                rename(
                    &ctx.db,
                    Actor::System,
                    None,
                    settings,
                    &path("uploads/közös"),
                    &name("üres"),
                )
                .await
                .expect("renamed back");
            } else {
                fs::remove_dir(uploads.join("közös")).expect("remove");
            }
            assert!(uploads.join("üres").is_dir());
        }
    })
    .await;
}

/// Inserts a post and a page with `content`, trashed or not, and returns
/// their ids.
async fn post_and_page(ctx: &AppContext, title: &str, content: &str, trashed: bool) -> (i64, i64) {
    let deleted = if trashed { "CURRENT_TIMESTAMP" } else { "NULL" };
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let insert = |sql: String| async move {
        let row = ctx
            .db
            .query_one_raw(Statement::from_string(ctx.db.get_database_backend(), sql))
            .await
            .expect("insert")
            .expect("a row");
        row.try_get::<i64>("", "id").expect("an id")
    };
    let slug = format!("oldal-{}", Uuid::new_v4().simple());
    let post = insert(format!(
        "INSERT INTO posts (title, color, content, content_text, preview_token, published, \
         featured, index_image, deleted_at) VALUES ({}, '#FDD835', {}, '', {}, false, false, \
         'index/a.jpg', {deleted}) RETURNING id",
        quoted(title),
        quoted(content),
        quoted(&Uuid::new_v4().simple().to_string()),
    ))
    .await;
    let page = insert(format!(
        "INSERT INTO pages (title, slug, content, deleted_at) VALUES ({}, {}, {}, {deleted}) \
         RETURNING id",
        quoted(title),
        quoted(&slug),
        quoted(content),
    ))
    .await;
    (post, page)
}

#[tokio::test]
async fn references_are_the_posts_and_pages_that_name_the_entry_in_any_spelling() {
    with_app(|_router, ctx| async move {
        let (volume, uploads) = volume();
        let settings = volume.settings();
        fs::create_dir(uploads.join("Képek [PR]")).expect("create");
        fs::write(uploads.join("Képek [PR]/100% a&b.jpg"), "kép").expect("write");
        fs::write(uploads.join("a.doc"), "doc").expect("write");

        let file = "Képek [PR]/100% a&b.jpg";
        let link = |address: &str| format!("<p><a href=\"{address}\">Meghívó</a></p>");
        let image = |address: &str| format!("<p><img src=\"{address}\" alt=\"Kép\"></p>");
        // As the sanitiser stores them: the raw form, the admin's (PHP's
        // rawurlencode), the browser's, encodeURIComponent's, in lower-case
        // hex, and an absolute address on the own host.
        let named = [
            ("nyers", link(&format!("/storage/uploads/{}", file.replace('&', "&amp;")))),
            (
                "admin",
                image("/storage/uploads/K%C3%A9pek%20%5BPR%5D/100%25%20a%26b.jpg"),
            ),
            (
                "böngésző",
                image("/storage/uploads/K%C3%A9pek%20[PR]/100%%20a&amp;b.jpg"),
            ),
            (
                "js",
                link("/storage/uploads/K%C3%A9pek%20%5BPR%5D/100%25%20a%26b.jpg?v=2"),
            ),
            (
                "kisbetűs",
                link("/storage/uploads/K%c3%a9pek%20%5bPR%5d/100%25%20a%26b.jpg#x"),
            ),
            (
                "abszolút",
                link("https://verseghy-gimnazium.net/storage/uploads/K%C3%A9pek%20%5BPR%5D/100%25%20a%26b.jpg"),
            ),
        ];
        let mut expected = Vec::new();
        let mut expected_pages = Vec::new();
        for (index, (title, content)) in named.iter().enumerate() {
            let trashed = index % 2 == 1;
            let (post, page) = post_and_page(&ctx, title, content, trashed).await;
            expected.push(Reference {
                table: ReferenceTable::Posts,
                id: post,
                title: (*title).to_owned(),
                date: None,
                place: None,
                trashed,
                blocks: false,
            });
            expected_pages.push(Reference {
                table: ReferenceTable::Pages,
                id: page,
                title: (*title).to_owned(),
                date: None,
                place: None,
                trashed,
                blocks: false,
            });
        }
        expected.extend(expected_pages);
        // Not the file: another name that starts with it, another folder, a
        // mention in the text, and a body without links.
        for (title, content) in [
            ("hosszabb", link("/storage/uploads/K%C3%A9pek%20%5BPR%5D/100%25%20a%26b.jpgx")),
            ("másik mappa", link("/storage/uploads/Képek/100% a&amp;b.jpg")),
            ("szöveg", format!("<p>uploads/{file}</p>")),
            ("üres", String::new()),
        ] {
            post_and_page(&ctx, title, &content, false).await;
        }

        assert_eq!(
            references_of(&ctx.db, settings, &path(&format!("uploads/{file}")))
                .await
                .expect("read"),
            expected
        );
        // The folder is named by every link to a file in it.
        let folder = references_of(&ctx.db, settings, &path("uploads/Képek [PR]"))
            .await
            .expect("read");
        let mut titles: Vec<&str> = folder.iter().map(|found| found.title.as_str()).collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles, ["abszolút", "admin", "böngésző", "hosszabb", "js", "kisbetűs", "nyers"]);
        // A file is not named by a link to a longer name.
        assert_eq!(
            references_of(&ctx.db, settings, &path("uploads/a.doc")).await.expect("read"),
            []
        );
        for (refused, expected) in [
            ("uploads/nincs.pdf", "NotFound"),
            ("uploads/link-nincs", "NotFound"),
            ("uploads", "TopFolder"),
        ] {
            let error = references_of(&ctx.db, settings, &path(refused))
                .await
                .expect_err("refused");
            assert!(format!("{error:?}").contains(expected), "{refused}: {error:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_answer_is_the_entry_as_the_folder_lists_it() {
    with_app(|_router, ctx| async move {
        let (volume, _uploads) = volume();
        let settings = volume.settings();
        let renamed: Entry = rename(
            &ctx.db,
            Actor::System,
            None,
            settings,
            &path("uploads/docs/terv.pdf"),
            &name("Terv.pdf"),
        )
        .await
        .expect("renamed");
        let listed = backend3::models::media_library::list(settings, &path("uploads/docs"))
            .await
            .expect("listed");
        assert!(listed.contains(&renamed), "{listed:?}");
    })
    .await;
}
