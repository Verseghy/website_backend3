//! What the uploads volume holds: the rules of the daily scan behind the
//! dashboard's section "Media storage" (ADR 0019 §6; parity NEW-12), and what
//! the section says of it.
//!
//! The scan adds up the files of each folder at the top of the served tree
//! (ADR 0015 §3), so that an account that manages the media sees what fills
//! the volume. The walk itself is `crate::models::media_storage`'s; here
//! stands what counts, how much work it may take, and how the figures are put
//! in order.
//!
//! **What counts.** Every regular file, by its size as the media library
//! shows it (its length, not the blocks it takes on the disk):
//!
//! - below a folder at the top of the served tree, for that folder
//!   ([`PlaceKind::Folder`]), an empty folder with no file included;
//! - directly at the top, beside the folders, such as the sitemap, for a row
//!   of its own ([`PlaceKind::Root`]), so that the total misses nothing;
//! - in the media trash, for a row of its own ([`PlaceKind::Trash`]): the
//!   files that an editor deleted take their room until they are deleted for
//!   good, by hand or after 30 days (ADR 0015 §5).
//!
//! **What does not.**
//!
//! - An entry whose name begins with a dot ([`is_hidden`]): no media server
//!   gives one out and no list of the media library shows one, so no editor
//!   could find what the figure speaks of. The file system's own bookkeeping
//!   has such names too.
//! - `lost+found` ([`is_file_systems_own`]): the file system makes it at the
//!   top of a volume, for its administrator alone.
//! - The staging directory (`settings.media.tmp_dir`): what lies there is an
//!   upload under way, or the leftover of an interrupted one, which is the
//!   operator's matter and which nobody can act on in the admin.
//!
//! **A file with several names** (hard links) counts once for each name that
//! counts. Only the import makes such names: it links a picture of a body from
//! its temporary name to its own (`crate::tasks::import_mysql`), and the
//! temporary one begins with a dot, so the picture counts once even where a
//! run that was cut off left both. Telling the names of one file apart would
//! mean to remember every file with more than one, so the memory of a scan
//! would grow with the volume.

use std::{collections::BTreeMap, time::Duration};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// How long a scan may take, the wait for another one in the same process
/// included. A scan that takes longer fails, and gives no figure.
///
/// The served tree held about 6,000 files when ADR 0015 measured it, whose
/// names and sizes are read in seconds, so ten minutes mean a volume that
/// hangs, not one that has grown. The bound also stays well below the 30
/// minutes after which the queue takes a running job for lost and hands it out
/// again (`queue.reaper` in `config/production.yaml`).
pub const SCAN_LIMIT: Duration = Duration::from_mins(10);

/// How deep the scan follows the folders of a place, whose own folder is the
/// first level. Each open folder on the way down costs a file descriptor and a
/// buffer, so there is a limit, and nobody sorts files into 64 levels. The
/// media library itself sets none (`super::media_paths` checks each name of a
/// path and never counts them), so a deeper tree can be made there. It fails
/// the scan, which gives no figure without its lower part, and the error says
/// how the operator finds it.
pub const MAX_DEPTH: usize = 64;

/// After how many steps the scan makes a pause ([`pause_after`]).
pub const STEPS_PER_PAUSE: u32 = 256;

/// The longest pause ([`pause_after`]). A scan that was given up, by its bound or
/// because the process stops, notices it after the pause it is in, so a pause
/// as long as slow work would keep a stopping process waiting for as long.
const LONGEST_PAUSE: Duration = Duration::from_secs(1);

/// How many folders the dashboard names: the largest ones. How many more there
/// are is a number beside them ([`Measurement::other_folders`]). It keeps the
/// cached value below the 64 KiB of ADR 0016 §2 whatever the folders are
/// called.
pub const FOLDER_ROWS: usize = 20;

/// Whether the name of an entry keeps it out of the figures, with everything
/// below it: it begins with a dot (module documentation, "What does not").
///
/// - `name`: the entry's name as the file system has it, which need not be
///   UTF-8.
#[must_use]
pub fn is_hidden(name: &[u8]) -> bool {
    name.first() == Some(&b'.')
}

/// Whether an entry at the top of a volume is the file system's own
/// `lost+found` (module documentation, "What does not"). Only there: a folder
/// of that name further down is somebody's.
///
/// - `name`: the entry's name as the file system has it.
#[must_use]
pub fn is_file_systems_own(name: &[u8]) -> bool {
    name == b"lost+found"
}

/// The name of a folder as text: PostgreSQL and JSON hold only UTF-8, and a
/// file system any bytes. What is no UTF-8 becomes U+FFFD, the replacement
/// character. Two folders whose names then read the same share one row
/// ([`Figures::add`]), so that the total keeps both.
///
/// - `name`: the folder's name as the file system has it.
#[must_use]
pub fn shown_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

/// How long the scan pauses after `work`: as long as the work took, and at
/// most a second ([`LONGEST_PAUSE`]). So while [`STEPS_PER_PAUSE`] steps take a
/// second or less, the scan uses the disk for half of the time, and the
/// requests that read the same volume get the other half. On a disk so slow
/// that they take longer, the pause stays a second and the scan's share grows:
/// ten seconds of work are followed by one of rest.
///
/// - `work`: how long the last [`STEPS_PER_PAUSE`] steps took.
#[must_use]
pub fn pause_after(work: Duration) -> Duration {
    work.min(LONGEST_PAUSE)
}

/// What a row of the figures is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// A folder at the top of the served tree, with everything below it.
    Folder,
    /// The files directly at the top of the served tree.
    Root,
    /// The media trash.
    Trash,
}

impl PlaceKind {
    /// Every kind, in the order of the page.
    pub const ALL: [Self; 3] = [Self::Folder, Self::Root, Self::Trash];

    /// The kind as `media_storage_folders.kind` holds it; the CHECK
    /// `media_storage_folders_kind_known` lists the same three.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Root => "root",
            Self::Trash => "trash",
        }
    }

    /// The kind of a code, or `None` for a text that is none.
    ///
    /// - `code`: a value of `media_storage_folders.kind`.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }
}

/// Some files, added up. A sum that would pass the range stays at its end
/// instead of turning negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tally {
    /// Their sizes in bytes, added up.
    pub bytes: i64,
    /// How many they are.
    pub files: i64,
}

impl Tally {
    /// Counts one more file.
    ///
    /// - `size`: its size in bytes; a negative one, which only a damaged file
    ///   system could report, counts as zero.
    pub fn count(&mut self, size: i64) {
        *self = self.plus(Self {
            bytes: size.max(0),
            files: 1,
        });
    }

    /// Both together.
    ///
    /// - `other`: the files to add.
    #[must_use]
    pub const fn plus(self, other: Self) -> Self {
        Self {
            bytes: self.bytes.saturating_add(other.bytes),
            files: self.files.saturating_add(other.files),
        }
    }
}

/// The figures of one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceFigures {
    /// What the row is about.
    pub kind: PlaceKind,
    /// The folder's own name, never a path; empty for the other two kinds.
    pub name: String,
    /// The sizes of its files added up, in bytes.
    pub bytes: i64,
    /// How many files it has.
    pub files: i64,
}

impl PlaceFigures {
    /// The row's figures without its name.
    const fn tally(&self) -> Tally {
        Tally {
            bytes: self.bytes,
            files: self.files,
        }
    }
}

/// What a scan has measured so far. It grows with the number of folders at the
/// top of the served tree, never with the number of files.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Figures {
    /// The figures of each place.
    places: BTreeMap<(PlaceKind, String), Tally>,
}

impl Figures {
    /// Adds the files of a place; a place that is there already gets them on
    /// top.
    ///
    /// - `kind`: what the place is.
    /// - `name`: the folder's name ([`shown_name`]); empty for the other two
    ///   kinds.
    /// - `tally`: its files, none for an empty folder.
    pub fn add(&mut self, kind: PlaceKind, name: String, tally: Tally) {
        let place = self.places.entry((kind, name)).or_default();
        *place = place.plus(tally);
    }

    /// Whether the served tree has neither a folder nor a file. The mount
    /// point of a volume that is not mounted looks like this, so the scan then
    /// fails instead of saying that the volume holds nothing. The media trash
    /// does not count: it stands beside the served tree.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.places.iter().any(|((kind, _), tally)| match kind {
            PlaceKind::Folder => true,
            PlaceKind::Root => tally.files > 0,
            PlaceKind::Trash => false,
        })
    }

    /// Everything that was measured, added up.
    #[must_use]
    pub fn total(&self) -> Tally {
        self.places
            .values()
            .copied()
            .fold(Tally::default(), Tally::plus)
    }

    /// The rows to store, by kind and name.
    #[must_use]
    pub fn into_places(self) -> Vec<PlaceFigures> {
        self.places
            .into_iter()
            .map(|((kind, name), tally)| PlaceFigures {
                kind,
                name,
                bytes: tally.bytes,
                files: tally.files,
            })
            .collect()
    }
}

/// The figures of the last good scan, as the dashboard shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measurement {
    /// When the scan began.
    pub measured_at: DateTime<Utc>,
    /// The bytes of every place, those that are not named included.
    pub total_bytes: i64,
    /// The files of every place, those that are not named included.
    pub total_files: i64,
    /// At most [`FOLDER_ROWS`] folders, the largest first; then the files
    /// beside the folders, if there are any; then the media trash.
    pub places: Vec<PlaceFigures>,
    /// How many more folders there are.
    pub other_folders: i64,
}

impl Measurement {
    /// The figures of a scan in the order of the page. Folders of the same
    /// size stand by their names, so the order never depends on the
    /// database's.
    ///
    /// - `measured_at`: when the scan began.
    /// - `places`: the stored rows, in any order.
    #[must_use]
    pub fn new(measured_at: DateTime<Utc>, places: Vec<PlaceFigures>) -> Self {
        let total = places
            .iter()
            .map(PlaceFigures::tally)
            .fold(Tally::default(), Tally::plus);
        let (mut folders, mut rest): (Vec<_>, Vec<_>) = places
            .into_iter()
            .partition(|place| place.kind == PlaceKind::Folder);
        folders.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        let other_folders = folders.len().saturating_sub(FOLDER_ROWS);
        folders.truncate(FOLDER_ROWS);
        rest.retain(|place| place.kind != PlaceKind::Root || place.files > 0);
        rest.sort_by_key(|place| place.kind);
        folders.append(&mut rest);
        Self {
            measured_at,
            total_bytes: total.bytes,
            total_files: total.files,
            places: folders,
            other_folders: i64::try_from(other_folders).unwrap_or(i64::MAX),
        }
    }
}

/// What the dashboard's section says: the last figures, if there are any, and
/// whether a later scan failed. Without either, no scan has ended yet.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MediaStorage {
    /// The last good scan's figures; `None` before the first.
    pub measurement: Option<Measurement>,
    /// When the last scan began, if it failed; `None` when it succeeded, and
    /// when there was none.
    pub failed_at: Option<DateTime<Utc>>,
}

impl MediaStorage {
    /// The section from what is stored. A failure matters only until a later
    /// scan succeeds, so one that began before the last good scan, or with it,
    /// is left out.
    ///
    /// - `measured_at`: when the last good scan began, if there was one.
    /// - `failed_at`: when the last failed scan began, if there was one.
    /// - `places`: the last good scan's rows, in any order.
    #[must_use]
    pub fn new(
        measured_at: Option<DateTime<Utc>>,
        failed_at: Option<DateTime<Utc>>,
        places: Vec<PlaceFigures>,
    ) -> Self {
        Self {
            measurement: measured_at.map(|at| Measurement::new(at, places)),
            failed_at: failed_at
                .filter(|failed| measured_at.is_none_or(|measured| *failed > measured)),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use proptest::prelude::*;

    use super::*;

    /// An instant of the tests, `minutes` after the first.
    fn at(minutes: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).expect("instant") + TimeDelta::minutes(minutes)
    }

    fn place(kind: PlaceKind, name: &str, bytes: i64, files: i64) -> PlaceFigures {
        PlaceFigures {
            kind,
            name: name.to_owned(),
            bytes,
            files,
        }
    }

    fn folder(name: &str, bytes: i64) -> PlaceFigures {
        place(PlaceKind::Folder, name, bytes, 1)
    }

    fn names(measurement: &Measurement) -> Vec<&str> {
        measurement
            .places
            .iter()
            .map(|place| place.name.as_str())
            .collect()
    }

    /// The rows of a scan as the database can hold them: each place once, and
    /// a name for a folder only.
    fn stored() -> impl Strategy<Value = Vec<PlaceFigures>> {
        let figures = (0..=i64::MAX, 0..=i64::MAX);
        (
            prop::collection::btree_map("[a-z\u{e1}\u{fffd}]{1,6}", figures.clone(), 0..40),
            prop::option::of(figures.clone()),
            prop::option::of(figures),
        )
            .prop_map(|(folders, root, trash)| {
                let mut places: Vec<_> = folders
                    .into_iter()
                    .map(|(name, (bytes, files))| place(PlaceKind::Folder, &name, bytes, files))
                    .collect();
                for (kind, figures) in [(PlaceKind::Root, root), (PlaceKind::Trash, trash)] {
                    places.extend(figures.map(|(bytes, files)| place(kind, "", bytes, files)));
                }
                places
            })
    }

    #[test]
    fn a_name_with_a_leading_dot_is_hidden() {
        for name in [&b".gitignore"[..], b".nfs0001", b".", b"..", b".\xff"] {
            assert!(is_hidden(name), "{name:?}");
        }
        for name in [&b"uploads"[..], b"a.jpg", b"", b"\xff.", b"lost+found"] {
            assert!(!is_hidden(name), "{name:?}");
        }
    }

    #[test]
    fn only_the_exact_name_is_the_file_systems_own() {
        assert!(is_file_systems_own(b"lost+found"));
        for name in [&b"lost"[..], b"Lost+Found", b"lost+found ", b""] {
            assert!(!is_file_systems_own(name), "{name:?}");
        }
    }

    #[test]
    fn a_name_that_is_no_utf_8_is_shown_with_the_replacement_character() {
        assert_eq!(shown_name("képek".as_bytes()), "képek");
        assert_eq!(shown_name(b"k\xe9pek"), "k\u{fffd}pek");
    }

    #[test]
    fn the_scan_pauses_as_long_as_it_worked_and_at_most_a_second() {
        assert_eq!(pause_after(Duration::ZERO), Duration::ZERO);
        assert_eq!(
            pause_after(Duration::from_millis(40)),
            Duration::from_millis(40)
        );
        assert_eq!(pause_after(Duration::from_mins(5)), Duration::from_secs(1));
    }

    #[test]
    fn every_kind_reads_its_own_code_and_no_other() {
        assert_eq!(
            PlaceKind::ALL.map(PlaceKind::code),
            ["folder", "root", "trash"]
        );
        for kind in PlaceKind::ALL {
            assert_eq!(PlaceKind::from_code(kind.code()), Some(kind));
        }
        for code in ["", "Folder", "tmp"] {
            assert_eq!(PlaceKind::from_code(code), None, "{code:?}");
        }
    }

    #[test]
    fn a_tally_counts_each_file_with_its_size() {
        let mut tally = Tally::default();
        for size in [10, 0, 7, -5] {
            tally.count(size);
        }
        assert_eq!(
            tally,
            Tally {
                bytes: 17,
                files: 4
            }
        );
    }

    #[test]
    fn places_whose_names_read_the_same_share_a_row() {
        let mut figures = Figures::default();
        for (name, bytes) in [(&b"k\xe9p"[..], 3), (b"k\xe8p", 4), (b"egyik", 5)] {
            figures.add(
                PlaceKind::Folder,
                shown_name(name),
                Tally { bytes, files: 1 },
            );
        }
        assert_eq!(
            figures.into_places(),
            [
                place(PlaceKind::Folder, "egyik", 5, 1),
                place(PlaceKind::Folder, "k\u{fffd}p", 7, 2),
            ]
        );
    }

    #[test]
    fn a_tree_is_empty_until_it_has_a_folder_or_a_file() {
        let some = Tally { bytes: 1, files: 1 };
        let mut figures = Figures::default();
        assert!(figures.is_empty());
        figures.add(PlaceKind::Root, String::new(), Tally::default());
        figures.add(PlaceKind::Trash, String::new(), some);
        assert!(figures.is_empty(), "the trash is not the served tree");
        let mut with_a_file = figures.clone();
        with_a_file.add(PlaceKind::Root, String::new(), some);
        assert!(!with_a_file.is_empty());
        figures.add(PlaceKind::Folder, "uploads".to_owned(), Tally::default());
        assert!(!figures.is_empty(), "an empty folder is one");
    }

    #[test]
    fn the_largest_folder_comes_first_then_the_files_beside_them_then_the_trash() {
        let measurement = Measurement::new(
            at(0),
            vec![
                place(PlaceKind::Trash, "", 900, 9),
                place(PlaceKind::Root, "", 5, 1),
                folder("authors_images", 20),
                folder("uploads", 300),
                folder("banners", 20),
            ],
        );
        assert_eq!(
            names(&measurement),
            ["uploads", "authors_images", "banners", "", ""]
        );
        assert_eq!(
            measurement.places[3..]
                .iter()
                .map(|place| place.kind)
                .collect::<Vec<_>>(),
            [PlaceKind::Root, PlaceKind::Trash]
        );
        assert_eq!(measurement.total_bytes, 1245);
        assert_eq!(measurement.total_files, 13);
        assert_eq!(measurement.other_folders, 0);
    }

    #[test]
    fn no_row_says_that_no_file_lies_beside_the_folders() {
        let measurement = Measurement::new(
            at(0),
            vec![
                place(PlaceKind::Root, "", 0, 0),
                place(PlaceKind::Trash, "", 0, 0),
                place(PlaceKind::Folder, "uploads", 0, 0),
            ],
        );
        assert_eq!(
            measurement.places,
            [
                place(PlaceKind::Folder, "uploads", 0, 0),
                place(PlaceKind::Trash, "", 0, 0),
            ],
            "an empty folder and an empty trash are shown"
        );
    }

    #[test]
    fn the_folders_that_are_not_named_still_count() {
        let folders: Vec<_> = (0..23)
            .map(|number| folder(&format!("mappa-{number:02}"), 100 + number))
            .collect();
        let measurement = Measurement::new(at(0), folders);
        assert_eq!(measurement.places.len(), FOLDER_ROWS);
        assert_eq!(measurement.places[0].name, "mappa-22");
        assert_eq!(measurement.other_folders, 3);
        assert_eq!(measurement.total_files, 23);
        assert_eq!(measurement.total_bytes, 23 * 100 + (0..23).sum::<i64>());
    }

    #[test]
    fn a_failure_is_told_until_a_later_scan_succeeds() {
        let stored = |measured, failed| MediaStorage::new(measured, failed, Vec::new());
        assert_eq!(stored(None, None), MediaStorage::default());
        assert_eq!(stored(None, Some(at(1))).failed_at, Some(at(1)));
        assert_eq!(stored(Some(at(0)), Some(at(1))).failed_at, Some(at(1)));
        assert_eq!(stored(Some(at(1)), Some(at(1))).failed_at, None);
        assert_eq!(stored(Some(at(2)), Some(at(1))).failed_at, None);
        assert_eq!(stored(Some(at(2)), None).failed_at, None);
    }

    #[test]
    fn the_figures_stay_when_a_later_scan_failed() {
        let section = MediaStorage::new(Some(at(0)), Some(at(5)), vec![folder("uploads", 4)]);
        let measurement = section.measurement.expect("measured");
        assert_eq!(measurement.measured_at, at(0));
        assert_eq!(names(&measurement), ["uploads"]);
    }

    proptest! {
        #[test]
        fn a_shown_name_is_the_name_itself_when_it_is_text(name in any::<Vec<u8>>()) {
            let shown = shown_name(&name);
            if let Ok(text) = std::str::from_utf8(&name) {
                prop_assert_eq!(shown, text);
            } else {
                let replaced = shown.contains(char::REPLACEMENT_CHARACTER);
                prop_assert!(replaced);
            }
        }

        #[test]
        fn a_hidden_name_is_one_that_ls_leaves_out(name in "[.a-z]{0,4}") {
            prop_assert_eq!(is_hidden(name.as_bytes()), name.starts_with('.'));
            prop_assert!(!is_file_systems_own(name.as_bytes()));
        }

        #[test]
        fn no_pause_is_longer_than_the_work(work in 0_u64..10_000_000) {
            let work = Duration::from_micros(work);
            let pause = pause_after(work);
            prop_assert!(pause <= work && pause <= LONGEST_PAUSE);
            prop_assert!(pause == work || pause == LONGEST_PAUSE);
        }

        #[test]
        fn a_code_that_is_read_is_written_back(code in "[a-z]{0,6}|folder|root|trash") {
            if let Some(kind) = PlaceKind::from_code(&code) {
                prop_assert_eq!(kind.code(), code);
            }
        }

        #[test]
        fn a_tally_never_loses_a_file_nor_turns_negative(
            sizes in prop::collection::vec(any::<i64>(), 0..50),
        ) {
            let mut tally = Tally::default();
            let mut exact = 0_i128;
            for size in &sizes {
                tally.count(*size);
                exact += i128::from((*size).max(0));
            }
            prop_assert_eq!(usize::try_from(tally.files).unwrap(), sizes.len());
            prop_assert_eq!(i128::from(tally.bytes), exact.min(i128::from(i64::MAX)));
        }

        #[test]
        fn figures_add_up_to_their_rows(
            added in prop::collection::vec((0_usize..3, "[a-c]?", 0_i64..1_000_000, 0_i64..1_000), 0..30),
        ) {
            let mut figures = Figures::default();
            for (kind, name, bytes, files) in &added {
                let kind = PlaceKind::ALL[*kind];
                figures.add(kind, name.clone(), Tally { bytes: *bytes, files: *files });
            }
            let total = figures.total();
            prop_assert_eq!(total.bytes, added.iter().map(|added| added.2).sum::<i64>());
            prop_assert_eq!(total.files, added.iter().map(|added| added.3).sum::<i64>());
            let rows = figures.into_places();
            prop_assert_eq!(rows.iter().map(|row| row.bytes).sum::<i64>(), total.bytes);
            prop_assert_eq!(rows.iter().map(|row| row.files).sum::<i64>(), total.files);
            prop_assert!(
                rows.windows(2).all(|pair| (pair[0].kind, &pair[0].name) < (pair[1].kind, &pair[1].name)),
                "each place once, in order"
            );
        }

        #[test]
        fn a_measurement_is_the_same_whatever_order_the_rows_come_in(
            (places, shuffled) in stored().prop_flat_map(|places| {
                (Just(places.clone()), Just(places).prop_shuffle())
            }),
        ) {
            prop_assert_eq!(
                Measurement::new(at(0), places),
                Measurement::new(at(0), shuffled)
            );
        }

        #[test]
        fn a_measurement_names_the_largest_folders_and_counts_the_others(places in stored()) {
            let exact = |figure: fn(&PlaceFigures) -> i64| {
                let sum: i128 = places.iter().map(|place| i128::from(figure(place))).sum();
                i64::try_from(sum.min(i128::from(i64::MAX))).unwrap()
            };
            let (bytes, files) = (exact(|place| place.bytes), exact(|place| place.files));
            let given: Vec<_> = places
                .iter()
                .filter(|place| place.kind == PlaceKind::Folder)
                .cloned()
                .collect();
            let measurement = Measurement::new(at(0), places.clone());
            prop_assert_eq!(measurement.total_bytes, bytes);
            prop_assert_eq!(measurement.total_files, files);
            let named: Vec<_> = measurement
                .places
                .iter()
                .filter(|place| place.kind == PlaceKind::Folder)
                .collect();
            prop_assert!(named.len() <= FOLDER_ROWS);
            prop_assert_eq!(
                named.len() + usize::try_from(measurement.other_folders).unwrap(),
                given.len()
            );
            prop_assert!(named.windows(2).all(|pair| pair[0].bytes >= pair[1].bytes));
            let smallest = named.last().map_or(0, |place| place.bytes);
            let no_larger_one_is_missing = given
                .iter()
                .all(|place| named.contains(&place) || place.bytes <= smallest);
            prop_assert!(no_larger_one_is_missing);
            prop_assert!(
                measurement.places.is_sorted_by_key(|place| place.kind),
                "the folders, then the files beside them, then the trash"
            );
        }

        #[test]
        fn a_told_failure_is_later_than_the_figures(
            measured in prop::option::of(-100_i64..100),
            failed in prop::option::of(-100_i64..100),
        ) {
            let section = MediaStorage::new(measured.map(at), failed.map(at), Vec::new());
            prop_assert_eq!(section.measurement.is_some(), measured.is_some());
            match section.failed_at {
                Some(told) => prop_assert!(
                    failed.map(at) == Some(told) && measured.is_none_or(|measured| at(measured) < told)
                ),
                None => prop_assert!(failed.is_none() || failed <= measured),
            }
        }
    }
}
