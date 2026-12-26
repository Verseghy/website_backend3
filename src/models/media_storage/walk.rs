//! The walk over the uploads volume that adds its files up (ADR 0019 §6): the
//! blocking half of the scan. [`super`] runs it on a thread of its own, bounds
//! its time and stores what it measured; `crate::domain::media_storage` says
//! what counts.
//!
//! **It never leaves the volume.** Every folder is opened relative to the open
//! folder that lists it, as a folder and never through a symbolic link
//! ([`FOLDER_FLAGS`], as the media library opens its own), and every other
//! entry is only looked at, never opened, also without following a link. So
//! what an entry is replaced with while the scan runs is refused by the open
//! itself, and not by a look before it that would be out of date; and a folder
//! that is moved while the scan is inside it stays the folder that was opened.
//! A folder on another device, a mount below the served tree, is not of the
//! volume and is left out.
//!
//! **Its memory does not grow with the number of files.** It reads each folder
//! entry by entry and keeps the open folders on the way down, at most
//! `MAX_DEPTH`, and one sum for each folder at the top.
//!
//! **What may change under it.** The editors go on working. An entry that is
//! gone when the scan looks at it is not counted, and one that moves from one
//! folder to another while the scan runs may be counted twice or not at all.
//! The figures are of the minutes in which the scan ran, not of one instant,
//! which is enough for a measurement of once a day.
//!
//! **Anything else that cannot be read fails the scan**, such as a folder that
//! backend3 may not open: a sum without it would look like a whole one. The
//! error names the folder at the top that it lies in, and nothing below it,
//! because the names there are the editors' own. Folders that go too deep fail
//! it too, and the error says how the operator finds them on the volume.

use std::{
    ffi::CStr,
    io,
    ops::ControlFlow,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};

use rustix::{
    fs::{self as at, AtFlags, Dir, DirEntry, FileType, Mode, OFlags},
    io::Errno,
};

use super::super::{
    media::ROOT_KEY,
    media_library::{FOLDER_FLAGS, trash::TRASH_DIR_KEY},
};
use crate::{
    domain::media_storage::{
        Figures, MAX_DEPTH, PlaceKind, Tally, is_file_systems_own, is_hidden, shown_name,
    },
    settings::MediaSettings,
};

/// Why the walk gave no figures.
#[derive(Debug, thiserror::Error)]
pub enum WalkError {
    /// One of the configured directories cannot be opened or listed: the
    /// volume is not mounted, or its trash folder is a file or a link.
    #[error("{action} ({key}: {}): {source}", .path.display())]
    Storage {
        /// What the walk was doing, and what the operator can do about it.
        action: &'static str,
        /// The setting that names the directory.
        key: &'static str,
        /// The directory.
        path: PathBuf,
        /// The operating system's error.
        source: io::Error,
    },
    /// Something in a place cannot be read, so its sum would not be whole.
    #[error("something in {place} cannot be read: {source}")]
    Unreadable {
        /// The place, in words.
        place: String,
        /// The operating system's error.
        source: io::Error,
    },
    /// The folders of a place go deeper than the scan follows them. The names
    /// below the top stay out of the error, so it gives the command that
    /// shows them to the operator instead.
    #[error(
        "the folders in {place} go more than {MAX_DEPTH} levels deep, and the scan follows them \
         no further; where the volume is mounted, `find {} -mindepth {level} -maxdepth {level} \
         -type d` lists the first ones that are too deep; have them moved further up or deleted \
         for good in the admin's media library",
        .dir.display()
    )]
    TooDeep {
        /// The place, in words.
        place: String,
        /// The configured directory that the place lies in.
        dir: PathBuf,
        /// How many levels below `dir` the first folder that is too deep
        /// lies.
        level: usize,
    },
    /// The served tree holds nothing that counts.
    #[error(
        "the media root has neither a folder nor a file, as the mount point of a volume that is \
         not mounted ({ROOT_KEY}: {}); check the mount",
        .path.display()
    )]
    Empty {
        /// `media.root`.
        path: PathBuf,
    },
    /// The caller's `on_step` ended the walk.
    #[error("the scan was stopped before its end")]
    Stopped,
}

/// What a whole walk measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    /// The figures of every place.
    pub figures: Figures,
    /// How many entries it passed over: hidden ones, `lost+found`, symbolic
    /// links, sockets and other entries that are no file, and mounts. What
    /// lies below a folder that it passes over is not looked at and so is not
    /// in the number.
    pub left_out: u64,
}

/// Called with an entry's name right before each look at it, and again before
/// a folder is opened. `Break` ends the walk. The scan paces the walk with it,
/// and the tests change the tree under it.
pub(super) type OnStep<'a> = &'a mut dyn FnMut(&CStr) -> ControlFlow<()>;

/// Why the walk ended inside a place.
enum Halt {
    /// `on_step` ended it.
    Stopped,
    /// See [`WalkError::TooDeep`].
    TooDeep,
    /// See [`WalkError::Unreadable`].
    Unreadable(Errno),
}

impl From<Errno> for Halt {
    fn from(errno: Errno) -> Self {
        Self::Unreadable(errno)
    }
}

impl Halt {
    /// The walk's error.
    ///
    /// - `place`: where it ended, in words.
    /// - `dir`: the configured directory that the place lies in.
    /// - `below`: how many levels below `dir` the place's own folder lies: 1
    ///   for a folder at the top of it, 0 for `dir` itself.
    fn in_place(self, place: String, dir: &Path, below: usize) -> WalkError {
        match self {
            Self::Stopped => WalkError::Stopped,
            Self::TooDeep => WalkError::TooDeep {
                place,
                dir: dir.to_owned(),
                level: below + MAX_DEPTH,
            },
            Self::Unreadable(errno) => WalkError::Unreadable {
                place,
                source: errno.into(),
            },
        }
    }
}

/// An open folder of the volume.
struct Folder {
    /// Its entries, one after the other.
    entries: Dir,
    /// The device it lies on.
    device: u64,
}

impl Folder {
    /// The folder behind `fd`.
    fn new(fd: OwnedFd) -> Result<Self, Errno> {
        Ok(Self {
            device: at::fstat(&fd)?.st_dev,
            entries: Dir::new(fd)?,
        })
    }

    /// The next entry, `.` and `..` left out; `None` at the end.
    fn next(&mut self) -> Option<Result<DirEntry, Errno>> {
        loop {
            match self.entries.read()? {
                Ok(entry) if matches!(entry.file_name().to_bytes(), b"." | b"..") => {}
                entry => return Some(entry),
            }
        }
    }
}

/// What an entry turned out to be.
enum Found {
    /// A regular file, with its size in bytes.
    File(i64),
    /// A folder of the volume, open.
    Folder(Folder),
    /// Nothing that counts, or nothing any more.
    Nothing,
}

/// A walk under way.
struct Walk<'a> {
    /// See [`OnStep`].
    on_step: OnStep<'a>,
    /// See [`Measured::left_out`].
    left_out: u64,
}

impl Walk<'_> {
    /// Tells the caller of the next step.
    fn step(&mut self, name: &CStr) -> Result<(), Halt> {
        match (self.on_step)(name) {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(Halt::Stopped),
        }
    }

    /// Counts an entry that is passed over.
    fn leave_out(&mut self) -> Found {
        self.left_out = self.left_out.saturating_add(1);
        Found::Nothing
    }

    /// Looks at an entry, and opens it when it is a folder.
    ///
    /// - `folder`: the open folder that lists it.
    /// - `name`: its name there.
    fn look(&mut self, folder: &Folder, name: &CStr) -> Result<Found, Halt> {
        if is_hidden(name.to_bytes()) {
            return Ok(self.leave_out());
        }
        self.step(name)?;
        let parent = folder.entries.fd()?;
        let stat = match at::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            // Deleted or moved away since it was listed.
            Err(Errno::NOENT) => return Ok(Found::Nothing),
            stat => stat?,
        };
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => return Ok(Found::File(stat.st_size)),
            FileType::Directory => {}
            _ => return Ok(self.leave_out()),
        }
        self.step(name)?;
        match at::openat(parent, name, FOLDER_FLAGS, Mode::empty()) {
            Ok(fd) => {
                let below = Folder::new(fd)?;
                Ok(if below.device == folder.device {
                    Found::Folder(below)
                } else {
                    self.leave_out()
                })
            }
            Err(Errno::NOENT) => Ok(Found::Nothing),
            // No folder any more: a link or a file took its name meanwhile.
            Err(Errno::NOTDIR | Errno::LOOP) => Ok(self.leave_out()),
            Err(errno) => Err(errno.into()),
        }
    }

    /// Adds up every file in `folder`, at any depth.
    fn tally(&mut self, folder: Folder) -> Result<Tally, Halt> {
        let mut tally = Tally::default();
        let mut open = vec![folder];
        while let Some(folder) = open.last_mut() {
            let Some(entry) = folder.next() else {
                open.pop();
                continue;
            };
            match self.look(folder, entry?.file_name())? {
                Found::File(size) => tally.count(size),
                Found::Folder(_) if open.len() == MAX_DEPTH => return Err(Halt::TooDeep),
                Found::Folder(below) => open.push(below),
                Found::Nothing => {}
            }
        }
        Ok(tally)
    }

    /// Measures the served tree: each folder at its top, and the files beside
    /// them.
    ///
    /// - `root`: `media.root`. It may be reached through a link, unlike
    ///   anything below it: it is the operator's setting.
    /// - `figures`: gets the places.
    fn served_tree(&mut self, root: &Path, figures: &mut Figures) -> Result<(), WalkError> {
        let mut top = at::open(
            root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .and_then(Folder::new)
        .map_err(|errno| WalkError::Storage {
            action: "cannot open the media root; mount the media volume there, or create the \
                     directory in a local environment",
            key: ROOT_KEY,
            path: root.to_owned(),
            source: errno.into(),
        })?;
        let mut beside = Tally::default();
        while let Some(entry) = top.next() {
            let entry = entry.map_err(|errno| {
                Halt::from(errno).in_place("the top of the media root".to_owned(), root, 0)
            })?;
            let name = entry.file_name();
            if is_file_systems_own(name.to_bytes()) {
                self.leave_out();
                continue;
            }
            let shown = shown_name(name.to_bytes());
            let place = |halt: Halt| {
                halt.in_place(format!("{shown:?} at the top of the media root"), root, 1)
            };
            match self.look(&top, name).map_err(place)? {
                Found::File(size) => beside.count(size),
                Found::Folder(folder) => {
                    let tally = self.tally(folder).map_err(place)?;
                    figures.add(PlaceKind::Folder, shown.clone(), tally);
                }
                Found::Nothing => {}
            }
        }
        figures.add(PlaceKind::Root, String::new(), beside);
        if figures.is_empty() {
            return Err(WalkError::Empty {
                path: root.to_owned(),
            });
        }
        Ok(())
    }

    /// Measures the media trash. It has no folder until the first deletion
    /// makes it, and then holds nothing.
    ///
    /// - `trash_dir`: `media.trash_dir`, never opened through a link, as the
    ///   media library opens it.
    /// - `figures`: gets the place.
    fn trash(&mut self, trash_dir: &Path, figures: &mut Figures) -> Result<(), WalkError> {
        let tally = match at::open(trash_dir, FOLDER_FLAGS, Mode::empty()).and_then(Folder::new) {
            Ok(folder) => self
                .tally(folder)
                .map_err(|halt| halt.in_place("the media trash".to_owned(), trash_dir, 0))?,
            Err(Errno::NOENT) => Tally::default(),
            Err(errno) => {
                return Err(WalkError::Storage {
                    action: "cannot open the media trash folder",
                    key: TRASH_DIR_KEY,
                    path: trash_dir.to_owned(),
                    source: errno.into(),
                });
            }
        };
        figures.add(PlaceKind::Trash, String::new(), tally);
        Ok(())
    }
}

/// Measures the volume: the served tree, then the media trash.
///
/// - `media`: the media settings; `root` and `trash_dir` are used.
/// - `on_step`: see [`OnStep`].
///
/// # Errors
///
/// Every [`WalkError`]; nothing is measured then.
pub(super) fn measure(media: &MediaSettings, on_step: OnStep<'_>) -> Result<Measured, WalkError> {
    let mut walk = Walk {
        on_step,
        left_out: 0,
    };
    let mut figures = Figures::default();
    walk.served_tree(&media.root, &mut figures)?;
    walk.trash(&media.trash_dir, &mut figures)?;
    Ok(Measured {
        figures,
        left_out: walk.left_out,
    })
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        ffi::OsStr,
        fs,
        os::unix::{
            ffi::OsStrExt,
            fs::{PermissionsExt, symlink},
        },
    };

    use proptest::prelude::*;

    use super::*;
    use crate::domain::{base_url::BaseUrl, media_storage::PlaceFigures};

    /// The size of the file that lies outside the volume. No sum of a test
    /// reaches it, so a scan that left the volume shows.
    const OUTSIDE: usize = 1 << 20;

    /// A volume below the git-ignored `target/tmp`, with a folder outside of
    /// it, removed on drop. The label and the process id keep tests and
    /// processes apart.
    struct Volume {
        base: PathBuf,
        media: MediaSettings,
    }

    impl Volume {
        fn new(label: &str) -> Self {
            let base = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/tmp")
                .join(format!("media-walk-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            let media = MediaSettings {
                root: base.join("public"),
                tmp_dir: base.join("tmp"),
                trash_dir: base.join("trash"),
                min_free_bytes: 0,
                public_base_url: BaseUrl::parse("http://localhost/storage").expect("a base URL"),
                serve_storage: false,
            };
            fs::create_dir_all(&media.root).expect("create the root");
            let volume = Self { base, media };
            volume.write("outside/secret.bin", OUTSIDE);
            volume
        }

        /// A path of the volume.
        fn path(&self, path: impl AsRef<Path>) -> PathBuf {
            self.base.join(path)
        }

        /// Writes a file of `size` bytes, and the folders on its way.
        fn write(&self, path: impl AsRef<Path>, size: usize) {
            let path = self.path(path);
            fs::create_dir_all(path.parent().expect("a folder")).expect("create the folder");
            fs::write(path, vec![0; size]).expect("write the file");
        }

        fn folder(&self, path: impl AsRef<Path>) {
            fs::create_dir_all(self.path(path)).expect("create the folder");
        }

        /// Makes `path` a link to `target`.
        fn link(&self, path: impl AsRef<Path>, target: impl AsRef<Path>) {
            symlink(target, self.path(path)).expect("make the link");
        }

        /// Puts a link to the outside folder in the place of `path`, whose
        /// content goes on under another name.
        fn swap_for_a_link(&self, path: &str) {
            fs::rename(self.path(path), self.path("moved")).expect("move it away");
            self.link(path, self.path("outside"));
        }

        fn measure(&self) -> Result<Measured, WalkError> {
            measure(&self.media, &mut |_| ControlFlow::Continue(()))
        }

        /// Measures while `change` runs before the step number `step` that is
        /// about `name`: 1 is the look at it, 2 the open of a folder.
        fn measure_while(
            &self,
            name: &CStr,
            step: usize,
            change: impl Fn(&Self),
        ) -> Result<Measured, WalkError> {
            let mut steps = 0;
            let measured = measure(&self.media, &mut |stepped| {
                if stepped == name {
                    steps += 1;
                    if steps == step {
                        change(self);
                    }
                }
                ControlFlow::Continue(())
            });
            assert!(steps >= step, "the change was never made");
            measured
        }
    }

    impl Drop for Volume {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn row(kind: PlaceKind, name: &str, bytes: i64, files: i64) -> PlaceFigures {
        PlaceFigures {
            kind,
            name: name.to_owned(),
            bytes,
            files,
        }
    }

    /// The rows of a walk: its folders, then the files beside them and the
    /// trash, both of which it always measures.
    fn rows(
        folders: &[(&str, i64, i64)],
        root: (i64, i64),
        trash: (i64, i64),
    ) -> Vec<PlaceFigures> {
        folders
            .iter()
            .map(|(name, bytes, files)| row(PlaceKind::Folder, name, *bytes, *files))
            .chain([
                row(PlaceKind::Root, "", root.0, root.1),
                row(PlaceKind::Trash, "", trash.0, trash.1),
            ])
            .collect()
    }

    /// Asserts what a walk measured.
    #[track_caller]
    fn assert_measured(
        measured: Result<Measured, WalkError>,
        expected: &[PlaceFigures],
        left_out: u64,
    ) {
        let measured = measured.expect("measured");
        assert_eq!(measured.figures.into_places(), expected);
        assert_eq!(measured.left_out, left_out, "entries left out");
    }

    #[test]
    fn each_folder_at_the_top_has_the_files_of_every_depth() {
        let volume = Volume::new("depths");
        volume.write("public/uploads/a.pdf", 10);
        volume.write("public/uploads/2026/b.jpg", 200);
        volume.write("public/uploads/2026/ősz/c.jpg", 3000);
        volume.write("public/uploads/2026/ősz/üres.txt", 0);
        volume.write("public/posts_images/index/d.jpg", 4);
        volume.folder("public/authors_images");
        volume.folder("public/uploads/üres mappa");
        volume.write("public/sitemap.xml", 50);
        volume.write("trash/17/e.jpg", 6);
        volume.write("trash/18/mappa/f.jpg", 7);
        volume.write("tmp/upload.part", 9999);
        assert_measured(
            volume.measure(),
            &rows(
                &[
                    ("authors_images", 0, 0),
                    ("posts_images", 4, 1),
                    ("uploads", 3210, 4),
                ],
                (50, 1),
                (13, 2),
            ),
            0,
        );
    }

    #[test]
    fn a_symbolic_link_is_never_followed() {
        let volume = Volume::new("links");
        volume.write("public/uploads/a.pdf", 10);
        for (path, target) in [
            ("public/folder", "outside"),
            ("public/file", "outside/secret.bin"),
            ("public/uploads/folder", "outside"),
            ("public/uploads/file", "outside/secret.bin"),
            ("public/uploads/parent", "public"),
            ("public/uploads/itself", "public/uploads"),
            ("public/uploads/dangling", "nowhere"),
        ] {
            volume.link(path, volume.path(target));
        }
        volume.link("public/uploads/above", "..");
        assert_measured(
            volume.measure(),
            &rows(&[("uploads", 10, 1)], (0, 0), (0, 0)),
            8,
        );
    }

    #[test]
    fn a_file_with_two_names_counts_for_each() {
        let volume = Volume::new("hard-links");
        volume.write("public/uploads/a.pdf", 10);
        volume.folder("public/pages");
        fs::hard_link(
            volume.path("public/uploads/a.pdf"),
            volume.path("public/pages/b.pdf"),
        )
        .expect("link the file");
        assert_measured(
            volume.measure(),
            &rows(&[("pages", 10, 1), ("uploads", 10, 1)], (0, 0), (0, 0)),
            0,
        );
    }

    #[test]
    fn hidden_entries_and_those_that_are_no_file_are_left_out() {
        let volume = Volume::new("left-out");
        volume.write("public/uploads/a.pdf", 10);
        volume.write("public/.gitignore", 100);
        volume.write("public/.hidden/b.pdf", 100);
        volume.write("public/uploads/.c.pdf", 100);
        at::mknodat(
            at::CWD,
            volume.path("public/uploads/pipe"),
            FileType::Fifo,
            Mode::RUSR,
            0,
        )
        .expect("make the pipe");
        assert_measured(
            volume.measure(),
            &rows(&[("uploads", 10, 1)], (0, 0), (0, 0)),
            4,
        );
    }

    #[test]
    fn the_file_systems_own_folder_is_left_out_at_the_top_only() {
        let volume = Volume::new("lost-found");
        volume.write("public/uploads/lost+found/a.pdf", 10);
        volume.folder("public/lost+found");
        let mode = |mode| {
            let folder = volume.path("public/lost+found");
            fs::set_permissions(folder, fs::Permissions::from_mode(mode)).expect("chmod");
        };
        mode(0o000);
        let measured = volume.measure();
        mode(0o755);
        assert_measured(measured, &rows(&[("uploads", 10, 1)], (0, 0), (0, 0)), 1);
    }

    #[test]
    fn a_folder_that_cannot_be_read_fails_the_scan_without_its_name() {
        let volume = Volume::new("unreadable");
        volume.write("public/uploads/a.pdf", 10);
        volume.write("public/uploads/titkos nevű mappa/b.pdf", 10);
        let mode = |mode| {
            let folder = volume.path("public/uploads/titkos nevű mappa");
            fs::set_permissions(folder, fs::Permissions::from_mode(mode)).expect("chmod");
        };
        mode(0o000);
        let measured = volume.measure();
        mode(0o755);
        let error = measured.expect_err("a sum without the folder is not whole");
        assert!(matches!(error, WalkError::Unreadable { .. }), "{error:?}");
        assert_eq!(
            error.to_string(),
            "something in \"uploads\" at the top of the media root cannot be read: Permission \
             denied (os error 13)"
        );
    }

    #[test]
    fn a_name_that_is_no_utf_8_is_counted() {
        let volume = Volume::new("bytes");
        let public = |bytes: &[u8]| Path::new("public").join(OsStr::from_bytes(bytes));
        volume.write(public(b"uploads/k\xe9p.jpg"), 10);
        volume.write(public(b"k\xe9pek/a.jpg"), 3);
        volume.write(public(b"k\xe8pek/b.jpg"), 4);
        volume.write(public(b"\xff.jpg"), 5);
        assert_measured(
            volume.measure(),
            &rows(
                &[("k\u{fffd}pek", 7, 2), ("uploads", 10, 1)],
                (5, 1),
                (0, 0),
            ),
            0,
        );
    }

    #[test]
    fn what_is_gone_when_the_scan_looks_at_it_is_not_counted() {
        for (name, step, gone) in [
            (c"a.pdf", 1, "public/uploads/a.pdf"),
            (c"mappa", 1, "public/uploads/mappa"),
            (c"mappa", 2, "public/uploads/mappa"),
        ] {
            let volume = Volume::new(&format!("gone-{}-{step}", name.to_string_lossy()));
            volume.write("public/uploads/a.pdf", 10);
            volume.write("public/uploads/mappa/b.pdf", 200);
            volume.write("public/uploads/c.pdf", 3000);
            let measured = volume.measure_while(name, step, |volume| {
                let gone = volume.path(gone);
                if gone.is_dir() {
                    fs::remove_dir_all(gone).expect("remove the folder");
                } else {
                    fs::remove_file(gone).expect("remove the file");
                }
            });
            let left = if name == c"a.pdf" { 3200 } else { 3010 };
            assert_measured(measured, &rows(&[("uploads", left, 2)], (0, 0), (0, 0)), 0);
        }
    }

    #[test]
    fn a_folder_that_vanishes_at_the_top_has_no_row() {
        let volume = Volume::new("gone-top");
        volume.write("public/uploads/a.pdf", 10);
        volume.folder("public/pages");
        let measured = volume.measure_while(c"pages", 2, |volume| {
            fs::remove_dir(volume.path("public/pages")).expect("remove the folder");
        });
        assert_measured(measured, &rows(&[("uploads", 10, 1)], (0, 0), (0, 0)), 0);
    }

    #[test]
    fn an_entry_that_is_swapped_for_a_link_while_the_scan_runs_is_not_followed() {
        for (path, name, step) in [
            // A file and a folder, before the scan looks at them.
            ("public/uploads/a.pdf", c"a.pdf", 1),
            ("public/uploads/mappa", c"mappa", 1),
            // A folder, between the look at it and its open.
            ("public/uploads/mappa", c"mappa", 2),
        ] {
            let volume = Volume::new(&format!("swap-{}-{step}", name.to_string_lossy()));
            volume.write("public/uploads/a.pdf", 10);
            volume.write("public/uploads/mappa/b.pdf", 200);
            let measured = volume.measure_while(name, step, |volume| volume.swap_for_a_link(path));
            let left = if name == c"a.pdf" { 200 } else { 10 };
            assert_measured(measured, &rows(&[("uploads", left, 1)], (0, 0), (0, 0)), 1);
        }
    }

    #[test]
    fn a_folder_that_is_swapped_for_a_link_at_the_top_has_no_row() {
        let volume = Volume::new("swap-top");
        volume.write("public/uploads/a.pdf", 10);
        volume.write("public/pages/b.pdf", 200);
        let measured = volume.measure_while(c"pages", 2, |volume| {
            volume.swap_for_a_link("public/pages");
        });
        assert_measured(measured, &rows(&[("uploads", 10, 1)], (0, 0), (0, 0)), 1);
    }

    #[test]
    fn the_scan_stays_in_the_folder_it_opened_when_its_name_becomes_a_link() {
        let volume = Volume::new("swap-inside");
        volume.write("public/uploads/mappa/b.pdf", 200);
        // The scan is inside `mappa` when it looks at `b.pdf`.
        let measured = volume.measure_while(c"b.pdf", 1, |volume| {
            volume.swap_for_a_link("public/uploads/mappa");
        });
        assert_measured(measured, &rows(&[("uploads", 200, 1)], (0, 0), (0, 0)), 0);
    }

    #[test]
    fn a_folder_on_another_device_is_not_of_the_volume() {
        let volume = Volume::new("device");
        volume.write("public/uploads/a.pdf", 10);
        volume.write("public/uploads/mount/b.pdf", 200);
        let open = |path| at::open(volume.path(path), FOLDER_FLAGS, Mode::empty()).expect("open");
        let mut folder = Folder::new(open("public/uploads")).expect("the folder");
        // Without the right to mount one, the test moves the folder itself to
        // another device number, so that the one below lies on another.
        folder.device = folder.device.wrapping_add(1);
        let mut walk = Walk {
            on_step: &mut |_| ControlFlow::Continue(()),
            left_out: 0,
        };
        let tally = walk.tally(folder).unwrap_or_else(|_| panic!("a sum"));
        assert_eq!(
            tally,
            Tally {
                bytes: 10,
                files: 1
            }
        );
        assert_eq!(walk.left_out, 1);
    }

    #[test]
    fn a_volume_that_is_not_mounted_is_no_figure() {
        let volume = Volume::new("unmounted");
        let empty = |volume: &Volume| {
            let error = volume.measure().expect_err("no figure");
            assert!(matches!(error, WalkError::Empty { .. }), "{error:?}");
            assert!(error.to_string().contains("settings.media.root"), "{error}");
        };
        empty(&volume);
        // None of these is a folder or a file of the served tree.
        volume.folder("public/lost+found");
        volume.write("public/.gitignore", 1);
        volume.link("public/link", volume.path("outside"));
        volume.write("trash/17/a.pdf", 1);
        empty(&volume);
        fs::remove_dir_all(&volume.media.root).expect("remove the root");
        let error = volume.measure().expect_err("no figure");
        assert!(
            matches!(&error, WalkError::Storage { key: ROOT_KEY, .. }),
            "{error:?}"
        );
        assert!(
            error.to_string().contains("mount the media volume"),
            "{error}"
        );
    }

    #[test]
    fn a_folder_without_a_file_is_a_figure() {
        let volume = Volume::new("only-a-folder");
        volume.folder("public/uploads");
        assert_measured(
            volume.measure(),
            &rows(&[("uploads", 0, 0)], (0, 0), (0, 0)),
            0,
        );
    }

    #[test]
    fn a_trash_folder_that_is_a_link_or_a_file_fails_the_scan() {
        let volume = Volume::new("trash-link");
        volume.write("public/uploads/a.pdf", 10);
        let refused = |volume: &Volume| {
            let error = volume.measure().expect_err("no figure");
            assert!(
                matches!(
                    &error,
                    WalkError::Storage {
                        key: TRASH_DIR_KEY,
                        ..
                    }
                ),
                "{error:?}"
            );
        };
        volume.link("trash", volume.path("outside"));
        refused(&volume);
        fs::remove_file(volume.path("trash")).expect("remove the link");
        volume.write("trash", 1);
        refused(&volume);
    }

    /// Makes `depth` folders in one another below `top`, with a file of one
    /// byte in the last, whose path it returns.
    fn nested(volume: &Volume, top: &str, depth: usize) -> PathBuf {
        let folders: PathBuf = std::iter::repeat_n("m", depth).collect();
        let last = Path::new(top).join(folders);
        volume.write(last.join("a"), 1);
        volume.path(last)
    }

    #[test]
    fn folders_that_go_too_deep_fail_the_scan_with_the_command_that_finds_them() {
        let measured = rows(&[("uploads", 1, 1)], (0, 0), (1, 1));
        for (label, top, place) in [
            ("deep", "public/uploads", "\"uploads\""),
            ("deep-trash", "trash", "the media trash"),
        ] {
            let volume = Volume::new(label);
            // The place's own folder is the first level.
            nested(&volume, "public/uploads", MAX_DEPTH - 1);
            nested(&volume, "trash", MAX_DEPTH - 1);
            assert_measured(volume.measure(), &measured, 0);

            let too_deep = nested(&volume, top, MAX_DEPTH);
            let error = volume.measure().expect_err("too deep");
            assert!(matches!(error, WalkError::TooDeep { .. }), "{error:?}");
            let error = error.to_string();
            assert!(error.contains(place), "{error}");
            // `find` counts the levels from the directory that it is given.
            let dir = if top == "trash" {
                &volume.media.trash_dir
            } else {
                &volume.media.root
            };
            let level = too_deep
                .strip_prefix(dir)
                .expect("below the directory")
                .components()
                .count();
            let command = format!(
                "`find {} -mindepth {level} -maxdepth {level} -type d`",
                dir.display()
            );
            assert!(error.contains(&command), "{error}");
            assert!(!error.contains("m/m"), "nothing below the top: {error}");
        }
    }

    #[test]
    fn the_walk_ends_at_the_step_that_breaks_it() {
        let volume = Volume::new("stopped");
        for file in 0..20 {
            volume.write(format!("public/uploads/{file}.pdf"), 1);
        }
        for allowed in [0, 1, 2, 7] {
            let mut steps = 0;
            let measured = measure(&volume.media, &mut |_| {
                if steps == allowed {
                    return ControlFlow::Break(());
                }
                steps += 1;
                ControlFlow::Continue(())
            });
            assert!(matches!(measured, Err(WalkError::Stopped)), "{allowed}");
            assert_eq!(steps, allowed);
        }
    }

    /// A tree of the property: each file's path below the root, in folders
    /// two deep at most, with its size.
    fn tree() -> impl Strategy<Value = BTreeMap<Vec<String>, usize>> {
        let folder = "[a-c]";
        let file = "[x-z]";
        prop::collection::btree_map(
            (prop::collection::vec(folder, 0..3), file).prop_map(|(mut path, file)| {
                path.push(file);
                path
            }),
            0_usize..300,
            1..12,
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        #[test]
        fn every_file_is_counted_once_in_its_place(served in tree(), trashed in tree()) {
            let volume = Volume::new("property");
            let mut expected = Figures::default();
            expected.add(PlaceKind::Root, String::new(), Tally::default());
            expected.add(PlaceKind::Trash, String::new(), Tally::default());
            for (top, files) in [("public", &served), ("trash", &trashed)] {
                for (path, size) in files {
                    volume.write(Path::new(top).join(path.iter().collect::<PathBuf>()), *size);
                    let (kind, name) = match (top, path.as_slice()) {
                        ("trash", _) => (PlaceKind::Trash, String::new()),
                        (_, [_]) => (PlaceKind::Root, String::new()),
                        (_, [folder, ..]) => (PlaceKind::Folder, folder.clone()),
                        (_, []) => unreachable!("a path has a file"),
                    };
                    let bytes = i64::try_from(*size).expect("a small file");
                    expected.add(kind, name, Tally { bytes, files: 1 });
                }
            }
            let measured = volume.measure().expect("measured");
            prop_assert_eq!(measured.figures, expected);
            prop_assert_eq!(measured.left_out, 0);
        }
    }
}
