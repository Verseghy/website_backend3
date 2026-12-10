//! The slug, „URL-név”, that a page gets from its title (ADR 0018 §2.3;
//! parity PAGE-01).
//!
//! A page's public address is `/information/<slug>`. When an editor leaves
//! the slug empty, backend3 derives it from the title with [`generate`],
//! which also skips every slug that is taken. The caller passes the slugs of
//! the live and the trashed pages, so a restore never finds its slug given
//! away by the server (ADR 0018 §2.1).
//!
//! A generated slug is never empty, has at most [`SLUG_MAX_CHARS`]
//! characters, all of them `a`-`z`, `0`-`9` or `-`, never starts or ends with
//! `-` and never holds `--`. A typed or an imported slug may look otherwise,
//! within the `pages_slug_format` CHECK of the `pages` table, which [`is_slug`]
//! answers before a save: an editor who types `a--b` gets it (ADR 0018 §2.1).

use std::collections::BTreeSet;

use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};

/// The most characters a slug has (ADR 0018 §2.1).
pub const SLUG_MAX_CHARS: usize = 191;

/// The slug of a title that has no letter or digit to make one from, such as
/// „??” (ADR 0018 §2.3 step 6).
pub const FALLBACK_SLUG: &str = "oldal";

/// The slug of a new page: the one its title gives, or, when a page has that
/// one, the same with the first free `-1`, `-2`, … at its end (ADR 0018 §2.3).
///
/// - `title`: the page's title.
/// - `taken`: the slug of every page, live or trashed.
#[must_use]
pub fn generate(title: &str, taken: &BTreeSet<String>) -> String {
    let slug = from_title(title);
    if taken.contains(&slug) {
        with_free_suffix(&slug, taken)
    } else {
        slug
    }
}

/// Whether `text` may be stored as a slug: not empty, and every character
/// one of `a`-`z`, `0`-`9` and `-`, as the `pages_slug_format` CHECK of the
/// `pages` table (`^[a-z0-9-]+$`) wants it (ADR 0009, ADR 0018 §2.1). The
/// length is the caller's to check, against [`SLUG_MAX_CHARS`], so that a
/// long slug is refused as a long text.
///
/// - `text`: the trimmed slug as the editor typed it.
#[must_use]
pub fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|char| matches!(char, 'a'..='z' | '0'..='9' | '-'))
}

/// Steps 1 to 7 of ADR 0018 §2.3: the slug that `title` alone gives.
///
/// Step 2, the Hungarian letters, needs no table of its own: NFKD takes the
/// accents off all nine of them, as it does for ä and ç. A capital that only
/// NFKD brings out, such as the „TM” of ™, counts as a separator, because the
/// lower-casing of step 1 comes first.
fn from_title(title: &str) -> String {
    let lower = title.to_lowercase();
    let mut slug = String::new();
    for char in lower.nfkd().filter(|&char| !is_combining_mark(char)) {
        if char.is_ascii_lowercase() || char.is_ascii_digit() {
            slug.push(char);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = cut(&slug, SLUG_MAX_CHARS);
    if slug.is_empty() { FALLBACK_SLUG } else { slug }.to_owned()
}

/// Step 8 of ADR 0018 §2.3: `<slug>-<n>` with the smallest `n` from 1 that
/// `taken` does not hold, the slug shortened where the suffix needs the room.
///
/// - `slug`: a slug of [`from_title`].
/// - `taken`: as for [`generate`].
fn with_free_suffix(slug: &str, taken: &BTreeSet<String>) -> String {
    // Every `n` gives another slug, so this ends after at most one step more
    // than `taken` has slugs.
    let mut n = 1_usize;
    loop {
        let suffix = format!("-{n}");
        let candidate = format!("{}{suffix}", cut(slug, SLUG_MAX_CHARS - suffix.len()));
        if !taken.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// The first `max` characters of `slug`, which is ASCII, without a `-` at the
/// end.
fn cut(slug: &str, max: usize) -> &str {
    slug.get(..max).unwrap_or(slug).trim_end_matches('-')
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// The set of `slugs`.
    fn taken<const N: usize>(slugs: [&str; N]) -> BTreeSet<String> {
        slugs.map(str::to_owned).into()
    }

    /// ADR 0018 §2.3's oracle for a generated slug.
    fn is_generated_slug(slug: &str) -> bool {
        (1..=SLUG_MAX_CHARS).contains(&slug.len())
            && slug
                .chars()
                .all(|char| matches!(char, 'a'..='z' | '0'..='9' | '-'))
            && !slug.starts_with('-')
            && !slug.ends_with('-')
            && !slug.contains("--")
    }

    #[test]
    fn a_typed_slug_holds_only_lowercase_ascii_letters_digits_and_hyphens() {
        for slug in [
            "menza",
            "a",
            "2026-2027",
            "-",
            "a--b",
            "-menza-",
            &"a".repeat(300),
        ] {
            assert!(is_slug(slug), "{slug:?}");
        }
        for text in [
            "",
            "Menza",
            "menza ",
            "étkezés",
            "menza_2026",
            "a/b",
            "a.b",
            "\0",
            "ｍ",
        ] {
            assert!(!is_slug(text), "{text:?}");
        }
    }

    #[test]
    fn a_title_gives_its_slug() {
        for (title, slug) in [
            ("Beiskolázás", "beiskolazas"),
            (
                "ÁRVÍZTŰRŐ tükörfúrógép, éíóöőúüű",
                "arvizturo-tukorfurogep-eiooouuu",
            ),
            // The same letters written with combining marks.
            ("A\u{301}rvi\u{301}ztu\u{30B}ro\u{30B}", "arvizturo"),
            ("Käse & Façade", "kase-facade"),
            // ß has no ASCII decomposition.
            ("Straße", "stra-e"),
            ("2026/2027. tanév (tervezet)", "2026-2027-tanev-tervezet"),
            ("  -- Menza – befizetés --  ", "menza-befizetes"),
            ("ﬁzika m² №1", "fizika-m2-o1"),
            ("??", FALLBACK_SLUG),
            ("", FALLBACK_SLUG),
            ("Школа", FALLBACK_SLUG),
        ] {
            assert_eq!(generate(title, &BTreeSet::new()), slug, "{title:?}");
        }
    }

    #[test]
    fn a_long_title_is_cut_without_a_hyphen_at_the_end() {
        assert_eq!(
            generate(&"á".repeat(200), &BTreeSet::new()),
            "a".repeat(191)
        );
        // The 191st character is the hyphen.
        let title = format!("{} b", "a".repeat(190));
        assert_eq!(generate(&title, &BTreeSet::new()), "a".repeat(190));
    }

    #[test]
    fn a_taken_slug_gets_the_first_free_number() {
        for (slugs, slug) in [
            (taken(["menza-1", "menzak"]), "menza"),
            (taken(["menza"]), "menza-1"),
            (taken(["menza", "menza-1", "menza-3"]), "menza-2"),
        ] {
            assert_eq!(generate("Menza", &slugs), slug, "{slugs:?}");
        }
        assert_eq!(generate("??", &taken([FALLBACK_SLUG])), "oldal-1");
    }

    #[test]
    fn a_number_that_does_not_fit_shortens_the_slug_first() {
        let long = "a".repeat(191);
        let mut slugs = BTreeSet::from([long.clone()]);
        for n in 1..=9 {
            let slug = generate(&long, &slugs);
            assert_eq!(slug, format!("{}-{n}", "a".repeat(189)));
            slugs.insert(slug);
        }
        assert_eq!(generate(&long, &slugs), format!("{}-10", "a".repeat(188)));
        // Cut to 189 characters, this one would end with a hyphen.
        let hyphen = format!("{}-bb", "a".repeat(188));
        assert_eq!(
            generate(&hyphen, &BTreeSet::from([hyphen.clone()])),
            format!("{}-1", "a".repeat(188))
        );
    }

    /// Titles of any characters, of Hungarian words, and of few characters
    /// around the length limit.
    fn title() -> impl Strategy<Value = String> {
        prop_oneof![
            any::<String>(),
            "[a-zA-ZáéíóöőúüűÁÉÍÓÖŐÚÜŰäçß0-9 ,.?!–-]{0,40}",
            "[aá -]{180,200}",
        ]
    }

    proptest! {
        #[test]
        fn every_generated_slug_is_valid_and_free(title in title(), pages in 1_usize..13) {
            // Pages with the same title, one after the other.
            let mut slugs = BTreeSet::new();
            for _ in 0..pages {
                let slug = generate(&title, &slugs);
                prop_assert!(is_generated_slug(&slug), "{slug:?}");
                prop_assert!(slugs.insert(slug.clone()), "{slug:?} was taken");
            }
        }

        #[test]
        fn is_slug_is_the_check_of_the_schema(text in prop_oneof![any::<String>(), "[a-z0-9-]{0,8}", "[a-zA-Z0-9 _-]{0,8}"]) {
            let schema = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
            prop_assert_eq!(is_slug(&text), schema);
        }

        #[test]
        fn every_generated_slug_may_be_stored(title in title(), taken in proptest::collection::btree_set("[a-z-]{1,6}", 0..6)) {
            prop_assert!(is_slug(&generate(&title, &taken)));
        }

        #[test]
        fn a_generated_slug_gives_itself(title in title()) {
            let slug = generate(&title, &BTreeSet::new());
            prop_assert_eq!(generate(&slug, &BTreeSet::new()), slug);
        }
    }
}
