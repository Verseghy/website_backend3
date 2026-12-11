//! The slug, „URL-név”, that a page gets from its title (ADR 0018 §2.3;
//! parity PAGE-01), and the one that a copy of a page gets (Clone, ADR 0018
//! §2.4).
//!
//! A page's public address is `/information/<slug>`. When an editor leaves
//! the slug empty, backend3 derives it from the title with [`generate`],
//! which also skips every slug that is taken. A copy of a page gets the
//! source page's slug with the first free number, [`clone_slug`]. The caller
//! passes the slugs of the live and the trashed pages, so a restore never
//! finds its slug given away by the server (ADR 0018 §2.1).
//!
//! A generated slug is never empty, has at most [`SLUG_MAX_CHARS`]
//! characters, all of them `a`-`z`, `0`-`9` or `-`, never starts or ends with
//! `-` and never holds `--`. A typed or an imported slug may look otherwise,
//! within the `pages_slug_format` CHECK of the `pages` table, which [`is_slug`]
//! answers before a save: an editor who types `a--b` gets it (ADR 0018 §2.1).
//! A copy's slug keeps what its source's has, but for hyphens at the end of
//! the kept part, so it may look otherwise too ([`clone_slug`] says why).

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

/// The slug of a copy of a page (Clone, ADR 0018 §2.4): the source page's
/// slug followed by `-<n>`, with the smallest `n` from 1 that `taken` does
/// not hold, shortened to fit [`SLUG_MAX_CHARS`] characters.
///
/// - `source`: the slug of the page that is copied, as stored: typed,
///   generated or imported.
/// - `taken`: the slug of every page, live or trashed, the source's own
///   included.
///
/// The number always comes, also when `source` itself is free, so that a
/// copy never takes its source's address, even one that the source is about
/// to leave. The part before it is the longest start of `source` that leaves
/// room for `-<n>`, without the hyphens at its end, so the join never adds a
/// `--` (`menza-` gives `menza-1`). Where `-<n>` does not fit after the whole
/// source, the shortened start counts, and its first free number is the one
/// taken, as for a long title (ADR 0018 §2.3 step 8).
///
/// A typed or an imported source may start with a hyphen or hold `--`
/// (`-menza`, `a--b`). ADR 0018 §2.1 counted a copy's slug among the
/// generated ones, which have neither, while §2.4 made it the source's slug
/// with the number; for such a source the two differ. ADR 0077 §1 settles
/// it: a copy keeps the source as it is stored, all but the hyphens at the
/// end of the part that it keeps (`a--b` gives `a--b-1`, `-menza` gives
/// `-menza-1`).
///
/// The result is never in `taken`, has at most [`SLUG_MAX_CHARS`]
/// characters, and is a slug ([`is_slug`]) whenever `source` is one, as every
/// stored slug is: the `pages_slug_format` CHECK holds for the copy too.
#[must_use]
pub fn clone_slug(source: &str, taken: &BTreeSet<String>) -> String {
    with_free_suffix(source, taken)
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
/// - `slug`: a slug of [`from_title`], or the source slug of a copy
///   ([`clone_slug`]).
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

/// The first `max` characters of `slug`, without a `-` at the end.
///
/// A slug is ASCII, but [`clone_slug`] takes any text, so the cut counts
/// characters, never bytes: a byte index inside a character would leave the
/// text whole and longer than `max`.
fn cut(slug: &str, max: usize) -> &str {
    let end = slug
        .char_indices()
        .nth(max)
        .map_or(slug.len(), |(index, _)| index);
    slug[..end].trim_end_matches('-')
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

    #[test]
    fn a_copy_gets_the_source_slug_with_the_first_free_number() {
        for (slugs, slug) in [
            (taken(["menza"]), "menza-1"),
            (taken(["menza", "menza-1", "menza-3"]), "menza-2"),
            // A number that the source itself ends in is part of its slug.
            (taken(["menza-1"]), "menza-1-1"),
            // Only `<source>-<n>` counts as taken: other slugs that start
            // alike do not.
            (
                taken(["menza", "menza-10", "menza-1x", "menzak-1"]),
                "menza-1",
            ),
        ] {
            let source = slugs
                .iter()
                .min_by_key(|slug| slug.len())
                .expect("a source");
            assert_eq!(clone_slug(source, &slugs), slug, "{slugs:?}");
        }
        // A trashed page's slug is in `taken` too: the caller passes it.
        assert_eq!(
            clone_slug("menza", &taken(["menza", "menza-1", "menza-2"])),
            "menza-3"
        );
    }

    #[test]
    fn a_copy_always_gets_a_number_even_when_the_source_slug_is_free() {
        // The source page is about to leave its slug, or `taken` missed it:
        // the copy still never takes the source's address.
        assert_eq!(clone_slug("menza", &BTreeSet::new()), "menza-1");
    }

    #[test]
    fn a_copy_keeps_what_a_typed_or_imported_slug_holds_but_a_hyphen_at_its_end() {
        for (source, slug) in [
            ("a--b", "a--b-1"),
            ("-menza", "-menza-1"),
            ("menza-", "menza-1"),
            ("menza---", "menza-1"),
            ("2026-2027", "2026-2027-1"),
            // A slug of hyphens alone keeps nothing before the number.
            ("-", "-1"),
        ] {
            let slugs = taken([source]);
            let copy = clone_slug(source, &slugs);
            assert_eq!(copy, slug, "{source:?}");
            assert!(is_slug(&copy), "{copy:?}");
        }
    }

    #[test]
    fn a_long_source_slug_is_shortened_to_make_room_for_the_number() {
        let long = "a".repeat(SLUG_MAX_CHARS);
        let mut slugs = taken([long.as_str()]);
        for n in 1..=9 {
            let slug = clone_slug(&long, &slugs);
            assert_eq!(slug, format!("{}-{n}", "a".repeat(189)));
            slugs.insert(slug);
        }
        assert_eq!(clone_slug(&long, &slugs), format!("{}-10", "a".repeat(188)));
        // Cut to 189 characters, this one would end with a hyphen.
        let hyphen = format!("{}-bb", "a".repeat(188));
        assert_eq!(
            clone_slug(&hyphen, &taken([hyphen.as_str()])),
            format!("{}-1", "a".repeat(188))
        );
        // A copy of a copy of a long slug stays within the limit: there is no
        // room for a second number, so it takes the next free one of the
        // shortened start.
        let copy = clone_slug(&long, &taken([long.as_str()]));
        assert_eq!(
            clone_slug(&copy, &taken([long.as_str(), copy.as_str()])),
            format!("{}-2", "a".repeat(189))
        );
    }

    #[test]
    fn a_source_that_is_no_slug_is_cut_by_characters() {
        // Never stored (the slug CHECK refuses it), but the function is
        // total: a cut inside a character must not leave the text whole.
        let source = "é".repeat(200);
        let copy = clone_slug(&source, &BTreeSet::new());
        assert_eq!(copy, format!("{}-1", "é".repeat(189)));
        assert_eq!(copy.chars().count(), SLUG_MAX_CHARS);
    }

    /// Stored slugs: typed ones of any form the CHECK takes, made ones, and
    /// ones around the length limit.
    fn stored_slug() -> impl Strategy<Value = String> {
        prop_oneof![
            "[a-z0-9-]{1,12}",
            "[a-z0-9]{1,8}(-[a-z0-9]{1,8}){0,3}(-[1-9][0-9]?)?",
            "[a-z-]{185,191}",
        ]
    }

    /// The slugs of other pages beside a source: copies of it, numbered
    /// from 1, and other slugs, some of which start like it. The strategy
    /// keeps no borrow of `source` (`use<>`), so the caller may move it.
    fn others(source: &str) -> impl Strategy<Value = BTreeSet<String>> + use<> {
        let base = cut(source, SLUG_MAX_CHARS).to_owned();
        (
            proptest::collection::btree_set(1_usize..30, 0..20),
            proptest::collection::btree_set("[a-z0-9-]{1,12}", 0..6),
        )
            .prop_map(move |(numbers, mut other)| {
                for n in numbers {
                    let suffix = format!("-{n}");
                    other.insert(format!(
                        "{}{suffix}",
                        cut(&base, SLUG_MAX_CHARS - suffix.len())
                    ));
                }
                other
            })
    }

    /// The slug and the taken slugs of a page to copy.
    fn copied_page() -> impl Strategy<Value = (String, BTreeSet<String>)> {
        stored_slug().prop_flat_map(|source| {
            others(&source).prop_map(move |mut taken| {
                taken.insert(source.clone());
                (source.clone(), taken)
            })
        })
    }

    /// Any text as a copy's source, which no stored slug is: short text of
    /// any characters, and text of characters of any width around and past
    /// the length limit, which `any::<String>()` seldom reaches, so that a cut
    /// that counted bytes would leave some of it whole and too long.
    fn any_text() -> impl Strategy<Value = String> {
        prop_oneof![any::<String>(), "\\PC{185,260}"]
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
        fn a_copy_never_takes_a_used_slug_and_fits_the_schema((source, taken) in copied_page()) {
            // ADR 0018 §2.4 and its Follow-up work: "clone never returns a
            // taken slug".
            let copy = clone_slug(&source, &taken);
            prop_assert!(!taken.contains(&copy), "{copy:?} was taken");
            prop_assert!(is_slug(&copy), "{copy:?}");
            prop_assert!(copy.len() <= SLUG_MAX_CHARS, "{copy:?}");
        }

        #[test]
        fn a_copy_is_a_start_of_its_source_and_the_smallest_free_number((source, taken) in copied_page()) {
            let copy = clone_slug(&source, &taken);
            let (base, number) = copy.rsplit_once('-').expect("a number");
            let n: usize = number.parse().expect("a number");
            prop_assert!(n >= 1);
            prop_assert!(source.starts_with(base), "{base:?} of {source:?}");
            prop_assert!(!base.ends_with('-'), "{base:?}");
            // Every smaller number was taken, for the start it would have had.
            for smaller in 1..n {
                let suffix = format!("-{smaller}");
                let candidate = format!("{}{suffix}", cut(&source, SLUG_MAX_CHARS - suffix.len()));
                prop_assert!(taken.contains(&candidate), "{candidate:?} was free");
            }
        }

        #[test]
        fn copies_one_after_the_other_all_differ((source, mut taken) in copied_page(), copies in 1_usize..13) {
            for _ in 0..copies {
                let copy = clone_slug(&source, &taken);
                prop_assert!(taken.insert(copy.clone()), "{copy:?} was taken");
            }
        }

        #[test]
        fn a_copy_of_any_text_has_at_most_the_slug_limit(source in any_text(), taken in proptest::collection::btree_set(any::<String>(), 0..4)) {
            let copy = clone_slug(&source, &taken);
            prop_assert!(copy.chars().count() <= SLUG_MAX_CHARS, "{copy:?}");
            prop_assert!(!taken.contains(&copy));
        }

        #[test]
        fn a_generated_slug_gives_itself(title in title()) {
            let slug = generate(&title, &BTreeSet::new());
            prop_assert_eq!(generate(&slug, &BTreeSet::new()), slug);
        }
    }
}
