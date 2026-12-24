//! The sitemap of the public website (parity SITE-01, CLI-01; ADR 0019 §4,
//! ADR 0136): which addresses it lists, when it may be written, and its XML.
//!
//! - **What it lists** ([`listed_addresses`]): the four fixed pages
//!   (`super::public_urls::fixed_page_urls`), every page that the public API
//!   shows and every post that it shows. The two visibility rules are not
//!   stated here: a page is judged by `super::public_pages` and a post by
//!   `super::public_posts`, the rules of public-api.md §3 that the endpoints
//!   of §7.3 and §7.12 read by. `models::pages` and `models::posts` read the
//!   entries, and never a body.
//! - **`lastmod`** is the item's stored `updated_at`, never the time of the
//!   run (ADR 0019 §4), written as every instant of the public API is:
//!   RFC 3339 in UTC, to the second, with `Z` (public-api.md §2.2). A fixed
//!   page has none, because nothing stores when it changed. `changefreq` and
//!   `priority` are never written (ADR 0019 §4).
//! - **The order is fixed**: the fixed pages, the pages by slug, the posts by
//!   id. So the same content gives the same bytes in whatever order the rows
//!   were read, and `models::sitemap` can tell that a file is up to date.
//! - **The limits** ([`LimitError`]): the sitemap protocol allows
//!   [`MAX_ADDRESSES`] addresses and [`MAX_BYTES`] bytes in one file. A site
//!   that passes one gets an error that says so and keeps its last file; a
//!   list is never cut without a word.
//! - **When it may be written** ([`import_gate`]; research: DECISIONS R9
//!   (D54), R65 (D298)): production's backend3 mounts the public files of the
//!   old site before the cut-over import has filled its database. A sitemap
//!   written then would replace the old site's with one that lists no post.
//!   So the worker writes nothing until the activity log holds the `import`
//!   entry of each of [`LISTED_TABLES`], the check per table that the
//!   `orphan_sweep` task makes ([`ImportGate`]).
//! - **Which write changes it** ([`SitemapEffect`]): one after which the
//!   file says something else about the record, its address or its `lastmod`.
//!   It is asked of the row before and after the write, by the two visibility
//!   rules above, so no caller judges it by the kind of step that it takes.

use std::{collections::BTreeSet, fmt::Write as _};

use chrono::{DateTime, SecondsFormat, Utc};

use super::{
    base_url::BaseUrl,
    orphan_sweep::ImportGate,
    public_pages::PageState,
    public_posts::PostState,
    public_urls::{fixed_page_urls, page_url, post_url},
};

/// The tables whose rows the sitemap lists, and so those whose `import`
/// entries it waits for ([`import_gate`]).
pub const LISTED_TABLES: [&str; 2] = ["pages", "posts"];

/// The key of the transaction-level advisory lock under which a run reads
/// the content and replaces the file (`models::sitemap`).
///
/// Its class, the first number, is a value of its own, so that the lock never
/// meets that of the 30-day clean-up
/// (`super::media_trash::UNLISTED_PURGE_LOCK`) or the dish picker's
/// (`super::dish_picker::INLINE_CREATE_LOCK_CLASS`), which are other classes,
/// or a task's (`super::task_lock_key`, keys of one number, which PostgreSQL
/// keeps apart from those of two).
pub const WRITE_LOCK: (i32, i32) = (i32::from_be_bytes(*b"smap"), 0);

/// The most addresses that one sitemap file may list (the sitemap protocol,
/// <https://www.sitemaps.org/protocol.html>).
pub const MAX_ADDRESSES: usize = 50_000;

/// The most bytes that one sitemap file may have, uncompressed: 50 MiB (the
/// sitemap protocol).
pub const MAX_BYTES: usize = 52_428_800;

/// What the name of a staged sitemap starts with, in `media.tmp_dir`.
const STAGING_PREFIX: &str = "sitemap-";

/// What it ends with, as an upload's staging file does.
const STAGING_SUFFIX: &str = ".part";

/// What stands before the first address: the XML declaration and the root
/// element, with the protocol's namespace.
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                    <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n";

/// What stands after the last address.
const TAIL: &str = "</urlset>\n";

/// A post as the sitemap looks at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostEntry {
    /// `posts.id`, which the post's address names.
    pub id: i64,
    /// What the visibility rule asks about.
    pub state: PostState,
    /// `posts.updated_at`.
    pub updated_at: DateTime<Utc>,
}

/// An information page as the sitemap looks at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageEntry {
    /// `pages.slug`, which the page's address names.
    pub slug: String,
    /// What the visibility rule asks about.
    pub state: PageState,
    /// `pages.updated_at`.
    pub updated_at: DateTime<Utc>,
}

/// One entry of the sitemap: an absolute address of the public website.
/// Only [`listed_addresses`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// The absolute address, not escaped yet.
    loc: String,
    /// When what it shows was last changed; `None` for a fixed page.
    lastmod: Option<DateTime<Utc>>,
}

/// Whether a write changes what the sitemap says, and so needs a run of the
/// `GenerateSitemap` job once it is committed
/// (`crate::workers::generate_sitemap::commit_then_enqueue`).
///
/// It follows from the record before and after the write, and from nothing
/// else. So a publish, an unpublish, a delete and a restore of a published
/// record, a new slug and every edit of a published record change the file
/// (its `lastmod` moves), and no write of a draft, of a hidden page or of a
/// record that stays in the trash does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "a write that changes the sitemap has to queue the job that writes it"]
pub enum SitemapEffect {
    /// The file would say something else about the record: one entry more, one
    /// less, or another address or `lastmod`.
    Changes,
    /// The file stays as it is.
    Nothing,
}

impl SitemapEffect {
    /// The effect of a write of one post.
    ///
    /// The instants are compared whole, although the file drops the fraction:
    /// two saves within one second count as a change, and the second job finds
    /// the file up to date.
    ///
    /// - `before`: the post as the write found it, read under its lock;
    ///   `None` for a new one.
    /// - `after`: the post as the write left it; `None` once its row is
    ///   deleted.
    pub fn of_post(before: Option<PostEntry>, after: Option<PostEntry>) -> Self {
        let listed = |post: &PostEntry| post.state.is_visible();
        Self::of_difference(before.filter(listed) != after.filter(listed))
    }

    /// The effect of a write of one page.
    ///
    /// - `before`, `after`: as for [`Self::of_post`].
    pub fn of_page(before: Option<PageEntry>, after: Option<PageEntry>) -> Self {
        let listed = |page: &PageEntry| page.state.is_visible();
        Self::of_difference(before.filter(listed) != after.filter(listed))
    }

    /// The effect of a write after which the file says something else about
    /// the record (`differs`), or does not.
    const fn of_difference(differs: bool) -> Self {
        if differs {
            Self::Changes
        } else {
            Self::Nothing
        }
    }
}

/// Why no sitemap can be written: the content passes a limit of the sitemap
/// protocol. The message is for the operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LimitError {
    /// More than [`MAX_ADDRESSES`] addresses.
    #[error(
        "the sitemap would list {found} addresses, and the sitemap protocol allows \
         {MAX_ADDRESSES} in one file; backend3 has to write several files and a sitemap index \
         before it can list them all"
    )]
    Addresses {
        /// How many there are.
        found: usize,
    },
    /// More than [`MAX_BYTES`] bytes.
    #[error(
        "the sitemap would have {found} bytes, and the sitemap protocol allows {MAX_BYTES} in \
         one file; backend3 has to write several files and a sitemap index before it can list \
         every address"
    )]
    Bytes {
        /// How many the file would have.
        found: usize,
    },
}

/// Whether the sitemap may be written: [`ImportGate::Open`] once the import
/// has written each of [`LISTED_TABLES`], or where the settings allow it
/// without (module documentation, "When it may be written").
///
/// - `imported`: the tables for which the activity log holds the entry that
///   the legacy import writes for a table, as
///   `models::activity_log::imported_tables` reads them for
///   [`LISTED_TABLES`].
/// - `allow_without_import`: `settings.sitemap.allow_without_import`, which
///   only a local environment may set.
#[must_use]
pub fn import_gate(imported: &BTreeSet<String>, allow_without_import: bool) -> ImportGate {
    if allow_without_import {
        ImportGate::Open
    } else {
        ImportGate::of(LISTED_TABLES, imported)
    }
}

/// The addresses of the sitemap, in its order: the fixed pages, then the
/// visible pages by slug, then the visible posts by id (module
/// documentation).
///
/// - `site`: `settings.public_site_url`, on which every address stands.
/// - `pages`: the pages, in any order. One that the public API does not show
///   is left out, whether or not the reader left it out already.
/// - `posts`: the posts, as `pages`.
#[must_use]
pub fn listed_addresses(site: &BaseUrl, pages: &[PageEntry], posts: &[PostEntry]) -> Vec<Address> {
    let mut pages: Vec<&PageEntry> = pages
        .iter()
        .filter(|page| page.state.is_visible())
        .collect();
    pages.sort_by(|a, b| a.slug.cmp(&b.slug));
    let mut posts: Vec<&PostEntry> = posts
        .iter()
        .filter(|post| post.state.is_visible())
        .collect();
    posts.sort_by_key(|post| post.id);

    let fixed = fixed_page_urls(site)
        .into_iter()
        .map(|loc| Address { loc, lastmod: None });
    let pages = pages.into_iter().map(|page| Address {
        loc: page_url(site, &page.slug),
        lastmod: Some(page.updated_at),
    });
    let posts = posts.into_iter().map(|post| Address {
        loc: post_url(site, post.id),
        lastmod: Some(post.updated_at),
    });
    fixed.chain(pages).chain(posts).collect()
}

/// The sitemap file's text: UTF-8, one address per line.
///
/// - `addresses`: what it lists, in order ([`listed_addresses`]).
///
/// # Errors
///
/// [`LimitError`] when the file would pass a limit of the sitemap protocol.
pub fn render(addresses: &[Address]) -> Result<String, LimitError> {
    check_count(addresses.len())?;
    let mut text = String::from(HEAD);
    for address in addresses {
        text.push_str("  <url><loc>");
        push_escaped(&mut text, &address.loc);
        text.push_str("</loc>");
        if let Some(lastmod) = address.lastmod {
            // Writing to a String cannot fail.
            let _ = write!(
                text,
                "<lastmod>{}</lastmod>",
                lastmod.to_rfc3339_opts(SecondsFormat::Secs, true)
            );
        }
        text.push_str("</url>\n");
    }
    text.push_str(TAIL);
    check_size(text.len())?;
    Ok(text)
}

/// The name under which a new sitemap is written in `media.tmp_dir`, before
/// it is renamed into place: `sitemap-<32 hex digits>.part`.
///
/// - `random`: 16 random bytes, so that no two runs share a name.
#[must_use]
pub fn staging_name(random: [u8; 16]) -> String {
    format!(
        "{STAGING_PREFIX}{:032x}{STAGING_SUFFIX}",
        u128::from_be_bytes(random)
    )
}

/// Whether `name` is one that [`staging_name`] gives. In `media.tmp_dir`,
/// such a file is a sitemap's and no upload's, so a run may remove one that a
/// crash left there.
///
/// - `name`: the name of an entry of the staging folder.
#[must_use]
pub fn is_staging_name(name: &str) -> bool {
    name.strip_prefix(STAGING_PREFIX)
        .and_then(|rest| rest.strip_suffix(STAGING_SUFFIX))
        .is_some_and(|random| {
            random.len() == 32
                && random
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// Refuses more addresses than one file may list.
///
/// - `found`: how many there are.
const fn check_count(found: usize) -> Result<(), LimitError> {
    if found > MAX_ADDRESSES {
        return Err(LimitError::Addresses { found });
    }
    Ok(())
}

/// Refuses more bytes than one file may have.
///
/// - `found`: how many the file would have.
const fn check_size(found: usize) -> Result<(), LimitError> {
    if found > MAX_BYTES {
        return Err(LimitError::Bytes { found });
    }
    Ok(())
}

/// Appends `value` as the text of an XML element, with the five characters
/// that the sitemap protocol asks to have escaped as entities.
///
/// The value is an address, so it holds nothing that XML could not hold even
/// escaped, such as a control character: the site's address is in the URL
/// parser's canonical spelling (`super::base_url`) and every segment after it
/// is percent-encoded (`super::public_urls`).
///
/// - `text`: the file's text so far.
/// - `value`: the address.
fn push_escaped(text: &mut String, value: &str) {
    for character in value.chars() {
        match character {
            '&' => text.push_str("&amp;"),
            '<' => text.push_str("&lt;"),
            '>' => text.push_str("&gt;"),
            '"' => text.push_str("&quot;"),
            '\'' => text.push_str("&apos;"),
            other => text.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;
    use proptest::{collection::vec, option, prelude::*, sample::subsequence};

    use super::*;
    use crate::domain::import_mysql::target::IMPORT_TARGET_TABLES;

    /// The public site of these tests.
    const SITE: &str = "https://www.example.test";

    fn site() -> BaseUrl {
        BaseUrl::parse(SITE).expect("a base URL")
    }

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().expect("an instant")
    }

    fn post(id: i64, published: bool, in_trash: bool) -> PostEntry {
        PostEntry {
            id,
            state: PostState {
                published,
                in_trash,
            },
            updated_at: at("2026-10-24T08:00:00Z"),
        }
    }

    fn page(slug: &str, published: bool, in_trash: bool) -> PageEntry {
        PageEntry {
            slug: slug.to_owned(),
            state: PageState {
                published,
                in_trash,
            },
            updated_at: at("2026-10-24T08:00:00Z"),
        }
    }

    /// The addresses alone, in order.
    fn locs(addresses: &[Address]) -> Vec<&str> {
        addresses
            .iter()
            .map(|address| address.loc.as_str())
            .collect()
    }

    /// `count` addresses, each of `length` bytes.
    fn long_addresses(count: usize, length: usize) -> Vec<Address> {
        vec![
            Address {
                loc: "a".repeat(length),
                lastmod: None,
            };
            count
        ]
    }

    #[test]
    fn without_content_the_sitemap_lists_the_fixed_pages() {
        assert_eq!(
            locs(&listed_addresses(&site(), &[], &[])),
            [
                "https://www.example.test/",
                "https://www.example.test/events",
                "https://www.example.test/archive",
                "https://www.example.test/canteen",
            ]
        );
    }

    /// ADR 0019 §4: published, draft and trashed posts; visible, hidden and
    /// trashed pages. Every state there is.
    #[test]
    fn only_a_published_post_and_a_visible_page_outside_the_trash_are_listed() {
        let posts = [
            post(1, true, false),
            post(2, false, false),
            post(3, true, true),
            post(4, false, true),
        ];
        let pages = [
            page("visible", true, false),
            page("hidden", false, false),
            page("trashed", true, true),
            page("hidden-and-trashed", false, true),
        ];
        let addresses = listed_addresses(&site(), &pages, &posts);
        assert_eq!(
            locs(&addresses)[4..],
            [
                "https://www.example.test/information/visible",
                "https://www.example.test/posts/1",
            ]
        );
    }

    #[test]
    fn the_pages_come_by_slug_and_the_posts_by_id_as_numbers() {
        let posts = [
            post(10, true, false),
            post(9, true, false),
            post(100, true, false),
        ];
        let pages = [
            page("b", true, false),
            page("a-2", true, false),
            page("a", true, false),
        ];
        assert_eq!(
            locs(&listed_addresses(&site(), &pages, &posts))[4..],
            [
                "https://www.example.test/information/a",
                "https://www.example.test/information/a-2",
                "https://www.example.test/information/b",
                "https://www.example.test/posts/9",
                "https://www.example.test/posts/10",
                "https://www.example.test/posts/100",
            ]
        );
    }

    /// The whole file, byte for byte: the protocol's declaration, namespace
    /// and elements, an instant to the second in UTC, and no `changefreq` or
    /// `priority`.
    #[test]
    fn the_file_is_the_protocols_xml() {
        let pages = [PageEntry {
            updated_at: at("2020-11-17T23:59:59.999999Z"),
            ..page("felveteli", true, false)
        }];
        let posts = [PostEntry {
            updated_at: at("2026-10-24T10:00:00+02:00"),
            ..post(600, true, false)
        }];
        let text = render(&listed_addresses(&site(), &pages, &posts)).expect("within the limits");
        assert_eq!(
            text,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>https://www.example.test/</loc></url>
  <url><loc>https://www.example.test/events</loc></url>
  <url><loc>https://www.example.test/archive</loc></url>
  <url><loc>https://www.example.test/canteen</loc></url>
  <url><loc>https://www.example.test/information/felveteli</loc><lastmod>2020-11-17T23:59:59Z</lastmod></url>
  <url><loc>https://www.example.test/posts/600</loc><lastmod>2026-10-24T08:00:00Z</lastmod></url>
</urlset>
"#
        );
    }

    #[test]
    fn the_five_characters_of_the_protocol_are_escaped_and_nothing_else() {
        let mut text = String::new();
        push_escaped(&mut text, "a&b<c>d\"e'f&amp;é%20");
        assert_eq!(text, "a&amp;b&lt;c&gt;d&quot;e&apos;f&amp;amp;é%20");
        // A site's address may hold two of them.
        let site = BaseUrl::parse("https://www.example.test/a&b's").expect("a base URL");
        let text = render(&listed_addresses(&site, &[], &[])).expect("within the limits");
        assert!(
            text.contains("<loc>https://www.example.test/a&amp;b&apos;s/events</loc>"),
            "{text}"
        );
    }

    #[test]
    fn a_file_holds_at_most_50_000_addresses() {
        assert!(render(&long_addresses(MAX_ADDRESSES, 1)).is_ok());
        let error = render(&long_addresses(MAX_ADDRESSES + 1, 1)).expect_err("one too many");
        assert_eq!(error, LimitError::Addresses { found: 50_001 });
        let text = error.to_string();
        assert!(
            text.contains("50001 addresses") && text.contains("allows 50000"),
            "{text}"
        );
    }

    #[test]
    fn a_file_holds_at_most_50_mib() {
        assert!(check_size(MAX_BYTES).is_ok());
        assert_eq!(
            check_size(MAX_BYTES + 1),
            Err(LimitError::Bytes {
                found: MAX_BYTES + 1
            })
        );
        // The whole file counts, what stands around the addresses included.
        let error = render(&long_addresses(1, MAX_BYTES)).expect_err("too large");
        assert!(matches!(error, LimitError::Bytes { found } if found > MAX_BYTES));
        assert!(error.to_string().contains("allows 52428800"), "{error}");
    }

    #[test]
    fn the_sitemap_waits_for_the_import_of_both_tables() {
        for (imported, waits_for) in [
            (vec![], vec!["pages", "posts"]),
            (vec!["posts"], vec!["pages"]),
            (vec!["pages"], vec!["posts"]),
            (vec!["events", "users"], vec!["pages", "posts"]),
        ] {
            let imported: BTreeSet<String> = imported.into_iter().map(str::to_owned).collect();
            assert_eq!(
                import_gate(&imported, false),
                ImportGate::WaitsFor(waits_for),
                "{imported:?}"
            );
            assert_eq!(import_gate(&imported, true), ImportGate::Open);
        }
        let both = BTreeSet::from(LISTED_TABLES.map(str::to_owned));
        assert_eq!(import_gate(&both, false), ImportGate::Open);
        assert_eq!(import_gate(&both, true), ImportGate::Open);
    }

    /// Every step of a post and of a page, by the states that it leads from
    /// and to.
    #[test]
    fn a_write_changes_the_sitemap_when_the_record_is_listed_before_or_after_it() {
        use SitemapEffect::{Changes, Nothing};
        // (published, in the trash), before and after, as rows of a table.
        let (draft, live) = (Some((false, false)), Some((true, false)));
        let (trashed_draft, trashed) = (Some((false, true)), Some((true, true)));
        for (step, before, after, effect) in [
            ("a create of a draft", None, draft, Nothing),
            ("a create of a published record", None, live, Changes),
            ("an edit of a draft", draft, draft, Nothing),
            ("a publish", draft, live, Changes),
            ("an edit of a published record", live, live, Changes),
            ("an unpublish", live, draft, Changes),
            ("a delete of a draft", draft, trashed_draft, Nothing),
            ("a delete of a published record", live, trashed, Changes),
            ("a restore of a draft", trashed_draft, draft, Nothing),
            ("a restore of a published record", trashed, live, Changes),
            ("a purge of a draft", trashed_draft, None, Nothing),
            ("a purge of a published record", trashed, None, Nothing),
        ] {
            let saved = at("2026-12-24T09:30:00Z");
            let of_post = |state: Option<(bool, bool)>| {
                state.map(|(published, in_trash)| post(7, published, in_trash))
            };
            let of_page = |state: Option<(bool, bool)>| {
                state.map(|(published, in_trash)| page("menza", published, in_trash))
            };
            assert_eq!(
                SitemapEffect::of_post(
                    of_post(before),
                    of_post(after).map(|post| PostEntry {
                        updated_at: saved,
                        ..post
                    }),
                ),
                effect,
                "{step}, a post"
            );
            assert_eq!(
                SitemapEffect::of_page(
                    of_page(before),
                    of_page(after).map(|page| PageEntry {
                        updated_at: saved,
                        ..page
                    }),
                ),
                effect,
                "{step}, a page"
            );
        }
    }

    /// A new slug alone moves the page's address, and a write that leaves the
    /// row as it was, `updated_at` included, changes nothing.
    #[test]
    fn a_new_slug_changes_the_sitemap_and_the_same_row_does_not() {
        let effect = |before: &PageEntry, after: &PageEntry| {
            SitemapEffect::of_page(Some(before.clone()), Some(after.clone()))
        };
        let shown = page("menza", true, false);
        let moved = page("etkezes", true, false);
        assert_eq!(effect(&shown, &moved), SitemapEffect::Changes);
        assert_eq!(effect(&shown, &shown), SitemapEffect::Nothing);
        let hidden = |slug| page(slug, false, false);
        assert_eq!(
            effect(&hidden("menza"), &hidden("etkezes")),
            SitemapEffect::Nothing
        );
        let shown = post(7, true, false);
        assert_eq!(
            SitemapEffect::of_post(Some(shown), Some(shown)),
            SitemapEffect::Nothing
        );
    }

    /// The import writes an entry only for a table of its list, so a table
    /// that is not on it would keep the sitemap waiting for ever.
    #[test]
    fn the_import_writes_every_table_that_the_sitemap_waits_for() {
        for table in LISTED_TABLES {
            assert!(IMPORT_TARGET_TABLES.contains(&table), "{table}");
        }
    }

    /// The lock is no other's: classes are told apart by their first number.
    #[test]
    fn the_lock_has_a_class_of_its_own() {
        let (class, _) = WRITE_LOCK;
        assert_eq!(class.to_be_bytes(), *b"smap");
        assert_ne!(class, crate::domain::media_trash::UNLISTED_PURGE_LOCK.0);
        assert_ne!(class, crate::domain::dish_picker::INLINE_CREATE_LOCK_CLASS);
    }

    #[test]
    fn a_staged_sitemap_is_told_from_an_uploads_staging_file() {
        let mut random = [0; 16];
        random[15] = 0xAB;
        let name = staging_name(random);
        assert_eq!(name, format!("sitemap-{}ab.part", "0".repeat(30)));
        assert!(is_staging_name(&name));
        for other in [
            // What the uploads of `models::media` are staged under.
            format!("upload-{}ab.part", "0".repeat(30)),
            format!("store-{}ab.png", "0".repeat(30)),
            // Near misses.
            format!("sitemap-{}AB.part", "0".repeat(30)),
            format!("sitemap-{}b.part", "0".repeat(30)),
            format!("sitemap-{}ab.part.bak", "0".repeat(30)),
            "sitemap-.part".to_owned(),
            "sitemap.xml".to_owned(),
            String::new(),
        ] {
            assert!(!is_staging_name(&other), "{other}");
        }
    }

    /// Any instant of the years that RFC 3339 can write.
    fn instant() -> impl Strategy<Value = DateTime<Utc>> {
        let year = |year| {
            Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0)
                .single()
                .expect("valid")
        };
        (
            year(1).timestamp()..year(9999).timestamp(),
            0_u32..1_000_000_000,
        )
            .prop_map(|(seconds, nanos)| {
                Utc.timestamp_opt(seconds, nanos)
                    .single()
                    .expect("in range")
            })
    }

    fn posts() -> impl Strategy<Value = Vec<PostEntry>> {
        vec(
            (any::<i64>(), any::<bool>(), any::<bool>(), instant()).prop_map(
                |(id, published, in_trash, updated_at)| PostEntry {
                    updated_at,
                    ..post(id, published, in_trash)
                },
            ),
            0..20,
        )
    }

    fn pages() -> impl Strategy<Value = Vec<PageEntry>> {
        vec(
            ("[a-z0-9-]{1,191}", any::<bool>(), any::<bool>(), instant()).prop_map(
                |(slug, published, in_trash, updated_at)| PageEntry {
                    updated_at,
                    ..page(&slug, published, in_trash)
                },
            ),
            0..20,
        )
    }

    /// A post in any state, or none.
    fn any_post() -> impl Strategy<Value = Option<PostEntry>> {
        option::of((any::<bool>(), any::<bool>(), instant()).prop_map(
            |(published, in_trash, updated_at)| PostEntry {
                updated_at,
                ..post(7, published, in_trash)
            },
        ))
    }

    /// A page in any state, or none, with one of a few slugs, so that two
    /// often share theirs.
    fn any_page() -> impl Strategy<Value = Option<PageEntry>> {
        option::of(("[a-c]", any::<bool>(), any::<bool>(), instant()).prop_map(
            |(slug, published, in_trash, updated_at)| PageEntry {
                updated_at,
                ..page(&slug, published, in_trash)
            },
        ))
    }

    proptest! {
        /// The rule against the generator itself: a write has an effect
        /// exactly when the list of the addresses differs.
        #[test]
        fn a_write_has_an_effect_exactly_when_the_list_differs(
            (post_before, post_after) in (any_post(), any_post()),
            (page_before, page_after) in (any_page(), any_page()),
        ) {
            let site = site();
            let listed = |pages: &Option<PageEntry>, posts: &Option<PostEntry>| {
                listed_addresses(&site, pages.as_slice(), posts.as_slice())
            };
            let effect_of = |same| if same { SitemapEffect::Nothing } else { SitemapEffect::Changes };
            prop_assert_eq!(
                SitemapEffect::of_post(post_before, post_after),
                effect_of(listed(&None, &post_before) == listed(&None, &post_after))
            );
            let same = listed(&page_before, &None) == listed(&page_after, &None);
            prop_assert_eq!(SitemapEffect::of_page(page_before, page_after), effect_of(same));
        }

        #[test]
        fn every_visible_item_is_listed_once_with_its_last_change(
            pages in pages(),
            posts in posts(),
        ) {
            let site = site();
            let listed = listed_addresses(&site, &pages, &posts);
            let mut expected: Vec<(String, Option<DateTime<Utc>>)> = pages
                .iter()
                .filter(|page| page.state.is_visible())
                .map(|page| (page_url(&site, &page.slug), Some(page.updated_at)))
                .chain(
                    posts
                        .iter()
                        .filter(|post| post.state.is_visible())
                        .map(|post| (post_url(&site, post.id), Some(post.updated_at))),
                )
                .chain(fixed_page_urls(&site).map(|url| (url, None)))
                .collect();
            let mut found: Vec<(String, Option<DateTime<Utc>>)> = listed
                .iter()
                .map(|address| (address.loc.clone(), address.lastmod))
                .collect();
            expected.sort();
            found.sort();
            prop_assert_eq!(found, expected);
            // The protocol's limit on one address, for the longest slug.
            for address in &listed {
                prop_assert!(address.loc.starts_with(SITE) && address.loc.len() < 2_048);
            }
        }

        #[test]
        fn the_order_of_the_rows_changes_nothing(
            (posts, shuffled) in posts().prop_flat_map(|mut posts| {
                // Ids are unique, as the primary key keeps them.
                posts.sort_by_key(|post| post.id);
                posts.dedup_by_key(|post| post.id);
                (Just(posts.clone()), Just(posts).prop_shuffle())
            }),
            (pages, turned) in pages().prop_flat_map(|mut pages| {
                // So are the slugs of the live pages.
                pages.sort_by(|a, b| a.slug.cmp(&b.slug));
                pages.dedup_by(|a, b| a.slug == b.slug);
                (Just(pages.clone()), Just(pages).prop_shuffle())
            }),
        ) {
            let site = site();
            prop_assert_eq!(
                render(&listed_addresses(&site, &pages, &posts)),
                render(&listed_addresses(&site, &turned, &shuffled))
            );
        }

        #[test]
        fn escaping_leaves_no_markup_and_is_undone_by_the_entities(value in "\\PC{0,40}") {
            let mut text = String::new();
            push_escaped(&mut text, &value);
            prop_assert!(!text.contains(['<', '>', '"', '\'']), "{}", text);
            let undone = text
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&amp;", "&");
            prop_assert_eq!(undone, value);
        }

        #[test]
        fn every_staging_name_is_told_and_holds_its_bytes(
            random in any::<[u8; 16]>(),
            other in "\\PC{0,48}",
        ) {
            let name = staging_name(random);
            prop_assert!(is_staging_name(&name));
            let digits = &name[STAGING_PREFIX.len()..STAGING_PREFIX.len() + 32];
            prop_assert_eq!(u128::from_str_radix(digits, 16), Ok(u128::from_be_bytes(random)));
            // Only what a name could have been made of is taken for one.
            if is_staging_name(&other) {
                prop_assert_eq!(other.len(), name.len());
            }
        }

        #[test]
        fn the_gate_opens_exactly_when_both_tables_are_imported(
            imported in subsequence(IMPORT_TARGET_TABLES.to_vec(), 0..=16),
            allow in any::<bool>(),
        ) {
            let imported: BTreeSet<String> = imported.into_iter().map(str::to_owned).collect();
            let open = allow || LISTED_TABLES.iter().all(|table| imported.contains(*table));
            prop_assert_eq!(import_gate(&imported, allow) == ImportGate::Open, open);
        }
    }
}
