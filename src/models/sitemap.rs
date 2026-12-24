//! The sitemap file on the uploads volume, `sitemap.xml` at the root of the
//! served tree, which the public site serves at `/storage/sitemap.xml`
//! (parity SITE-01; ADR 0019 §4, ADR 0136). A model module without an entity
//! (ADR 0008 rule 5): [`generate`] reads the posts and pages, has
//! `crate::domain::sitemap` choose and write the addresses, and puts the text
//! in place. The `GenerateSitemap` worker runs it
//! (`crate::workers::generate_sitemap`).
//!
//! - **Not before the import.** Until the activity log holds the `import`
//!   entries of the posts and of the pages, a run touches neither the volume
//!   nor the content (`sitemap::import_gate`; research: DECISIONS R9 (D54),
//!   R65 (D298)). An import entry is never taken back, so the answer cannot
//!   turn while the run goes on.
//! - **The last state wins.** A run reads the content and replaces the file
//!   under one advisory lock (`sitemap::WRITE_LOCK`), and a second run waits
//!   for the first, in whatever process or pod it runs. Each statement after
//!   the lock's sees what was committed while the lock was awaited, because
//!   the transaction is `READ COMMITTED`. So whatever was committed before a
//!   run started is in the file when that run ends, and no run that read an
//!   older state can put it back afterwards. The posts and the pages are two
//!   statements: a change that falls between them is a change after which
//!   another run is queued (`crate::workers::generate_sitemap::enqueue`).
//! - **A lost lock writes nothing.** The lock ends with its session. The
//!   transaction switches the server's timeouts off that would end it while
//!   the file is written, as the task lock's holder does
//!   (`super::task_lock`), and the run asks the session once more right
//!   before the rename. Only a session that is lost in that last moment could
//!   let an older state through; the next run then corrects it.
//! - **A reader sees the old file or the new one, never a part.** The text is
//!   written to a new file in `media.tmp_dir`, flushed, and renamed over
//!   `sitemap.xml`. Both folders are on the one volume (ADR 0015 §3), and a
//!   plain rename, unlike the uploads' `RENAME_NOREPLACE`, is one that every
//!   file system supports. The rename replaces a symbolic link of that name
//!   and never follows it. The file is `0644` whatever the process's umask,
//!   as every stored file is, so that the media server can read it.
//! - **Nothing is left behind.** A run that fails removes its staging file
//!   (`super::media::Staged`). A process that was killed cannot; the next run
//!   removes what it left (`sitemap::is_staging_name`). It holds the lock, so
//!   no other run can still be writing there.
//! - **An unchanged file is left alone.** When the volume has exactly the text
//!   already, a run writes nothing. The daily backstop finds no change on most
//!   days, and a new file with the old content would have a new `Last-Modified`
//!   and `ETag`, so that every crawler would fetch it again.
//!
//! The free-space reserve of `media.min_free_bytes` is the uploads' and is
//! not asked here: the file is small, it replaces one of about its size, and
//! a full volume should not make the public site list deleted posts.

use std::{
    fs::File,
    io::{Read as _, Write as _},
    os::fd::OwnedFd,
    path::Path,
    sync::Arc,
};

use loco_rs::model::ModelError;
use rustix::{
    fs::{self as at, AtFlags, Dir, FileType, Mode, OFlags},
    io::Errno,
};
use sea_orm::{
    AccessMode, ConnectionTrait as _, DatabaseConnection, DatabaseTransaction, DbBackend, DbErr,
    IsolationLevel, Statement, TransactionTrait as _,
};

use super::{
    activity_log::imported_tables,
    media::{
        ROOT_KEY, STORED_FILE_MODE, Staged, TMP_DIR_KEY, UploadError, blocking,
        create_staging_file, open_root, open_tmp_dir, random_name_bytes,
    },
    pages, posts,
    task_lock::EXEMPT_FROM_TIMEOUTS,
};
use crate::{
    domain::{
        base_url::BaseUrl,
        orphan_sweep::ImportGate,
        sitemap::{self, LISTED_TABLES, LimitError, WRITE_LOCK},
        storage_rules::SITEMAP,
    },
    settings::MediaSettings,
};

/// What a run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing, because the import has not written these tables yet. The file
    /// on the volume, if there is one, is untouched.
    WaitsForImport(Vec<&'static str>),
    /// It put a new file in place.
    Written(Contents),
    /// Nothing, because the file was up to date.
    Unchanged(Contents),
}

/// What the sitemap holds, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contents {
    /// How many addresses it lists, the fixed pages included.
    pub addresses: usize,
    /// How many bytes it has.
    pub bytes: usize,
}

/// Why a run ended without an up-to-date file. The file that was there, if
/// any, is still the whole old one, unless the message says that the new one
/// is in place.
#[derive(Debug, thiserror::Error)]
pub enum GenerateError {
    /// The database: the content could not be read, or the lock was lost.
    #[error("cannot read the posts and pages under the sitemap's lock: {0}")]
    Database(#[from] ModelError),
    /// The content passes a limit of the sitemap protocol.
    #[error(transparent)]
    Limit(#[from] LimitError),
    /// The uploads volume, or a folder on it; the message names the setting.
    #[error(transparent)]
    Volume(#[from] UploadError),
}

impl From<DbErr> for GenerateError {
    fn from(error: DbErr) -> Self {
        Self::Database(error.into())
    }
}

/// Brings the sitemap on the uploads volume up to date (module
/// documentation).
///
/// - `db`: the pool. One connection holds the lock until the file is in
///   place.
/// - `media`: the media settings; `root` gets the file, and `tmp_dir` holds
///   it while it is written.
/// - `site`: `settings.public_site_url`, on which every address stands.
/// - `allow_without_import`: `settings.sitemap.allow_without_import`.
///
/// # Errors
///
/// [`GenerateError`]. A later run starts from the beginning, so the caller
/// may simply run it again.
pub async fn generate(
    db: &DatabaseConnection,
    media: &MediaSettings,
    site: &BaseUrl,
    allow_without_import: bool,
) -> Result<Outcome, GenerateError> {
    let imported = imported_tables(db, &LISTED_TABLES).await?;
    if let ImportGate::WaitsFor(tables) = sitemap::import_gate(&imported, allow_without_import) {
        return Ok(Outcome::WaitsForImport(tables));
    }

    let txn = lock(db).await?;
    let outcome = replace(&txn, media, site).await;
    // The lock ends here, whether or not the run succeeded. An error of the
    // run says more than one of its rollback, so it goes first.
    let released = txn.rollback().await;
    let outcome = outcome?;
    released?;
    Ok(outcome)
}

/// Begins the transaction that holds the sitemap's lock, and waits until it
/// has it. The transaction can write nothing.
///
/// - `db`: the pool.
///
/// # Errors
///
/// The database's: the transaction, its timeouts or the lock.
async fn lock(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    let txn = db
        .begin_with_config(
            Some(IsolationLevel::ReadCommitted),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    // Before the lock, so that it is never held by a session that a timeout
    // may still end.
    for statement in EXEMPT_FROM_TIMEOUTS {
        txn.execute_unprepared(statement).await?;
    }
    let (class, key) = WRITE_LOCK;
    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT pg_advisory_xact_lock($1, $2)",
        [class.into(), key.into()],
    ))
    .await?;
    Ok(txn)
}

/// Reads the content and puts its sitemap in place, unless it is there.
///
/// - `txn`: the transaction that holds the lock ([`lock`]).
/// - `media`, `site`: as for [`generate`].
async fn replace(
    txn: &DatabaseTransaction,
    media: &MediaSettings,
    site: &BaseUrl,
) -> Result<Outcome, GenerateError> {
    let pages = pages::Model::find_live_visible_for_sitemap(txn).await?;
    let posts = posts::Model::find_live_visible_for_sitemap(txn).await?;
    let addresses = sitemap::listed_addresses(site, &pages, &posts);
    let text = sitemap::render(&addresses)?;
    let contents = Contents {
        addresses: addresses.len(),
        bytes: text.len(),
    };

    let settings = media.clone();
    let staged = blocking(move || stage(&settings, &text)).await?;
    let Some(staged) = staged else {
        return Ok(Outcome::Unchanged(contents));
    };
    // The lock may be gone with its session, and another run past this one:
    // then this state is not the last, and the staged file is dropped.
    txn.execute_unprepared("SELECT 1").await?;
    let root = media.root.clone();
    blocking(move || put_in_place(staged, &root)).await?;
    Ok(Outcome::Written(contents))
}

/// A sitemap written and flushed in the staging folder. Dropping it removes
/// the file.
#[derive(Debug)]
struct StagedSitemap {
    /// The media root, open.
    root: OwnedFd,
    /// The staging file's guard.
    staged: Staged,
}

/// Writes `text` to a new staging file, with the mode of a stored file, or
/// returns `None` when the volume has exactly this sitemap already. Blocking.
///
/// - `media`: the media settings.
/// - `text`: the sitemap.
///
/// # Errors
///
/// [`UploadError::Storage`] without `media.root`, which means that the volume
/// is not mounted, and for a staging folder or file that cannot be used;
/// [`UploadError::Random`].
fn stage(media: &MediaSettings, text: &str) -> Result<Option<StagedSitemap>, UploadError> {
    // First, so that nothing is created where the volume is not mounted.
    let root = open_root(media)?;
    let tmp_dir = Arc::new(open_tmp_dir(media)?);
    remove_leftovers(&tmp_dir, &media.tmp_dir);
    if is_in_place(&root, text) {
        return Ok(None);
    }
    let name = sitemap::staging_name(random_name_bytes()?);
    let (mut file, staged) = create_staging_file(&tmp_dir, &media.tmp_dir, name, STORED_FILE_MODE)?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|source| UploadError::Storage {
            action: "cannot write the sitemap to the staging folder",
            key: TMP_DIR_KEY,
            path: staged.path.clone(),
            source,
        })?;
    Ok(Some(StagedSitemap { root, staged }))
}

/// Renames a staged sitemap over the one in place and flushes the folder, so
/// that the new one survives a crash. Blocking.
///
/// - `sitemap`: the staged sitemap ([`stage`]).
/// - `root`: `media.root`, for messages.
///
/// # Errors
///
/// [`UploadError::Storage`].
fn put_in_place(mut sitemap: StagedSitemap, root: &Path) -> Result<(), UploadError> {
    let failed = |action, errno: Errno| UploadError::Storage {
        action,
        key: ROOT_KEY,
        path: root.join(SITEMAP),
        source: errno.into(),
    };
    at::renameat(
        &*sitemap.staged.dir,
        sitemap.staged.name.as_str(),
        &sitemap.root,
        SITEMAP,
    )
    .map_err(|errno| failed(rename_failure(errno), errno))?;
    sitemap.staged.disarm();
    at::fsync(&sitemap.root).map_err(|errno| {
        failed(
            "the new sitemap is in place, but its folder could not be flushed",
            errno,
        )
    })
}

/// What a failed rename over the sitemap means, for the operator.
///
/// - `errno`: the error of `renameat`.
fn rename_failure(errno: Errno) -> &'static str {
    match errno {
        Errno::ISDIR | Errno::NOTEMPTY | Errno::EXIST => {
            "a folder has the sitemap's name, and backend3 removes no folder; move it away"
        }
        Errno::XDEV => {
            "settings.media.tmp_dir is on another file system than settings.media.root, so the \
             sitemap cannot be replaced atomically; put both on the volume"
        }
        _ => "cannot rename the new sitemap into place",
    }
}

/// Whether the volume has exactly this sitemap: a regular file, no symbolic
/// link, with the mode of a stored file and the bytes of `text`. A file that
/// cannot be read is not: replacing it needs only the folder.
///
/// - `root`: the open media root.
/// - `text`: the sitemap.
fn is_in_place(root: &OwnedFd, text: &str) -> bool {
    // `NONBLOCK`, so that a named pipe of that name cannot hold the run up.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let Ok(file) = at::openat(root, SITEMAP, flags, Mode::empty()) else {
        return false;
    };
    let is_stored_file = at::fstat(&file).is_ok_and(|stat| {
        FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile
            && stat.st_mode & 0o7777 == STORED_FILE_MODE
            && u64::try_from(stat.st_size).ok() == u64::try_from(text.len()).ok()
    });
    if !is_stored_file {
        return false;
    }
    let mut stored = Vec::with_capacity(text.len());
    File::from(file).read_to_end(&mut stored).is_ok() && stored == text.as_bytes()
}

/// Removes the staging files of runs that were killed. The caller holds the
/// sitemap's lock, so none of them is still being written. One that cannot be
/// removed is logged and holds nobody up.
///
/// - `dir`: the open staging folder.
/// - `path`: `media.tmp_dir`, for messages.
fn remove_leftovers(dir: &OwnedFd, path: &Path) {
    let entries = match Dir::read_from(dir) {
        Ok(entries) => entries,
        Err(errno) => {
            tracing::warn!(
                path = %path.display(),
                error = %std::io::Error::from(errno),
                "could not look for the staging files of earlier sitemaps"
            );
            return;
        }
    };
    // Collected first: removing entries while the folder is read may skip some.
    let leftovers: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str().ok().map(str::to_owned))
        .filter(|name| sitemap::is_staging_name(name))
        .collect();
    for name in leftovers {
        match at::unlinkat(dir, name.as_str(), AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => {}
            Err(errno) => tracing::warn!(
                path = %path.join(&name).display(),
                error = %std::io::Error::from(errno),
                "could not remove the staging file of an earlier sitemap; it holds no served data"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_rename_failure_says_what_to_fix() {
        for errno in [Errno::ISDIR, Errno::NOTEMPTY, Errno::EXIST] {
            assert!(rename_failure(errno).contains("removes no folder"));
        }
        assert!(rename_failure(Errno::XDEV).contains("settings.media.tmp_dir"));
        assert_eq!(
            rename_failure(Errno::IO),
            "cannot rename the new sitemap into place"
        );
    }

    #[test]
    fn a_volume_error_names_the_setting_and_the_path() {
        let error = GenerateError::from(UploadError::Storage {
            action: rename_failure(Errno::IO),
            key: ROOT_KEY,
            path: Path::new("/data/app/public").join(SITEMAP),
            source: Errno::IO.into(),
        });
        let text = error.to_string();
        assert!(
            text.starts_with(
                "cannot rename the new sitemap into place (settings.media.root: \
                 /data/app/public/sitemap.xml): "
            ),
            "{text}"
        );
    }
}
