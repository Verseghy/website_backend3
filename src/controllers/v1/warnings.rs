//! The warnings that public answers log about stored values that they could
//! not send as stored, each once per row, kind and process.
//!
//! A public answer never fails on a stored value that backend3 would not
//! have written (a gallery that is no array of strings, an image value that
//! names no file, a post whose author is in the trash): it answers `null`,
//! `[]` or leaves the value out, and logs a warning that names the row
//! (public-api.md §2.3, §6.2, DEC-5d, DEC-5f). Such a row stays as it is
//! until someone fixes it, and `/api/v1` needs no session, so a warning on
//! every request would let any client fill the log with copies of one line,
//! which the log writer's bounded queue then drops in place of other lines
//! (AGENTS.md, "The log writer"). So a handler asks [`RowWarnings::first`]
//! before it logs, and logs only the first sighting of each
//! [`RowWarning`] in the process, as the read path of a stored body logs
//! each fallback once (`models::content_serve`, editor.md §8.2).
//!
//! What has been logged is kept in a bounded set (`OnceLog`, the read path's
//! own, with [`ROW_WARNING_CAPACITY`] keys): once it is full it says so once
//! and logs no further warning until the process restarts, which forgets
//! them all. `App::after_context` puts one [`RowWarnings`] into the shared
//! store, so that every request of the process shares it.

use std::sync::{Arc, Mutex, PoisonError};

use loco_rs::prelude::*;

use crate::domain::rich_text::serve::{OnceLog, Sighting};

/// How many row warnings a process remembers: more than the posts hold
/// times the five kinds of warning that a post's answer has, so that a
/// restored backup whose every row needed one still logs each once. A key
/// is 32 bytes, and a hash set of 16,384 of them has 32,768 slots of 33
/// bytes, about 1.1 MB.
pub const ROW_WARNING_CAPACITY: usize = 16_384;

/// One warning about one stored row: the key of the once-log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RowWarning {
    /// The row's table, such as `posts`.
    pub table: &'static str,
    /// The row's id.
    pub id: i64,
    /// What is wrong with it, a fixed name of the handler's, such as
    /// `gallery_entry`; never a stored value.
    pub kind: &'static str,
}

/// The once-log of the public routes' row warnings, shared by every request
/// of the process.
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
                    "the public API has logged as many row warnings as it remembers; later ones \
                     are not logged until the process restarts"
                );
                false
            }
        }
    }
}

/// The once-log of this app context's public row warnings.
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
            "the public row warnings' once-log is missing from the shared store; \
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
    fn the_capacity_holds_every_post_with_every_kind() {
        // More than the posts that the legacy site holds (a few thousand)
        // times the five kinds of a post's answer.
        const { assert!(ROW_WARNING_CAPACITY >= 3_000 * 5) };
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
