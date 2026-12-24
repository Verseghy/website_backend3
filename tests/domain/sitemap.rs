//! The sitemap's XML against the sitemap protocol (ADR 0019 §4), read back by
//! a strict reader of its own (`tests/support/sitemap_xml.rs`): whatever the
//! site's address, the slugs, the ids and the instants are, the file is a
//! valid sitemap that says exactly what it was made from. What is listed, in
//! which order, and the file byte for byte are tested in
//! `src/domain/sitemap.rs`.

use backend3::domain::{
    base_url::BaseUrl,
    public_pages, public_posts,
    public_urls::{fixed_page_urls, page_url, post_url},
    sitemap::{MAX_ADDRESSES, MAX_BYTES, PageEntry, PostEntry, listed_addresses, render},
};
use chrono::{DateTime, TimeZone as _, Utc};
use proptest::{
    collection::{btree_map, vec},
    prelude::*,
};

use crate::support::sitemap_xml::{Entry, read};

/// Any second of the years 1 to 9998, with a fraction that the file drops.
fn instant() -> impl Strategy<Value = (DateTime<Utc>, DateTime<Utc>)> {
    let first = |year| {
        Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0)
            .single()
            .expect("valid")
            .timestamp()
    };
    (first(1)..first(9999), 0_u32..1_000_000_000).prop_map(|(second, nanos)| {
        let at = |nanos| Utc.timestamp_opt(second, nanos).single().expect("valid");
        (at(nanos), at(0))
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn the_file_is_a_sitemap_that_reads_back_as_what_it_was_made_from(
        // `&` and `'` stand unencoded in a canonical address, and the
        // protocol asks to escape both.
        site in "https?://[a-z]{1,12}\\.test(:81[0-9]{2})?(/[a-z&']{1,8}){0,2}",
        pages in btree_map("[a-z0-9-]{1,191}", instant(), 0..12),
        posts in btree_map(any::<i64>(), instant(), 0..12),
    ) {
        let site = BaseUrl::parse(&site).expect("a base URL");
        let page_entries: Vec<PageEntry> = pages
            .iter()
            .map(|(slug, (updated_at, _))| PageEntry {
                slug: slug.clone(),
                state: public_pages::VISIBLE,
                updated_at: *updated_at,
            })
            .collect();
        let post_entries: Vec<PostEntry> = posts
            .iter()
            .map(|(id, (updated_at, _))| PostEntry {
                id: *id,
                state: public_posts::VISIBLE,
                updated_at: *updated_at,
            })
            .collect();
        let expected: Vec<Entry> = fixed_page_urls(&site)
            .into_iter()
            .map(|loc| Entry { loc, lastmod: None })
            .chain(pages.iter().map(|(slug, (_, second))| Entry {
                loc: page_url(&site, slug),
                lastmod: Some(*second),
            }))
            .chain(posts.iter().map(|(id, (_, second))| Entry {
                loc: post_url(&site, *id),
                lastmod: Some(*second),
            }))
            .collect();
        let text = render(&listed_addresses(&site, &page_entries, &post_entries))
            .expect("within the limits");
        prop_assert_eq!(read(text.as_bytes()), Ok(expected));
    }

    /// The reader itself never panics, whatever it is given.
    #[test]
    fn the_reader_answers_any_bytes(bytes in vec(any::<u8>(), 0..200)) {
        let _ = read(&bytes);
    }
}

/// The largest file that the protocol's 50,000 addresses can give here, with
/// the longest slug that a page can have, is far below the byte limit. So on
/// the public site the number of addresses is the limit that counts.
#[test]
fn the_longest_file_of_50_000_addresses_is_within_the_byte_limit() {
    let site = BaseUrl::parse("https://verseghy-gimnazium.net").expect("a base URL");
    let updated_at = "2026-10-24T08:00:00Z".parse().expect("an instant");
    let pages: Vec<PageEntry> = (0..MAX_ADDRESSES - 4)
        .map(|number| PageEntry {
            slug: format!("{number:0>191}"),
            state: public_pages::VISIBLE,
            updated_at,
        })
        .collect();
    let text = render(&listed_addresses(&site, &pages, &[])).expect("within both limits");
    assert!(text.len() < MAX_BYTES / 2, "{} bytes", text.len());
    assert_eq!(
        read(text.as_bytes()).expect("a sitemap").len(),
        MAX_ADDRESSES
    );
}

/// A reader that took anything would prove nothing.
#[test]
fn the_reader_refuses_what_is_no_sitemap() {
    let document = |entries: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">{entries}</urlset>\n"
        )
    };
    let good = "<url><loc>http://a.test/</loc><lastmod>2026-10-24T08:00:00Z</lastmod></url>";
    assert_eq!(read(document(good).as_bytes()).expect("valid").len(), 1);
    for (entries, problem) in [
        ("", "0 addresses"),
        ("<url></url>", "expected \"<loc>\""),
        ("<url><loc>/posts/1</loc></url>", "relative URL"),
        ("<url><loc>http://a.test</loc></url>", "is not written as"),
        ("<url><loc>http://a.test/&b</loc></url>", "starts no entity"),
        ("<url><loc>http://a.test/'</loc></url>", "character '\\''"),
        ("<url><loc>http://a.test/\u{1}</loc></url>", "character"),
        ("<url><loc>http://a.test/</url>", "expected \"</loc>\""),
        (
            "<url><lastmod>2026-10-24T08:00:00Z</lastmod><loc>http://a.test/</loc></url>",
            "expected \"<loc>\"",
        ),
        (
            "<url><loc>http://a.test/</loc><priority>0.5</priority></url>",
            "expected \"</url>\"",
        ),
        (
            "<url><loc>http://a.test/</loc><lastmod>2026-10-24</lastmod></url>",
            "2026-10-24",
        ),
        (
            "<url><loc>http://a.test/</loc><lastmod>2026-10-24T08:00:00.5Z</lastmod></url>",
            "2026-10-24",
        ),
        (
            "<url><loc>http://a.test/</loc><lastmod>2026-1-2T08:00:00Z</lastmod></url>",
            "is not written as",
        ),
        (
            "<url><loc>http://a.test/</loc></url><url><loc>http://a.test/</loc></url>",
            "listed twice",
        ),
        ("text", "expected \"<url>\""),
        ("<!-- note -->", "expected \"<url>\""),
    ] {
        let error = read(document(entries).as_bytes()).expect_err(entries);
        assert!(error.contains(problem), "{entries}: {error}");
    }
    let whole = document(good);
    for broken in [
        whole.replace("UTF-8", "ISO-8859-2"),
        whole.replace("sitemap/0.9", "sitemap/0.84"),
        whole.replace("</urlset>", ""),
        format!("\u{feff}{whole}"),
        format!("{whole}x"),
        whole.split_once('\n').expect("two lines").1.to_owned(),
    ] {
        assert!(read(broken.as_bytes()).is_err(), "{broken}");
    }
    let long = format!("<url><loc>http://a.test/{}</loc></url>", "a".repeat(2_048));
    assert!(read(document(&long).as_bytes()).is_err());
}
