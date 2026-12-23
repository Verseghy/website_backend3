//! Files uploaded into the media library
//! (`src/models/media_library/upload.rs`, ADR 0015 §6): the type check, the
//! name conflicts, what reaches the volume, and the `media_upload` entry.
//! Every test has a volume and a database of its own; every file is invented.

use std::{
    fmt::Debug,
    fs,
    future::poll_fn,
    os::unix::fs::{MetadataExt as _, symlink},
    path::{Path, PathBuf},
    task::Poll,
    time::Duration,
};

use backend3::{
    domain::{
        activity::{Action, Actor},
        image_optimise::{Dimensions, PixelBudget, PngEffort, optimise_image},
        library_types::LibraryTypeError,
        media_paths::{FileName, OnConflict, UploadsPath},
        media_rules::MediaRuleError,
    },
    models::{
        activity_log,
        media::{BodyError, UploadError, UploadGate, UploadRefusal},
        media_library::{
            LibraryError,
            upload::{
                MissingFolder, ReceivedFile, StoreError, StoredFile, Target, Uploader,
                receive_file, store_file,
            },
        },
    },
    settings::ImageOptimisationSettings,
};
use futures_util::{FutureExt as _, Stream, StreamExt as _, future::join_all, stream};
use loco_rs::app::AppContext;
use sea_orm::{
    ConnectionTrait as _, DatabaseConnection, DatabaseTransaction, EntityTrait as _,
    QueryOrder as _, Statement, TransactionTrait as _,
};
use serde_json::{Value, json};

use super::media::{mode, strict_umask};
use crate::support::{
    TempMedia,
    admin_probe::account_with,
    image_fixture,
    office_files::{ole_file, zip_file},
    time_limit, with_app,
};

/// An invented PDF, by its first bytes.
const PDF: &[u8] = b"%PDF-1.7\nan invented document";

/// The names in a `.docx`.
const DOCX: &[&str] = &["[Content_Types].xml", "_rels/.rels", "word/document.xml"];

/// The image settings of the committed configuration files.
pub(super) const IMAGES: ImageOptimisationSettings = ImageOptimisationSettings {
    pixel_budget: PixelBudget::DEFAULT,
    png: PngEffort::DEFAULT,
};

/// `bytes` as a body stream of small chunks.
pub(super) fn chunks(bytes: &[u8]) -> impl Stream<Item = Result<Vec<u8>, BodyError>> + use<> {
    let parts: Vec<_> = bytes
        .chunks(4099)
        .flat_map(|part| {
            part.split_at_checked(5)
                .map_or(vec![part], |(a, b)| vec![a, b])
        })
        .map(|part| Ok(part.to_vec()))
        .collect();
    stream::iter(parts)
}

/// A media volume with an `uploads/`, and the account that uploads to it.
struct Library {
    ctx: AppContext,
    volume: TempMedia,
    gate: UploadGate,
    user: i64,
}

impl Library {
    async fn new(ctx: AppContext) -> Self {
        let volume = TempMedia::new();
        fs::create_dir(volume.settings().root.join("uploads")).expect("create uploads");
        let user = account_with(&ctx, "feltolto@example.test", &[], &[], |_| {}).await;
        Self {
            ctx,
            volume,
            gate: UploadGate::new(),
            user: user.id,
        }
    }

    /// `uploads/` on the disk.
    fn uploads(&self) -> PathBuf {
        self.volume.settings().root.join("uploads")
    }

    async fn receive(&self, name: &str, bytes: &[u8]) -> Result<ReceivedFile, UploadError> {
        let name = FileName::parse(name).expect(name);
        receive_file(self.volume.settings(), &IMAGES, &name, chunks(bytes)).await
    }

    /// Uploads `bytes` as `folder/name`, as the account `user`.
    async fn upload_as(
        &self,
        user: i64,
        place: (&str, &str),
        bytes: &[u8],
        on_conflict: OnConflict,
    ) -> Result<StoredFile, StoreError> {
        self.upload_into(user, place, MissingFolder::Refuse, bytes, on_conflict)
            .await
    }

    /// Uploads the image `bytes` as `name` into the record folder `folder`,
    /// as the editor's image upload does.
    async fn upload_for_record(
        &self,
        folder: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<StoredFile, StoreError> {
        let place = (folder, name);
        self.upload_into(
            self.user,
            place,
            MissingFolder::Create,
            bytes,
            OnConflict::KeepBoth,
        )
        .await
    }

    /// The upload of [`Library::upload_as`], with what it does without the
    /// folder.
    async fn upload_into(
        &self,
        user: i64,
        (folder, name): (&str, &str),
        missing_folder: MissingFolder,
        bytes: &[u8],
        on_conflict: OnConflict,
    ) -> Result<StoredFile, StoreError> {
        let received = self.receive(name, bytes).await?;
        store_file(
            &self.ctx.db,
            Uploader {
                actor: Actor::User(user),
                request_id: Some("an-invented-request".to_owned()),
            },
            received,
            Target {
                folder: UploadsPath::parse(folder).expect(folder),
                missing_folder,
                name: FileName::parse(name).expect(name),
                on_conflict,
            },
            self.volume.settings(),
            &IMAGES,
            &self.gate,
        )
        .await
    }

    /// Uploads `bytes` as `uploads/name`.
    async fn upload(
        &self,
        name: &str,
        bytes: &[u8],
        on_conflict: OnConflict,
    ) -> Result<StoredFile, StoreError> {
        self.upload_as(self.user, ("uploads", name), bytes, on_conflict)
            .await
    }

    /// The details of every `media_upload` entry, oldest first.
    async fn entries(&self) -> Vec<Value> {
        let entries = activity_log::Entity::find()
            .order_by_asc(activity_log::Column::Id)
            .all(&self.ctx.db)
            .await
            .expect("read the entries");
        entries
            .into_iter()
            .filter(|entry| entry.action().expect("an action") == Action::MediaUpload)
            .map(|entry| {
                assert_eq!(entry.actor_id, Some(self.user));
                assert_eq!(entry.request_id.as_deref(), Some("an-invented-request"));
                assert_eq!((entry.entity_type, entry.label), (None, None));
                assert_eq!(entry.ip, None);
                entry.details.expect("details")
            })
            .collect()
    }

    /// The files of `uploads/` with their content, and that nothing is left
    /// in the staging directory.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        assert_eq!(
            TempMedia::files(&self.volume.settings().tmp_dir),
            Vec::<PathBuf>::new(),
            "staging"
        );
        TempMedia::files(&self.uploads())
            .into_iter()
            .map(|path| {
                let content = fs::read(self.uploads().join(&path)).expect("read");
                (path.to_str().expect("UTF-8").to_owned(), content)
            })
            .collect()
    }
}

/// `files` as [`Library::files`] returns them.
fn held(files: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    files
        .iter()
        .map(|(name, content)| ((*name).to_owned(), content.to_vec()))
        .collect()
}

#[tokio::test]
async fn a_record_s_folder_comes_with_its_first_stored_image() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let _restore = strict_umask();
        // Also on a new volume, without the top folder.
        fs::remove_dir(library.uploads()).expect("remove");
        let gif = image_fixture("gif/still.gif");
        // The header is an image's, so only the optimiser refuses it.
        let refused = library
            .upload_for_record("uploads/posts/612", "kep.gif", &gif[..20])
            .await;
        assert!(
            matches!(
                refused,
                Err(StoreError::Upload(UploadError::Refused(
                    UploadRefusal::Image { .. }
                )))
            ),
            "{refused:?}"
        );
        assert!(!library.uploads().exists());

        for name in ["kep.gif", "kep (1).gif"] {
            let stored = library
                .upload_for_record("uploads/posts/612", "kep.gif", &gif)
                .await
                .expect("stored");
            assert_eq!(
                stored.entry.path.as_str(),
                format!("uploads/posts/612/{name}")
            );
            assert!(!stored.replaced && stored.trashed.is_none());
        }
        // The media server reads them with the volume's group (ADR 0015 §3).
        for folder in ["", "posts", "posts/612"] {
            assert_eq!(mode(&library.uploads().join(folder)), 0o755, "{folder:?}");
        }
        assert_eq!(library.files().len(), 2);
        // The files have their entries, the folders have none.
        let entries = activity_log::Entity::find().all(&library.ctx.db).await;
        assert_eq!(entries.expect("read the entries").len(), 2);
        assert_eq!(library.entries().await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn uploads_that_race_for_a_new_record_folder_all_get_into_it() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let gif = image_fixture("gif/still.gif");
        let uploads =
            (0..6).map(|_| library.upload_for_record("uploads/pages/50", "kep.gif", &gif));
        let mut names: Vec<_> = join_all(uploads)
            .await
            .into_iter()
            .map(|stored| stored.expect("stored").entry.path.name().to_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "kep (1).gif",
                "kep (2).gif",
                "kep (3).gif",
                "kep (4).gif",
                "kep (5).gif",
                "kep.gif"
            ]
        );
        assert_eq!(library.files().len(), 6);
        assert_eq!(library.entries().await.len(), 6);
    })
    .await;
}

#[tokio::test]
async fn a_file_or_a_link_in_the_way_of_a_record_s_folder_is_the_operator_s() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let gif = image_fixture("gif/still.gif");
        let outside = library.volume.base().join("outside");
        fs::create_dir_all(outside.join("7")).expect("create");
        let posts = library.uploads().join("posts");
        let in_the_way: [(&str, &dyn Fn()); 3] = [
            ("a link to a folder", &|| {
                symlink(&outside, &posts).expect("link");
            }),
            ("a link to nothing", &|| {
                symlink("nowhere", &posts).expect("link");
            }),
            ("a file", &|| fs::write(&posts, "a file").expect("write")),
        ];
        for (case, put) in in_the_way {
            put();
            // Held, so the answer comes before the optimiser is asked for.
            let permit = library.gate.acquire().await.expect("the permit");
            let refused = library
                .upload_for_record("uploads/posts/7", "kep.gif", &gif)
                .await;
            drop(permit);
            let Err(StoreError::Library(LibraryError::Storage { path, .. })) = refused else {
                panic!("{case}: {refused:?}");
            };
            assert_eq!(path, posts, "{case}");
            fs::remove_file(&posts).expect("remove");
        }
        // The media library's own upload never creates the folder.
        let missing = library
            .upload_as(
                library.user,
                ("uploads/posts/7", "kep.gif"),
                &gif,
                OnConflict::KeepBoth,
            )
            .await;
        assert!(
            matches!(missing, Err(StoreError::Library(LibraryError::NotFound))),
            "{missing:?}"
        );
        assert_eq!(library.files(), held(&[]));
        assert_eq!(TempMedia::files(&outside), Vec::<PathBuf>::new());
        assert_eq!(library.entries().await, Vec::<Value>::new());
    })
    .await;
}

#[tokio::test]
async fn a_document_is_stored_as_it_came_with_its_entry() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let _restore = strict_umask();
        fs::create_dir(library.uploads().join("docs")).expect("create");
        let stored = library
            .upload_as(
                library.user,
                ("uploads/docs", " Felve\u{301}teli 2026.PDF"),
                PDF,
                OnConflict::Refuse,
            )
            .await
            .expect("stored");
        assert_eq!(
            stored.entry.path.as_str(),
            "uploads/docs/Felvételi 2026.PDF"
        );
        assert_eq!(stored.entry.size, Some(PDF.len() as u64));
        assert_eq!(
            (stored.received_bytes, stored.stored_bytes),
            (PDF.len() as u64, PDF.len() as u64)
        );
        assert!(!stored.replaced && stored.image.is_none());
        assert_eq!(library.files(), held(&[("docs/Felvételi 2026.PDF", PDF)]));
        // The media server reads it with the volume's group (ADR 0015 §3).
        assert_eq!(
            mode(&library.uploads().join("docs/Felvételi 2026.PDF")),
            0o644
        );
        assert_eq!(
            library.entries().await,
            [json!({
                "old_path": null,
                "new_path": "uploads/docs/Felvételi 2026.PDF",
                "size": PDF.len()
            })]
        );
    })
    .await;
}

#[tokio::test]
async fn an_image_is_optimised_before_it_is_stored() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let camera = image_fixture("jpeg/camera.jpg");
        let expected =
            optimise_image(&camera, PixelBudget::DEFAULT, PngEffort::DEFAULT).expect("optimises");
        let stored = library
            .upload("IMG_0001.JPG", &camera, OnConflict::Refuse)
            .await
            .expect("stored");
        let image = stored.image.expect("an image");
        assert_eq!(
            image.header.dimensions,
            Dimensions::new(67, 41).expect("non-zero")
        );
        assert_eq!(image.treatment, expected.treatment);
        assert_eq!(stored.received_bytes, camera.len() as u64);
        assert_eq!(stored.stored_bytes, expected.bytes.len() as u64);
        assert_eq!(stored.entry.size, Some(stored.stored_bytes));
        assert_eq!(
            library.files(),
            held(&[("IMG_0001.JPG", expected.bytes.as_slice())])
        );
        assert_eq!(mode(&library.uploads().join("IMG_0001.JPG")), 0o644);
        assert_eq!(
            library.entries().await[0]["size"],
            json!(stored.stored_bytes)
        );
    })
    .await;
}

#[tokio::test]
async fn a_taken_name_is_the_editors_choice() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let version = |number: u8| [PDF, &[number]].concat();
        let [one, two, three, four] = [1, 2, 3, 4].map(version);
        library
            .upload("terv.pdf", &one, OnConflict::Refuse)
            .await
            .expect("stored");

        let refused = library.upload("terv.pdf", &two, OnConflict::Refuse).await;
        assert!(
            matches!(&refused, Err(StoreError::FileExists(name)) if name == "terv.pdf"),
            "{refused:?}"
        );
        assert_eq!(library.files(), held(&[("terv.pdf", &one)]));
        assert_eq!(library.entries().await.len(), 1);

        for (content, path) in [
            (&two, "uploads/terv (1).pdf"),
            (&three, "uploads/terv (2).pdf"),
        ] {
            let kept = library
                .upload("terv.pdf", content, OnConflict::KeepBoth)
                .await
                .expect("stored");
            assert_eq!(kept.entry.path.as_str(), path);
            assert!(!kept.replaced);
        }
        let replaced = library
            .upload("terv.pdf", &four, OnConflict::Replace)
            .await
            .expect("stored");
        assert_eq!(replaced.entry.path.as_str(), "uploads/terv.pdf");
        assert!(replaced.replaced);
        assert_eq!(mode(&library.uploads().join("terv.pdf")), 0o644);
        assert_eq!(
            library.files(),
            held(&[
                ("terv (1).pdf", &two),
                ("terv (2).pdf", &three),
                ("terv.pdf", &four)
            ])
        );
        assert_eq!(
            library.entries().await.last(),
            Some(&json!({
                "old_path": "uploads/terv.pdf",
                "new_path": "uploads/terv.pdf",
                "size": four.len()
            }))
        );
        // Either choice for a name that nobody has is a plain upload.
        for (name, choice) in [
            ("a.pdf", OnConflict::Replace),
            ("b.pdf", OnConflict::KeepBoth),
        ] {
            let stored = library.upload(name, PDF, choice).await.expect("stored");
            assert_eq!(stored.entry.path.name(), name);
            assert!(!stored.replaced);
        }
    })
    .await;
}

#[tokio::test]
async fn a_name_in_the_other_unicode_form_is_the_same_name() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let existing = "ke\u{301}p.pdf";
        fs::write(library.uploads().join(existing), b"old").expect("write");
        let refused = library.upload("kép.pdf", PDF, OnConflict::Refuse).await;
        assert!(
            matches!(&refused, Err(StoreError::FileExists(name)) if name == existing),
            "{refused:?}"
        );
        library
            .upload("kép.pdf", PDF, OnConflict::KeepBoth)
            .await
            .expect("stored");
        // The file keeps its name, and so its URL.
        let replaced = library
            .upload("kép.pdf", PDF, OnConflict::Replace)
            .await
            .expect("stored");
        assert_eq!(replaced.entry.path.name(), existing);
        assert_eq!(
            library.files(),
            held(&[(existing, PDF), ("kép (1).pdf", PDF)])
        );
        // With both forms there, the very name is meant.
        fs::write(library.uploads().join("kép.pdf"), b"old").expect("write");
        let replaced = library
            .upload("kép.pdf", PDF, OnConflict::Replace)
            .await
            .expect("stored");
        assert_eq!(replaced.entry.path.name(), "kép.pdf");
    })
    .await;
}

#[tokio::test]
async fn only_a_file_is_ever_replaced() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let outside = library.volume.settings().root.join("sitemap.xml");
        fs::write(&outside, b"outside").expect("write");
        fs::create_dir(library.uploads().join("folder.pdf")).expect("create");
        symlink(&outside, library.uploads().join("link.pdf")).expect("link");
        for name in ["folder.pdf", "link.pdf"] {
            for choice in [OnConflict::Refuse, OnConflict::Replace] {
                let refused = library.upload(name, PDF, choice).await;
                assert!(
                    matches!(refused, Err(StoreError::Library(LibraryError::NameTaken))),
                    "{name}: {refused:?}"
                );
            }
            library
                .upload(name, PDF, OnConflict::KeepBoth)
                .await
                .expect(name);
        }
        assert_eq!(fs::read(&outside).expect("read"), b"outside");
        assert!(library.uploads().join("folder.pdf").is_dir());
        assert!(library.uploads().join("link.pdf").is_symlink());
        assert!(library.uploads().join("link (1).pdf").is_file());
        assert_eq!(library.entries().await.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_file_that_the_library_cannot_address_is_never_replaced() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        // In NFC the last two characters of `%2F\u{307}` are one letter, so
        // the new name hides no slash, and the stored one does.
        let existing = "a%2F\u{307}.pdf";
        fs::write(library.uploads().join(existing), b"old").expect("write");
        for choice in [OnConflict::Refuse, OnConflict::Replace] {
            let refused = library.upload("a%2\u{1e1e}.pdf", PDF, choice).await;
            assert!(
                matches!(refused, Err(StoreError::Library(LibraryError::NameTaken))),
                "{refused:?}"
            );
            assert_eq!(library.files(), held(&[(existing, b"old")]));
        }
        assert_eq!(library.entries().await, Vec::<Value>::new());
    })
    .await;
}

#[tokio::test]
async fn the_folder_must_exist_except_uploads_itself() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let elsewhere = library.volume.base().join("elsewhere");
        fs::create_dir(&elsewhere).expect("create");
        symlink(&elsewhere, library.uploads().join("link")).expect("link");
        for folder in ["uploads/missing", "uploads/link"] {
            let refused = library
                .upload_as(library.user, (folder, "a.pdf"), PDF, OnConflict::Refuse)
                .await;
            assert!(
                matches!(refused, Err(StoreError::Library(LibraryError::NotFound))),
                "{folder}: {refused:?}"
            );
        }
        assert_eq!(TempMedia::files(&elsewhere), Vec::<PathBuf>::new());

        fs::remove_dir_all(library.uploads()).expect("remove");
        library
            .upload("a.pdf", PDF, OnConflict::Refuse)
            .await
            .expect("a new volume");
        assert_eq!(library.files(), held(&[("a.pdf", PDF)]));
        assert_eq!(mode(&library.uploads()), 0o755);
    })
    .await;
}

/// Lets every activity entry be written, and fails its commit.
pub(super) async fn refuse_commits(db: &DatabaseConnection) {
    db.execute_unprepared(
        "CREATE FUNCTION refuse_commit() RETURNS trigger LANGUAGE plpgsql \
         AS $$ BEGIN RAISE EXCEPTION 'an invented failure'; END $$; \
         CREATE CONSTRAINT TRIGGER refuse_commit AFTER INSERT ON activity_log \
         DEFERRABLE INITIALLY DEFERRED \
         FOR EACH ROW EXECUTE FUNCTION refuse_commit()",
    )
    .await
    .expect("create the trigger");
}

#[tokio::test]
async fn an_upload_without_its_entry_is_undone() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        fs::write(library.uploads().join("a.pdf"), b"old").expect("write");
        // First the insert fails, for an account that does not exist, and
        // then the commit.
        let nobody = i64::from(i32::MAX);
        for user in [nobody, library.user] {
            if user == library.user {
                refuse_commits(&library.ctx.db).await;
            }
            for (name, choice) in [
                ("a.pdf", OnConflict::Replace),
                ("a.pdf", OnConflict::KeepBoth),
                ("new.pdf", OnConflict::Refuse),
            ] {
                let failed = library
                    .upload_as(user, ("uploads", name), PDF, choice)
                    .await;
                assert!(
                    matches!(failed, Err(StoreError::Library(LibraryError::Entry(_)))),
                    "{name}: {failed:?}"
                );
                assert_eq!(library.files(), held(&[("a.pdf", b"old")]), "{name}");
            }
        }
        assert_eq!(library.entries().await, Vec::<Value>::new());
    })
    .await;
}

/// Locks the activity log, so that a change waits between the volume and its
/// entry until the returned transaction ends.
pub(super) async fn lock_entries(db: &DatabaseConnection) -> DatabaseTransaction {
    let lock = db.begin().await.expect("begin");
    lock.execute_unprepared("LOCK TABLE activity_log IN ACCESS EXCLUSIVE MODE")
        .await
        .expect("lock");
    lock
}

/// The device and inode number of the entry at `path`, read without
/// following a link: what tells one entry from another.
pub(super) fn identity(path: &Path) -> (u64, u64) {
    let metadata = fs::symlink_metadata(path).expect("stat");
    (metadata.dev(), metadata.ino())
}

/// Runs `change` until it waits for `lock`, a [`lock_entries`].
pub(super) async fn run_into_lock<F>(change: &mut F, lock: &DatabaseTransaction)
where
    F: Future<Output: Debug> + Unpin,
{
    run_into_table_lock(change, lock, "activity_log").await;
}

/// Runs `change` until it waits for `lock`, which holds a lock on `table`.
pub(super) async fn run_into_table_lock<F>(change: &mut F, lock: &DatabaseTransaction, table: &str)
where
    F: Future<Output: Debug> + Unpin,
{
    let waiting = async {
        let locks = Statement::from_string(
            lock.get_database_backend(),
            format!(
                "SELECT FROM pg_locks WHERE NOT granted AND relation = '{table}'::regclass \
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database())"
            ),
        );
        while lock
            .query_one_raw(locks.clone())
            .await
            .expect("read the locks")
            .is_none()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        ended = change => panic!("not held back: {ended:?}"),
        waited = tokio::time::timeout(time_limit(Duration::from_secs(60)), waiting) => {
            waited.expect("the change waits for the lock");
        }
    }
}

/// Polls `future` until it is ready or was polled `polls` times, and drops it
/// then, as a server drops the request of a closed connection.
async fn dropped_after<F: Future + Unpin>(polls: usize, mut future: F) -> Option<F::Output> {
    let mut done = 0;
    poll_fn(|context| {
        done += 1;
        match future.poll_unpin(context) {
            Poll::Ready(output) => Poll::Ready(Some(output)),
            Poll::Pending if done >= polls => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

#[tokio::test]
async fn a_dropped_request_leaves_the_file_with_its_entry_or_neither() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let mut names = Vec::new();
        for choice in [OnConflict::Refuse, OnConflict::Replace] {
            // Dropped at every point where it waits after the rename: for the
            // insert (0 polls), and then for the commit. It starts at the
            // lock, because a new database connection alone takes hundreds of
            // polls.
            for polls in 0.. {
                let name = format!("{choice:?} {polls}.pdf");
                if choice == OnConflict::Replace {
                    fs::write(library.uploads().join(&name), b"old").expect("write");
                }
                let lock = lock_entries(&library.ctx.db).await;
                let mut upload = Box::pin(library.upload(&name, PDF, choice));
                run_into_lock(&mut upload, &lock).await;
                let stored = if polls == 0 {
                    drop(upload);
                    lock.rollback().await.expect("rollback");
                    None
                } else {
                    lock.rollback().await.expect("rollback");
                    dropped_after(polls, upload).await
                };
                names.push(name);
                if let Some(stored) = stored {
                    stored.expect("stored");
                    break;
                }
            }
        }
        // What a dropped request had started in the database ends on its own.
        let settled = async {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let entries = library.entries().await;
                let recorded = |name: &String| {
                    let path = json!(format!("uploads/{name}"));
                    entries.iter().any(|entry| entry["new_path"] == path)
                };
                let uploaded = |name: &String| {
                    fs::read(library.uploads().join(name)).is_ok_and(|content| content == PDF)
                };
                if names.iter().all(|name| recorded(name) == uploaded(name)) {
                    break;
                }
            }
        };
        tokio::time::timeout(time_limit(Duration::from_secs(60)), settled)
            .await
            .expect("every file has its entry, and every entry its file");
        // An upload dropped before its commit was undone.
        let files = library.files();
        assert!(files.contains(&("Replace 0.pdf".to_owned(), b"old".to_vec())));
        assert!(!files.iter().any(|(name, _)| name == "Refuse 0.pdf"));
    })
    .await;
}

#[tokio::test]
async fn an_undo_leaves_the_file_of_another_request() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        fs::write(library.uploads().join("a.pdf"), b"old").expect("write");
        for meanwhile in ["renamed", "rewritten"] {
            // Each round's other file has content of its own. A wrong undo of
            // the replacing upload would swap back the `a.pdf` that it
            // replaced (`b"old"` in the first round, the first round's other
            // file in the second), so only content that differs from it shows
            // which file is left; the check before the upload keeps it so.
            let other_content = meanwhile.as_bytes();
            for (name, choice) in [
                (format!("{meanwhile}.pdf"), OnConflict::Refuse),
                ("a.pdf".to_owned(), OnConflict::Replace),
            ] {
                let path = library.uploads().join(&name);
                let before = fs::read(&path).ok();
                assert_ne!(before.as_deref(), Some(other_content), "{name}");
                let lock = lock_entries(&library.ctx.db).await;
                let mut upload = Box::pin(library.upload(&name, PDF, choice));
                run_into_lock(&mut upload, &lock).await;
                assert_eq!(fs::read(&path).expect("read"), PDF);
                if meanwhile == "renamed" {
                    let other = library.volume.base().join("other");
                    fs::write(&other, other_content).expect("write");
                    fs::rename(&other, &path).expect("rename");
                } else {
                    let uploaded = identity(&path);
                    fs::remove_file(&path).expect("remove");
                    fs::write(&path, other_content).expect("write");
                    // The upload holds its file open, so its number is no
                    // other file's, whatever the file system reuses.
                    assert_ne!(identity(&path), uploaded, "{name}");
                }
                drop(upload);
                lock.rollback().await.expect("rollback");
                assert_eq!(
                    fs::read(&path).expect("read"),
                    other_content,
                    "{meanwhile}: {name}"
                );
            }
        }
        assert_eq!(
            library.files(),
            held(&[
                ("a.pdf", b"rewritten"),
                ("renamed.pdf", b"renamed"),
                ("rewritten.pdf", b"rewritten"),
            ])
        );
        assert_eq!(library.entries().await, Vec::<Value>::new());
    })
    .await;
}

#[tokio::test]
async fn a_documents_content_must_be_what_its_name_says() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let docx = zip_file(DOCX);
        let xlsx = zip_file(&["[Content_Types].xml", "xl/workbook.xml"]);
        let pptx = zip_file(&["[Content_Types].xml", "ppt/presentation.xml"]);
        // Beyond the first block that the model reads.
        let doc = ole_file("WordDocument", 300);
        let xls = ole_file("Workbook", 1);
        let ppt = ole_file("PowerPoint Document", 0);
        for (name, content) in [
            ("a.pdf", PDF),
            ("a.doc", &doc),
            ("a.docx", &docx),
            ("a.xls", &xls),
            ("a.XLSX", &xlsx),
            ("a.ppt", &ppt),
            ("a.pptx", &pptx),
        ] {
            library
                .upload(name, content, OnConflict::Refuse)
                .await
                .expect(name);
        }
        let stored = library.files().len();

        let archive = zip_file(&["program.exe"]);
        let installer = ole_file("Property", 1);
        for (name, content) in [
            // Other content from the first byte on.
            ("b.pdf", b"<html><script>alert(1)</script>".as_slice()),
            ("b.pdf", b"%PD"),
            ("b.pdf", b""),
            ("b.docx", b"MZ\x90\0 an invented program"),
            ("b.doc", &docx),
            ("b.docx", &doc),
            // The right container with something else in it.
            ("b.docx", &archive),
            ("b.docx", &xlsx),
            ("b.pptx", &docx),
            ("b.docx", &docx[..docx.len() - 4]),
            ("b.doc", &installer),
            ("b.xls", &doc),
            // An image's name, and no image.
            ("b.png", b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
            ("b.jpg", PDF),
        ] {
            let refused = library.receive(name, content).await.expect_err(name);
            assert!(
                matches!(
                    refused,
                    UploadError::Refused(UploadRefusal::Type(LibraryTypeError::ContentMismatch(_)))
                ),
                "{name}: {refused}"
            );
        }
        // An image of another format keeps the image rules' own answer.
        let refused = library
            .receive("b.png", &image_fixture("gif/still.gif"))
            .await
            .expect_err("refused");
        assert!(matches!(
            refused,
            UploadError::Refused(UploadRefusal::Rule(MediaRuleError::TypeMismatch { .. }))
        ));
        assert_eq!(library.files().len(), stored);
    })
    .await;
}

#[tokio::test]
async fn wrong_first_bytes_end_the_upload_before_the_rest_arrives() {
    let volume = TempMedia::new();
    let body = stream::iter([Ok(b"MZ\x90\0 an invented program".to_vec())]).chain(stream::poll_fn(
        |_| -> std::task::Poll<Option<Result<Vec<u8>, BodyError>>> { panic!("read on") },
    ));
    let name = FileName::parse("a.docx").expect("valid");
    let refused = receive_file(volume.settings(), &IMAGES, &name, body).await;
    assert!(matches!(refused, Err(UploadError::Refused(_))));
    // Not even the staging directory was created.
    assert!(!volume.settings().tmp_dir.exists());
}

#[tokio::test]
async fn the_free_space_reserve_holds_for_documents() {
    let volume = TempMedia::new();
    let name = FileName::parse("a.pdf").expect("valid");
    let refused = receive_file(
        &volume.settings_with_reserve(u64::MAX),
        &IMAGES,
        &name,
        chunks(PDF),
    )
    .await;
    assert!(matches!(
        refused,
        Err(UploadError::InsufficientSpace { .. })
    ));
}

#[tokio::test]
async fn uploads_at_the_same_time_never_overwrite_each_other() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let contents: Vec<Vec<u8>> = (0..8).map(|number| [PDF, &[number]].concat()).collect();
        let kept = join_all(
            contents
                .iter()
                .map(|content| library.upload("a.pdf", content, OnConflict::KeepBoth)),
        )
        .await;
        assert!(kept.iter().all(Result::is_ok), "{kept:?}");
        let mut stored: Vec<Vec<u8>> = library
            .files()
            .into_iter()
            .map(|(_, content)| content)
            .collect();
        stored.sort();
        assert_eq!(stored, contents);

        let first = join_all(
            contents
                .iter()
                .map(|content| library.upload("b.pdf", content, OnConflict::Refuse)),
        )
        .await;
        assert_eq!(first.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(library.entries().await.len(), contents.len() + 1);
    })
    .await;
}

#[tokio::test]
async fn a_conflict_is_answered_without_the_optimiser() {
    with_app(|_router, ctx| async move {
        let library = Library::new(ctx).await;
        let gif = image_fixture("gif/still.gif");
        fs::write(library.uploads().join("a.gif"), b"old").expect("write");
        // Another upload's optimisation is running.
        let permit = library.gate.acquire().await.expect("the permit");
        let refused = library.upload("a.gif", &gif, OnConflict::Refuse).await;
        assert!(matches!(refused, Err(StoreError::FileExists(_))));
        // One that has to be optimised waits; dropped there, it leaves
        // nothing.
        let waiting = library.upload("a.gif", &gif, OnConflict::Replace);
        assert!(
            tokio::time::timeout(Duration::from_millis(300), waiting)
                .await
                .is_err()
        );
        drop(permit);
        assert_eq!(library.files(), held(&[("a.gif", b"old")]));
        assert!(Path::new(&library.volume.settings().tmp_dir).exists());
    })
    .await;
}
