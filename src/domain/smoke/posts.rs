//! The post lists: paging one to its end, and the set of published posts
//! that the other checks compare with.
//!
//! Two answers say which posts are published: the pages of the home list and
//! the archive's months. The suite reads both and takes their union as the
//! [`Census`]. So a post that one of them loses is found by comparing the
//! two, and the checks of the posts, the authors and the labels still know of
//! it, so that one mistake fails one check. A post that both lose cannot be
//! seen from outside; the output therefore prints the number of posts, which
//! the operator compares with the import's report.
//!
//! The rows are read by hand and leniently, with only what the comparisons
//! need. Whether an answer has the right shape is the contract's to say
//! (`super::contract`), and a list whose schema is broken in one field should
//! still tell whether a post is missing.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use chrono::NaiveDate;
use serde_json::Value;

use crate::domain::calendar_month::CalendarMonth;

/// How many posts of a list the suite asks for at once: as many as a page of
/// the website's own lists.
pub const PAGE_SIZE: u32 = 20;

/// The shortest word that is searched for. A shorter one is in so many posts
/// that finding the right one says little.
const WORD_MIN_CHARS: usize = 3;

/// The longest word that is searched for, far below the length that the
/// search refuses.
const WORD_MAX_CHARS: usize = 60;

/// A post as a list shows it, with what the checks compare.
///
/// Its `Debug` leaves the title out, which no output may hold.
#[derive(Clone, PartialEq, Eq)]
pub struct PostRow {
    /// The post's id.
    pub id: i64,
    /// Its day.
    pub date: Option<NaiveDate>,
    /// The id of its author.
    pub author: Option<i64>,
    /// Whether it has an index image.
    pub has_image: bool,
    /// The ids of its labels.
    pub labels: Vec<i64>,
    title: String,
}

impl fmt::Debug for PostRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PostRow")
            .field("id", &self.id)
            .field("date", &self.date)
            .finish_non_exhaustive()
    }
}

impl PostRow {
    /// Reads a post of a list or of its own address.
    ///
    /// - `value`: the JSON object.
    ///
    /// `None` without an integer `id`. Any other member that is missing or of
    /// another type reads as absent.
    #[must_use]
    pub fn read(value: &Value) -> Option<Self> {
        let id_of = |value: &Value| value.get("id").and_then(Value::as_i64);
        Some(Self {
            id: id_of(value)?,
            date: value
                .get("date")
                .and_then(Value::as_str)
                .and_then(|text| text.parse().ok()),
            author: value.get("author").and_then(id_of),
            has_image: value.get("indexImage").is_some_and(Value::is_string),
            labels: value
                .get("labels")
                .and_then(Value::as_array)
                .map(|labels| labels.iter().filter_map(id_of).collect())
                .unwrap_or_default(),
            title: value
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        })
    }

    /// The longest word of the title, to search for: letters and digits
    /// only, so that nothing in it means anything to a search. `None` when
    /// the title has no word that is long enough.
    #[must_use]
    pub fn search_word(&self) -> Option<&str> {
        self.title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| (WORD_MIN_CHARS..=WORD_MAX_CHARS).contains(&word.chars().count()))
            .max_by_key(|word| word.chars().count())
    }

    /// What a published post lacks (public-api.md §3): it always has an
    /// author, a date and an index image.
    #[must_use]
    pub fn missing_parts(&self) -> Vec<&'static str> {
        [
            (self.author.is_none(), "a published post has no author"),
            (self.date.is_none(), "a published post has no date"),
            (!self.has_image, "a published post has no index image"),
        ]
        .into_iter()
        .filter_map(|(missing, text)| missing.then_some(text))
        .collect()
    }
}

/// What to do after a page of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Ask for the page before this cursor.
    Next(String),
    /// The list ended.
    End,
    /// The list cannot be followed any further; a problem says why.
    Broken,
}

/// A problem of a list, about one post or about the list.
pub type ListProblem = (&'static str, Option<i64>);

/// A walk over the pages of one list.
///
/// It ends for every server: each page must bring a post that no page before
/// it had, or the walk stops.
#[derive(Debug, Default)]
pub struct Walk {
    rows: Vec<PostRow>,
    seen: BTreeSet<i64>,
    pages: u64,
    problems: Vec<ListProblem>,
}

impl Walk {
    /// Takes one page of the list.
    ///
    /// - `page`: the body of the answer, a `PostList`.
    /// - `limit`: how many posts were asked for.
    pub fn take(&mut self, page: &Value, limit: u32) -> Step {
        self.pages += 1;
        let Some(items) = page.get("items").and_then(Value::as_array) else {
            self.problems.push(("a page has no list of posts", None));
            return Step::Broken;
        };
        if items.len() > usize::try_from(limit).unwrap_or(usize::MAX) {
            self.problems
                .push(("a page has more posts than were asked for", None));
        }
        let before = self.rows.len();
        for item in items {
            self.take_row(item);
        }
        let member = |name: &str| page.get("pageInfo").and_then(|info| info.get(name));
        let more = member("hasPreviousPage").and_then(Value::as_bool);
        let cursor = member("endCursor").and_then(Value::as_str);
        match (more, cursor) {
            (Some(false), _) if items.is_empty() && self.pages > 1 => {
                self.problems
                    .push(("a page said that older posts follow, but none did", None));
                Step::End
            }
            (Some(false), _) => Step::End,
            (Some(true), Some(cursor)) if self.rows.len() > before => Step::Next(cursor.to_owned()),
            (Some(true), Some(_)) => {
                self.problems.push((
                    "the paging does not move on: a page brought no new post",
                    None,
                ));
                Step::Broken
            }
            (Some(true), None) => {
                self.problems.push((
                    "a page says that older posts follow, but has no cursor",
                    None,
                ));
                Step::Broken
            }
            (None, _) => {
                self.problems
                    .push(("a page does not say whether older posts follow", None));
                Step::Broken
            }
        }
    }

    /// Takes one post of a page: noted once, and compared with the last one.
    fn take_row(&mut self, item: &Value) {
        let Some(row) = PostRow::read(item) else {
            self.problems.push(("a listed post has no id", None));
            return;
        };
        if !self.seen.insert(row.id) {
            self.problems.push(("a post is listed twice", Some(row.id)));
            return;
        }
        self.problems.extend(order_problem(self.rows.last(), &row));
        self.rows.push(row);
    }

    /// The posts found so far, in the order of the list, each once.
    #[must_use]
    pub fn rows(&self) -> &[PostRow] {
        &self.rows
    }

    /// The ids of the posts found so far.
    #[must_use]
    pub const fn ids(&self) -> &BTreeSet<i64> {
        &self.seen
    }

    /// How many pages were taken.
    #[must_use]
    pub const fn pages(&self) -> u64 {
        self.pages
    }

    /// What was wrong with the list.
    #[must_use]
    pub fn problems(&self) -> &[ListProblem] {
        &self.problems
    }
}

/// The order of every post list (public-api.md §5): the newest day first,
/// and of one day the highest id first.
///
/// - `last`: the post before `row` in the list, if any.
/// - `row`: the post.
fn order_problem(last: Option<&PostRow>, row: &PostRow) -> Option<ListProblem> {
    let last = last?;
    let (Some(newer), Some(older)) = (last.date, row.date) else {
        return None;
    };
    ((newer, last.id) < (older, row.id))
        .then_some(("a post comes after an older one", Some(row.id)))
}

/// The published posts, as the home list and the archive name them.
#[derive(Debug, Default)]
pub struct Census(BTreeMap<i64, PostRow>);

impl Census {
    /// Adds the posts of a list. A post that is known already keeps its first
    /// row.
    ///
    /// - `rows`: the posts.
    pub fn add(&mut self, rows: &[PostRow]) {
        for row in rows {
            self.0.entry(row.id).or_insert_with(|| row.clone());
        }
    }

    /// Every post, by id.
    pub fn rows(&self) -> impl Iterator<Item = &PostRow> {
        self.0.values()
    }

    /// How many posts there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The ids that `ids` does not have.
    ///
    /// - `ids`: the ids of one list.
    #[must_use]
    pub fn missing_from(&self, ids: &BTreeSet<i64>) -> Vec<i64> {
        self.0
            .keys()
            .filter(|id| !ids.contains(id))
            .copied()
            .collect()
    }

    /// The posts of each author.
    #[must_use]
    pub fn by_author(&self) -> BTreeMap<i64, BTreeSet<i64>> {
        self.group(|row| row.author.into_iter().collect())
    }

    /// The posts of each label.
    #[must_use]
    pub fn by_label(&self) -> BTreeMap<i64, BTreeSet<i64>> {
        self.group(|row| row.labels.clone())
    }

    /// The posts by each of the keys that `keys` gives for a post.
    fn group(&self, keys: impl Fn(&PostRow) -> Vec<i64>) -> BTreeMap<i64, BTreeSet<i64>> {
        let mut groups: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
        for row in self.rows() {
            for key in keys(row) {
                groups.entry(key).or_default().insert(row.id);
            }
        }
        groups
    }

    /// The day of the oldest post.
    #[must_use]
    pub fn oldest_day(&self) -> Option<NaiveDate> {
        self.rows().filter_map(|row| row.date).min()
    }

    /// The newest, the middle and the oldest post whose title has a word to
    /// search for, each once: three ages of content, and so three states of
    /// the text that the search reads.
    #[must_use]
    pub fn to_search(&self) -> Vec<&PostRow> {
        let mut rows: Vec<&PostRow> = self
            .rows()
            .filter(|row| row.search_word().is_some())
            .collect();
        rows.sort_by_key(|row| (row.date, row.id));
        let Some(last) = rows.len().checked_sub(1) else {
            return Vec::new();
        };
        BTreeSet::from([last, last / 2, 0])
            .into_iter()
            .rev()
            .filter_map(|place| rows.get(place).copied())
            .collect()
    }
}

/// One row of the archive's index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveRow {
    /// The month.
    pub month: CalendarMonth,
    /// How many posts the index gives it.
    pub count: u64,
}

/// The rows of the archive's index.
///
/// - `body`: the body of the answer.
///
/// # Errors
///
/// A fixed text for a body that is no list of months with a count each, and
/// for months that are not in order, the newest first and each once.
pub fn archive_rows(body: &Value) -> Result<Vec<ArchiveRow>, &'static str> {
    let number = |row: &Value, name: &str| row.get(name).and_then(Value::as_u64);
    let rows: Option<Vec<ArchiveRow>> = body.as_array().and_then(|rows| {
        rows.iter()
            .map(|row| {
                let year = i32::try_from(number(row, "year")?).ok()?;
                let month = u32::try_from(number(row, "month")?).ok()?;
                Some(ArchiveRow {
                    month: CalendarMonth::new(year, month)?,
                    count: number(row, "count")?,
                })
            })
            .collect()
    });
    let rows = rows.ok_or("the index is no list of months with their counts")?;
    if rows.is_sorted_by(|newer, older| newer.month > older.month) {
        Ok(rows)
    } else {
        Err("the months of the index are not each once, the newest first")
    }
}

/// The posts of one month of the archive, and what is wrong with the list.
///
/// - `month`: the month that was asked for.
/// - `count`: how many posts the index gives it.
/// - `body`: the body of the answer.
#[must_use]
pub fn month_posts(month: CalendarMonth, count: u64, body: &Value) -> (Walk, Vec<ListProblem>) {
    let mut walk = Walk::default();
    let mut problems = Vec::new();
    for item in body.as_array().into_iter().flatten() {
        walk.take_row(item);
    }
    let listed = u64::try_from(walk.rows.len()).unwrap_or(u64::MAX);
    if listed != count {
        problems.push(("a month lists another number of posts than the index", None));
    }
    problems.extend(walk.rows.iter().filter_map(|row| {
        let day = row.date?;
        (CalendarMonth::containing(day) != Some(month))
            .then_some(("a post is in the list of another month", Some(row.id)))
    }));
    problems.append(&mut walk.problems);
    (walk, problems)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    /// A post of a list.
    fn post(id: i64, date: &str) -> Value {
        json!({
            "id": id, "title": format!("Hír {id}"), "date": date, "indexImage": "x",
            "author": { "id": 7 }, "labels": [{ "id": 3 }, { "id": 2 }],
        })
    }

    /// A page of a list.
    fn page(items: &[Value], more: bool) -> Value {
        let cursor = items.last().map(|item| item["id"].to_string());
        json!({ "items": items, "pageInfo": { "endCursor": cursor, "hasPreviousPage": more } })
    }

    /// `count` posts, each on a day of its own, the newest first.
    fn list(count: i64) -> Vec<Value> {
        let newest: NaiveDate = "2026-09-30".parse().expect("a day");
        (0..count)
            .map(|age| {
                let day = newest - chrono::Days::new(u64::try_from(age).expect("small"));
                post(1000 - age, &day.to_string())
            })
            .collect()
    }

    /// Walks over `posts` in pages of `limit`.
    fn walk(posts: &[Value], limit: u32) -> Walk {
        let mut walk = Walk::default();
        let mut start = 0;
        let size = usize::try_from(limit).expect("small");
        loop {
            let end = (start + size).min(posts.len());
            match walk.take(&page(&posts[start..end], end < posts.len()), limit) {
                Step::Next(_) => start = end,
                Step::End | Step::Broken => return walk,
            }
        }
    }

    #[test]
    fn a_post_is_read_with_what_the_checks_compare() {
        let row = PostRow::read(&post(5, "2026-09-01")).expect("a post");
        assert_eq!((row.id, row.author, row.has_image), (5, Some(7), true));
        assert_eq!(row.labels, [3, 2]);
        assert_eq!(row.missing_parts(), [""; 0]);
        assert!(!format!("{row:?}").contains("Hír"));
        assert_eq!(PostRow::read(&json!({ "id": "5" })), None);
        let bare = PostRow::read(&json!({ "id": 5, "author": null })).expect("an id");
        assert_eq!(bare.missing_parts().len(), 3);
    }

    #[test]
    fn the_longest_word_of_a_title_is_searched_for() {
        let word = |title: &str| {
            let row = PostRow::read(&json!({ "id": 1, "title": title })).expect("a post");
            row.search_word().map(str::to_owned)
        };
        assert_eq!(word("Az évnyitó: 2026/27."), Some("évnyitó".to_owned()));
        assert_eq!(word("50% – A, b"), None);
        assert_eq!(word(""), None);
        assert_eq!(word(&"a".repeat(61)), None);
    }

    #[test]
    fn a_broken_list_is_named_and_never_followed_for_ever() {
        let posts = list(5);
        let mut twice = posts.clone();
        twice[3] = twice[1].clone();
        assert_eq!(
            walk(&twice, 2).problems(),
            [("a post is listed twice", Some(999))]
        );
        let mut swapped = posts.clone();
        swapped.swap(1, 2);
        assert_eq!(
            walk(&swapped, 2).problems(),
            [("a post comes after an older one", Some(999))]
        );
        // One day: the highest id first.
        let mut day = Walk::default();
        day.take(
            &page(&[post(1, "2026-09-01"), post(2, "2026-09-01")], false),
            2,
        );
        assert_eq!(day.problems().len(), 1);
        for (body, problems) in [
            (json!({}), 1),
            (json!({ "items": [] }), 1),
            (page(&[json!({})], false), 1),
            (page(&posts, false), 1),
            (
                json!({ "items": [], "pageInfo": { "hasPreviousPage": true } }),
                1,
            ),
        ] {
            let mut walk = Walk::default();
            assert!(!matches!(walk.take(&body, 2), Step::Next(_)), "{body}");
            assert_eq!(walk.problems().len(), problems, "{body}");
        }
        // The same page again and again.
        let mut stuck = Walk::default();
        assert!(matches!(
            stuck.take(&page(&posts[..2], true), 2),
            Step::Next(_)
        ));
        assert_eq!(stuck.take(&page(&posts[..2], true), 2), Step::Broken);
        // An empty last page, though the one before said that posts follow.
        let mut short = Walk::default();
        assert!(matches!(
            short.take(&page(&posts[..2], true), 2),
            Step::Next(_)
        ));
        assert_eq!(short.take(&page(&[], false), 2), Step::End);
        assert_eq!(short.problems().len(), 1);
    }

    #[test]
    fn an_empty_list_is_a_list() {
        let mut empty = Walk::default();
        assert_eq!(empty.take(&page(&[], false), 20), Step::End);
        assert!(empty.problems().is_empty() && empty.rows().is_empty());
        assert_eq!(empty.pages(), 1);
    }

    #[test]
    fn the_census_is_the_union_of_the_lists() {
        let rows = |posts: &[Value]| walk(posts, 20).rows().to_vec();
        let posts = list(5);
        let mut census = Census::default();
        assert!(census.is_empty() && census.to_search().is_empty());
        census.add(&rows(&posts[..3]));
        census.add(&rows(&posts[2..]));
        assert_eq!(census.len(), 5);
        assert_eq!(census.missing_from(walk(&posts[1..], 20).ids()), [1000]);
        assert_eq!(census.by_author()[&7].len(), 5);
        assert_eq!(census.by_label().keys().collect::<Vec<_>>(), [&2, &3]);
        assert_eq!(census.oldest_day(), "2026-09-26".parse().ok());
        let searched: Vec<i64> = census.to_search().iter().map(|row| row.id).collect();
        assert_eq!(searched, [1000, 998, 996]);
    }

    #[test]
    fn the_archive_is_read_in_its_order() {
        let index = json!([
            { "year": 2026, "month": 1, "count": 2 }, { "year": 2025, "month": 12, "count": 1 },
        ]);
        let rows = archive_rows(&index).expect("an index");
        assert_eq!(rows.iter().map(|row| row.count).sum::<u64>(), 3);
        assert_eq!(archive_rows(&json!([])), Ok(Vec::new()));
        let turned = json!([index[1], index[0]]);
        for wrong in [
            turned,
            json!([index[0], index[0]]),
            json!([{ "year": 2026, "month": 13, "count": 1 }]),
            json!([{ "year": 2026, "month": 1 }]),
            json!({}),
        ] {
            assert!(archive_rows(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_month_lists_its_own_posts_and_as_many_as_the_index_says() {
        let month = CalendarMonth::new(2026, 9).expect("a month");
        let body = json!([post(2, "2026-09-30"), post(1, "2026-09-01")]);
        let (walk, problems) = month_posts(month, 2, &body);
        assert_eq!((walk.rows().len(), problems.len()), (2, 0));
        let body = json!([post(2, "2026-10-01"), post(1, "2026-09-01")]);
        let (_, problems) = month_posts(month, 3, &body);
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[1].1, Some(2));
    }

    proptest! {
        #[test]
        fn a_good_list_is_visited_whole_whatever_the_page_size(
            count in 0_i64..60,
            limit in 1_u32..25,
        ) {
            let posts = list(count);
            let walk = walk(&posts, limit);
            prop_assert!(walk.problems().is_empty(), "{:?}", walk.problems());
            let found: Vec<i64> = walk.rows().iter().map(|row| row.id).collect();
            let expected: Vec<i64> = (0..count).map(|age| 1000 - age).collect();
            prop_assert_eq!(found, expected);
        }

        #[test]
        fn a_post_that_a_list_loses_is_the_one_that_is_missing(
            count in 2_i64..40,
            lost in any::<prop::sample::Index>(),
        ) {
            let posts = list(count);
            let mut census = Census::default();
            census.add(walk(&posts, 7).rows());
            let mut short = posts.clone();
            let gone = short.remove(lost.index(posts.len()));
            let short = walk(&short, 7);
            prop_assert!(short.problems().is_empty());
            prop_assert_eq!(census.missing_from(short.ids()), vec![gone["id"].as_i64().unwrap()]);
        }

        #[test]
        fn a_searched_word_is_a_part_of_the_title(title in "\\PC{0,80}") {
            let row = PostRow::read(&json!({ "id": 1, "title": title })).expect("a post");
            if let Some(word) = row.search_word() {
                prop_assert!(title.contains(word));
                prop_assert!(word.chars().all(char::is_alphanumeric));
            }
        }
    }
}
