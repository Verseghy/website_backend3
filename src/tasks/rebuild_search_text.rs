//! `rebuild_search_text`: recomputes the plain-text copy of every post body
//! that search matches against, `posts.content_text` (ADR 0020 §2; ADR 0016
//! §4).
//!
//! The content write service sets the copy with every body it stores
//! (`crate::models::content`), so the copy follows the body without this
//! task. It is run by hand when `html_to_search_text` changes, after the
//! image with the new function is rolled out:
//!
//! ```sh
//! backend3-cli task rebuild_search_text
//! ```
//!
//! It rewrites only the rows whose copy differs from what the function makes
//! of the stored body, and only while the body is still the one it read, so
//! it can run at any time, beside the server, as often as you like: a second
//! run rewrites nothing. It reads the posts in batches of at most 100 posts
//! and 16 MiB of bodies and search texts (`SearchTextBatches::TASK`), so a
//! few large bodies never fill the pod's memory. A rewrite is no change of
//! the post: no revision, no activity entry, and `updated_at` stays. On a
//! database without posts, such as production before the cut-over import,
//! it writes nothing. The work is [`content::rebuild_post_search_text`],
//! under the task lock.

use loco_rs::prelude::*;

use crate::models::{
    content,
    task_lock::{TaskLockOutcome, with_task_lock},
};

/// The name the task registers and locks under.
pub const TASK_NAME: &str = "rebuild_search_text";

/// The task: `backend3-cli task rebuild_search_text`.
pub struct RebuildSearchText;

#[async_trait]
impl Task for RebuildSearchText {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "Recomputes the search text of every post body (ADR 0020 §2)".to_owned(),
        }
    }

    /// Recomputes the search text and logs how many posts it read and
    /// rewrote.
    ///
    /// - `ctx`: the application context: the database.
    /// - `vars`: the arguments; the task takes none.
    ///
    /// # Errors
    ///
    /// Any argument is refused before the lock is taken, because a mistyped
    /// command should not look like one that worked. Also the errors of
    /// [`with_task_lock`] and [`content::rebuild_post_search_text`].
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        if !vars.cli.is_empty() {
            let given: Vec<&str> = vars.cli.keys().map(String::as_str).collect();
            return Err(Error::Message(format!(
                "{TASK_NAME} takes no arguments, but got: {}; run it without them",
                given.join(", ")
            )));
        }
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async {
            Ok(
                content::rebuild_post_search_text(&ctx.db, content::SearchTextBatches::TASK)
                    .await?,
            )
        })
        .await?;
        if let TaskLockOutcome::Ran(done) = outcome {
            tracing::info!(
                task = TASK_NAME,
                batches = done.batches,
                posts = done.posts,
                rewritten = done.rewritten,
                skipped = done.skipped,
                "recomputed the search text of the posts"
            );
        }
        Ok(())
    }
}
