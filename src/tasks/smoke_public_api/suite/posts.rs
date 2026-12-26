//! The checks of the posts: the lists, every post, every author and label,
//! and the search.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::{Suite, number};
use crate::domain::smoke::{
    checks::Check,
    posts::{PAGE_SIZE, PostRow, Step, Walk, archive_rows, month_posts},
    report::Problem,
    route::{Endpoint, Page, Route, Target},
};

/// Why a check of single posts, authors or labels has nothing to go by.
const NO_CENSUS: &str = "neither the home list nor the archive could be read to its end";

/// Why such a check has nothing to do on an empty site.
const NO_POST: &str = "the site has no published post";

/// A search term that no text has: a run of consonants without a meaning.
const NONSENSE: &str = "zzqxjvkwqpzzqx";

/// The id of a record, of any type.
fn id_of(body: &Value) -> Option<i64> {
    body.get("id").and_then(Value::as_i64)
}

impl Suite<'_> {
    /// Follows a list from its newest post to its end. Gives what it found,
    /// and whether that is the whole list. Its problems are noted.
    async fn follow(&mut self, check: Check, list: &Target) -> (Walk, bool) {
        let mut walk = Walk::default();
        let mut cursor: Option<String> = None;
        let whole = loop {
            if self.client.given_up().is_some() {
                break false;
            }
            let page = list.clone().page(Page {
                limit: PAGE_SIZE,
                before: cursor.as_deref(),
            });
            let Some(body) = self.ask(check, &page).await else {
                break false;
            };
            match walk.take(&body, PAGE_SIZE) {
                Step::Next(next) => cursor = Some(next),
                Step::End => break true,
                Step::Broken => break false,
            }
        };
        for (rule, post) in walk.problems() {
            self.ledger
                .fail(check, Some(list.endpoint()), Problem::Rule(rule), *post);
        }
        (walk, whole)
    }

    /// The home list and the archive, which together say which posts there
    /// are (`domain::smoke::posts`).
    pub(super) async fn post_lists(&mut self) {
        let (home, home_is_whole) = if self.starts(Check::HomePaging) {
            self.home_list().await
        } else {
            (Walk::default(), false)
        };
        self.census.add(home.rows());
        let archive = if self.starts(Check::Archive) {
            self.archive().await
        } else {
            None
        };
        self.census_is_whole = home_is_whole || archive.is_some();

        if let Some(archive) = archive {
            if home_is_whole {
                let lost = self.census.missing_from(home.ids());
                let rule = "a post of the archive is not in the list";
                self.fail_posts(Check::HomePaging, Route::Posts, rule, lost);
            }
            let lost = self.census.missing_from(&archive.ids);
            let rule = "a post of the home list is in no month";
            self.fail_posts(Check::Archive, Route::ArchiveMonth, rule, lost);
            let posts = number(self.census.len());
            if archive.sum != posts {
                self.ledger.fail(
                    Check::Archive,
                    Some(Endpoint::Route(Route::Archive)),
                    Problem::Counts {
                        what: "the posts of all months of the index together",
                        expected: posts,
                        found: archive.sum,
                    },
                    [],
                );
            }
        } else {
            self.ledger.leave_out(
                Check::HomePaging,
                None,
                "whether the list has every post, because the archive could not be read",
            );
        }
        for check in [Check::HomePaging, Check::Archive] {
            if self.census_is_whole && self.census.is_empty() {
                self.ledger.leave_out(check, None, NO_POST);
            }
            self.ends(check);
        }
    }

    /// The home list, all of it and the featured posts alone. Gives the walk
    /// over all of it, and whether it came to the end.
    async fn home_list(&mut self) -> (Walk, bool) {
        let check = Check::HomePaging;
        let list = Target::plain(Endpoint::Route(Route::Posts));
        let (home, whole) = self.follow(check, &list).await;
        for row in home.rows() {
            for rule in row.missing_parts() {
                self.fail_posts(check, Route::Posts, rule, vec![row.id]);
            }
        }
        self.ledger.count(check, "posts", number(home.rows().len()));
        self.ledger.count(check, "pages", home.pages());
        let featured = list.query("featured", "true");
        let (featured, _) = self.follow(check, &featured).await;
        self.ledger
            .count(check, "featured posts", number(featured.rows().len()));
        if whole {
            let unknown = featured.ids().difference(home.ids()).copied().collect();
            let rule = "a featured post is not in the list of all posts";
            self.fail_posts(check, Route::Posts, rule, unknown);
        }
        (home, whole)
    }

    /// The archive's index and the list of each of its months. Gives the
    /// posts that they name when every one of them could be read.
    async fn archive(&mut self) -> Option<Archive> {
        let check = Check::Archive;
        let index = Target::plain(Endpoint::Route(Route::Archive));
        let body = self.ask(check, &index).await?;
        let rows = match archive_rows(&body) {
            Ok(rows) => rows,
            Err(rule) => {
                self.fail(check, &index, Problem::Rule(rule));
                return None;
            }
        };
        let mut archive = Archive::default();
        let mut whole = true;
        for row in &rows {
            if self.client.given_up().is_some() {
                return None;
            }
            archive.sum = archive.sum.saturating_add(row.count);
            let target = Target::month(Route::ArchiveMonth, row.month);
            let Some(body) = self.ask(check, &target).await else {
                whole = false;
                continue;
            };
            let (walk, problems) = month_posts(row.month, row.count, &body);
            for (rule, post) in problems {
                self.ledger
                    .fail(check, Some(target.endpoint()), Problem::Rule(rule), post);
            }
            self.census.add(walk.rows());
            archive.ids.extend(walk.ids());
        }
        self.ledger.count(check, "months", number(rows.len()));
        self.ledger.count(check, "posts", number(archive.ids.len()));
        whole.then_some(archive)
    }

    /// Whether the checks of what the posts name can start: the posts must
    /// be known, all of them, and there must be one.
    fn starts_with_posts(&mut self, check: Check) -> bool {
        if !self.starts(check) {
            return false;
        }
        let reason = if !self.census_is_whole {
            NO_CENSUS
        } else if self.census.is_empty() {
            NO_POST
        } else {
            return true;
        };
        self.ledger.leave_out(check, None, reason);
        false
    }

    /// Every post at its own address.
    pub(super) async fn posts(&mut self) {
        let check = Check::Posts;
        if !self.starts_with_posts(check) {
            return;
        }
        let rows: Vec<PostRow> = self.census.rows().cloned().collect();
        let mut seen = 0;
        for row in &rows {
            if self.client.given_up().is_some() {
                break;
            }
            let target = Target::record(Route::Post, row.id);
            let Some(body) = self.ask(check, &target).await else {
                continue;
            };
            seen += 1;
            let Some(post) = PostRow::read(&body).filter(|post| post.id == row.id) else {
                let rule = "the answer is another post than the one asked for";
                self.fail(check, &target, Problem::Rule(rule));
                continue;
            };
            for rule in post.missing_parts() {
                self.fail(check, &target, Problem::Rule(rule));
            }
            if post.date.is_some() && row.date.is_some() && post.date != row.date {
                let rule = "a post has another date than in the lists";
                self.fail(check, &target, Problem::Rule(rule));
            }
            if post.author.is_some() && row.author.is_some() && post.author != row.author {
                let rule = "a post has another author than in the lists";
                self.fail(check, &target, Problem::Rule(rule));
            }
        }
        self.ledger.count(check, "posts", seen);
        self.ends(check);
    }

    /// Every author that a post names.
    pub(super) async fn authors(&mut self) {
        self.named_by_posts(
            Check::Authors,
            Route::Author,
            Route::AuthorPosts,
            "no post names an author",
        )
        .await;
    }

    /// Every label that a post carries.
    pub(super) async fn labels(&mut self) {
        self.named_by_posts(
            Check::Labels,
            Route::Label,
            Route::LabelPosts,
            "no post carries a label",
        )
        .await;
    }

    /// Every record that posts name: it answers, and its list is exactly the
    /// posts that name it.
    ///
    /// - `check`: the check.
    /// - `one`: the operation of one record.
    /// - `list`: the operation of its posts.
    /// - `none`: what to say when no post names one.
    async fn named_by_posts(&mut self, check: Check, one: Route, list: Route, none: &'static str) {
        if !self.starts_with_posts(check) {
            return;
        }
        let groups: BTreeMap<i64, BTreeSet<i64>> = if one == Route::Author {
            self.census.by_author()
        } else {
            self.census.by_label()
        };
        if groups.is_empty() {
            self.ledger.leave_out(check, None, none);
        }
        for (id, posts) in &groups {
            if self.client.given_up().is_some() {
                break;
            }
            let target = Target::record(one, *id);
            if let Some(body) = self.ask(check, &target).await
                && id_of(&body) != Some(*id)
            {
                let rule = "the answer is another record than the one asked for";
                self.fail(check, &target, Problem::Rule(rule));
            }
            let (walk, whole) = self.follow(check, &Target::record(list, *id)).await;
            if whole {
                let missing = posts.difference(walk.ids()).copied().collect();
                let rule = "a post names the record, but is not in the record's list";
                self.fail_posts(check, list, rule, missing);
            }
            let foreign = walk.ids().difference(posts).copied().collect();
            let rule = "a post is in the list of a record that it does not name";
            self.fail_posts(check, list, rule, foreign);
        }
        self.ledger.count(check, "records", number(groups.len()));
        let links = groups.values().map(BTreeSet::len).sum();
        self.ledger.count(check, "links to posts", number(links));
        self.ends(check);
    }

    /// The search: it finds posts by a word of their title, finds nothing for
    /// a nonsense word, and refuses a term that is too long.
    pub(super) async fn search(&mut self) {
        let check = Check::Search;
        if !self.starts_with_posts(check) {
            return;
        }
        let list = Target::plain(Endpoint::Route(Route::Search));
        let wanted: Vec<(i64, String)> = self
            .census
            .to_search()
            .into_iter()
            .filter_map(|row| Some((row.id, row.search_word()?.to_owned())))
            .collect();
        if wanted.is_empty() {
            self.ledger
                .leave_out(check, None, "no post has a word in its title to search for");
        }
        for (post, word) in &wanted {
            let (walk, whole) = self.follow(check, &list.clone().query("q", word)).await;
            if whole && !walk.ids().contains(post) {
                let rule = "a search for a word of its title does not find a post";
                self.fail_posts(check, Route::Search, rule, vec![*post]);
            }
        }
        self.ledger
            .count(check, "posts found", number(wanted.len()));

        let (walk, _) = self.follow(check, &list.clone().query("q", NONSENSE)).await;
        if !walk.ids().is_empty() {
            let rule = "a search for a word that no text has finds posts";
            self.fail(check, &list, Problem::Rule(rule));
        }
        // One character more than a term may have (public-api.md §7.2).
        let long = "a".repeat(crate::domain::search_term::MAX_CHARS + 1);
        self.expect_error(check, &list.query("q", &long), 400, "invalid_query")
            .await;
        self.ends(check);
    }
}

/// What the archive says about the posts.
#[derive(Debug, Default)]
struct Archive {
    /// The posts of all months.
    ids: BTreeSet<i64>,
    /// The counts of the index together.
    sum: u64,
}
