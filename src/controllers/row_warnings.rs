//! The warnings that answers log about stored values that they could not
//! send as stored, each once per row, kind and process: the public API's and
//! the admin's.
//!
//! An answer never fails on a stored value that backend3 would not have
//! written: it answers `null` or `[]`, or leaves the value out, and logs a
//! warning that names the row. The public post and the public lists of posts
//! do so for an image value that names no file and for a post without a live
//! author, the post also for a gallery that is no array of strings, and the
//! public author for its picture (`v1::posts`, `v1::authors`; public-api.md
//! §2.3, §6.2, DEC-5d, DEC-5f), the public list of colleagues for a photo
//! that names no file (`v1::colleagues`, §7.13), and the public menu, the
//! public notices, the public banners and the public Diáktoll issues for a
//! stored value that does not have the form that a save asks of it, such as a
//! `javascript:` address as a link or a cover that is no image by its name,
//! but never for a text that is only longer than a save takes (`v1::menu`,
//! §7.11; `v1::notices`, §7.14; `v1::banners`, §7.15; `v1::diaktoll`,
//! §7.17). The admin's post, colleague and author answers do so for an
//! image value that names no file (`admin::posts`, whose gallery may hold
//! several, `admin::colleagues`,
//! `admin::authors`). Such a row stays as it is until someone fixes it, so a
//! warning on every answer would repeat one line for as long: `/api/v1` needs
//! no session, so any client could fill the log with copies of it, and every
//! load of an admin list or record that shows the row would log it again. The
//! copies cost log volume on the small edge node and take the place of other
//! lines in the log writer's bounded queue, which drops what does not fit
//! (AGENTS.md, "The log writer"). So a handler asks [`RowWarnings::first`]
//! before it logs, and logs only the first sighting of each [`RowWarning`] in
//! the process, as the read path of a stored body logs each fallback once
//! (`models::content_serve`, editor.md §8.2, ADR 0108 §4). For the admin's
//! colleagues and authors, the maintainer chose once per row and process over
//! one warning per answer on 2026-12-21 (research: DECISIONS R77 (D358)); the
//! admin's posts follow the same rule.
//!
//! Both APIs share one registry, which is why this module sits beside their
//! modules rather than in either. Each handler names the kinds of its own
//! warnings ([`RowWarning::kind`]). The admin's image warning has a kind of
//! its own, [`ADMIN_IMAGE`], apart from the kinds that the public post and
//! list log on a post's row and from the public `image` on an author's and a
//! colleague's, so that each API logs its own lines, with their own context,
//! once.
//!
//! What has been logged is kept in a bounded set (`OnceLog`, the read path's
//! own, with [`ROW_WARNING_CAPACITY`] keys): once it is full it says so once
//! and logs no further warning until the process restarts, which forgets
//! them all. `App::after_context` puts one [`RowWarnings`] into the shared
//! store, so that every request of the process shares it.

use std::sync::{Arc, Mutex, PoisonError};

use loco_rs::prelude::*;

use crate::domain::rich_text::serve::{OnceLog, Sighting};

/// How many row warnings a process remembers, so that a restored backup
/// whose every row needed every warning still logs each once. A post's
/// public answers, its own and the list's, which share their kinds, log at
/// most three on the post's row (its index image, one of its gallery's two
/// kinds and one of its author's two) and one on its author's row (the
/// author's picture), which the author's own public answer shares; the
/// public list of colleagues logs at most one on a colleague's row (the
/// photo), and the public menu, the public notices, the public banners and
/// the public Diáktoll issues at most one on a menu item, on a notice, on a
/// banner and on an issue, and the legacy site has none of the last three; the
/// admin takes
/// one key on each post's, author's and colleague's row ([`ADMIN_IMAGE`]),
/// whatever the number of a post's bad images. The legacy site holds 576
/// posts, 49 authors, 70 colleagues and 23 menu items (data-migration.md
/// §6.1, §6.4, §6.5, §6.11): four keys a post, two an author, two a colleague
/// and one a menu item are about 2,600, so the bound holds a site more than
/// six times that size. A key is 40 bytes on a 64-bit target, and a hash set
/// of 16,384 of them has 32,768 slots of 41 bytes, about 1.3 MB.
pub const ROW_WARNING_CAPACITY: usize = 16_384;

/// The kind of the admin's warning about a post's, an author's or a
/// colleague's stored image that names no file, on that row
/// (`admin::posts`, `admin::authors`, `admin::colleagues`; research:
/// DECISIONS R77 (D358)). It is none of the public API's kinds, which name
/// the same rows: each API logs its own lines once. A post has several
/// images, its index image and its gallery's, under this one kind: the first
/// answer that meets the row logs a line for each bad one.
pub const ADMIN_IMAGE: &str = "admin_image";

/// One warning about one stored row: the key of the once-log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RowWarning {
    /// The row's table, such as `posts`.
    pub table: &'static str,
    /// The row's id.
    pub id: i64,
    /// What is wrong with it, a fixed name of the handler's, such as
    /// `gallery_entry`, or [`ADMIN_IMAGE`]; never a stored value.
    pub kind: &'static str,
}

/// The once-log of the row warnings of both APIs, shared by every request of
/// the process.
#[derive(Debug, Clone)]
pub struct RowWarnings {
    /// The warnings logged so far.
    logged: Arc<Mutex<OnceLog<RowWarning>>>,
}

impl RowWarnings {
    /// An empty once-log that remembers at most `capacity` warnings.
    ///
    /// - `capacity`: the bound; [`ROW_WARNING_CAPACITY`] in the server, a
    ///   small one in a test that fills it. With `0` no warning is logged.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            logged: Arc::new(Mutex::new(OnceLog::new(capacity))),
        }
    }

    /// Whether the caller logs `warning` now: `true` the first time the
    /// process sees it, `false` every later time and once the log is full.
    /// The first warning that finds it full logs, once, that later ones are
    /// not logged.
    ///
    /// - `warning`: the row and what is wrong with it.
    #[must_use]
    pub fn first(&self, warning: RowWarning) -> bool {
        // A panic while the lock was held cannot leave the set half-updated
        // (`OnceLog::note` inserts or does nothing), so a poisoned lock is
        // used as it is, as the read path does.
        let (sighting, capacity) = {
            let mut logged = self.logged.lock().unwrap_or_else(PoisonError::into_inner);
            (logged.note(warning), logged.capacity())
        };
        match sighting {
            Sighting::First => true,
            Sighting::Again | Sighting::Full { announce: false } => false,
            Sighting::Full { announce: true } => {
                tracing::warn!(
                    capacity,
                    "backend3 has logged as many row warnings as it remembers; later ones are \
                     not logged until the process restarts"
                );
                false
            }
        }
    }
}

/// The once-log of this app context's row warnings.
///
/// - `ctx`: the request's app context.
///
/// # Errors
///
/// [`Error::Message`] when the context carries none: every context Loco
/// builds has it (`App::after_context`), one built by hand does not.
pub fn row_warnings(ctx: &AppContext) -> Result<RowWarnings> {
    ctx.shared_store.get::<RowWarnings>().ok_or_else(|| {
        Error::string(
            "the row warnings' once-log is missing from the shared store; \
             App::after_context registers it, so this context was not built by App::boot",
        )
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn warning(id: i64, kind: &'static str) -> RowWarning {
        RowWarning {
            table: "posts",
            id,
            kind,
        }
    }

    #[test]
    fn each_warning_is_logged_once_and_another_row_or_kind_again() {
        let warnings = RowWarnings::new(ROW_WARNING_CAPACITY);
        assert!(warnings.first(warning(7, "gallery_entry")));
        assert!(!warnings.first(warning(7, "gallery_entry")));
        assert!(warnings.first(warning(7, "index_image")));
        assert!(warnings.first(warning(8, "gallery_entry")));
        assert!(warnings.first(RowWarning {
            table: "pages",
            ..warning(7, "gallery_entry")
        }));
        // A clone shares the log, as the shared store's copies do.
        let clone = warnings.clone();
        assert!(!clone.first(warning(8, "gallery_entry")));
    }

    #[test]
    fn the_admins_image_warning_is_apart_from_the_public_posts() {
        // The public post logs `image` on its author's row; the admin's own
        // kind on the same row is logged once more, and then never again,
        // and a colleague or a post with the same id is another row.
        let warnings = RowWarnings::new(ROW_WARNING_CAPACITY);
        let public = RowWarning {
            table: "authors",
            id: 5,
            kind: "image",
        };
        let admin = RowWarning {
            kind: ADMIN_IMAGE,
            ..public
        };
        assert!(warnings.first(public));
        assert!(warnings.first(admin));
        assert!(!warnings.first(admin));
        assert!(!warnings.first(public));
        for table in ["colleagues", "posts"] {
            assert!(warnings.first(RowWarning { table, ..admin }), "{table}");
        }
        // The public post's own kinds are on the post's row, and the admin's
        // one key there leaves them apart too.
        assert!(warnings.first(warning(5, "index_image")));
        assert!(!warnings.first(warning(5, ADMIN_IMAGE)));
    }

    #[test]
    fn a_full_log_logs_nothing_more() {
        let warnings = RowWarnings::new(1);
        assert!(warnings.first(warning(1, "no_author")));
        // The first that finds it full only announces that; none is logged.
        assert!(!warnings.first(warning(2, "no_author")));
        assert!(!warnings.first(warning(3, "no_author")));
        assert!(!warnings.first(warning(1, "no_author")));
        let none = RowWarnings::new(0);
        assert!(!none.first(warning(1, "no_author")));
    }

    #[test]
    fn the_capacity_holds_every_warning_of_a_site_several_times_the_legacy_one() {
        // 3,000 posts with the public answer's three keys and the admin's
        // one on each, and 1,000 authors and 1,000 colleagues with one of
        // each API: about five times the legacy site's 576 posts and more
        // than ten times its 49 authors and 70 colleagues
        // (data-migration.md §6.1, §6.4, §6.5).
        const { assert!(ROW_WARNING_CAPACITY >= 3_000 * 4 + 1_000 * 2 + 1_000 * 2) };
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_key_is_forty_bytes_as_the_capacity_counts() {
        // Two string references of two words each and an `i64`: the memory
        // that `ROW_WARNING_CAPACITY` states is counted with this size.
        const { assert!(size_of::<RowWarning>() == 40) };
    }

    proptest! {
        /// Within the bound, a warning is logged exactly the first time it
        /// is seen, whatever the order.
        #[test]
        fn a_warning_is_logged_exactly_at_its_first_sighting(
            ids in proptest::collection::vec(0_i64..20, 0..60),
        ) {
            let warnings = RowWarnings::new(ROW_WARNING_CAPACITY);
            let mut seen = std::collections::HashSet::new();
            for id in ids {
                prop_assert_eq!(warnings.first(warning(id, "author_trashed")), seen.insert(id));
            }
        }
    }
}
