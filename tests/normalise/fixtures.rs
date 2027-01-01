//! The runner of the normaliser's before-and-after fixtures in
//! `tests/fixtures/normalise/` (data-migration.md §12: "each of N0-N9 and
//! N5b with a before and after fixture").
//!
//! Each fixture is a pair of files: `<name>.html`, a legacy body, and
//! `<name>.out.html`, what the normaliser must write for it. Both are read
//! as bytes, so a trailing newline is part of the fixture. The name starts
//! with the step it shows (`n0-`, `n1-`, `n2-`, `n3-`, `n4-`, `n5-`, `n5b-`,
//! `n6-`, `n7-`, `n8-`, `n9-`) or with `alt-` for the images without alt text. Every
//! pair is normalised as the importer normalises the body of post 91
//! ([`settle`]), so that an `n4-` pair can turn inline images into files. For
//! every pair the runner checks:
//!
//! - the output equals the expected file, byte for byte;
//! - the expected file is the normaliser's fixed point: normalising it
//!   again returns it with no rule hit, no unplanned removal and the same
//!   observations (P4);
//! - the step the name gives fired: an `n1-` fixture records an N1 hit or
//!   an unplanned removal (a wrapper that N1 leaves for review), an `n2-`
//!   fixture an N2 hit, an `n3-` fixture an N3 hit, an `n4-` fixture an N4
//!   hit, an `n5-` fixture an N5 hit, an `n5b-` fixture an N5b hit, an `n6-`
//!   fixture an N6 hit or a dead-host occurrence, an `n7-` fixture an N7
//!   hit or an unplanned removal, an `alt-` fixture an image without alt
//!   text, an `n0-` or `n8-` fixture no hit but N5b's white space, because
//!   parsing and writing are not rule hits, and an `n9-` fixture no hit at
//!   all;
//! - the text a reader reads is unchanged, `text(source) == text(target)`
//!   (data-migration.md §10, V5(c)): the input and the expected file have
//!   the same search text (ADR 0020 §2), which keeps every text node in
//!   document order, separates blocks and collapses white space, so the
//!   whitespace rule of N5b keeps it too. There are two exceptions. The link
//!   of N1 and N2: a wrapper that showed no text, or a bare iframe of another
//!   service, becomes a link whose text is its address
//!   ([`INSERTED_LINK_TEXT`]). And two words that only a picture, a frame or a
//!   control parted, which the search text reads as one: where the import removes
//!   it or moves it out of the line, a space takes its place ([`PARTED_WORDS`]);
//! - N7's unplanned removals are exactly those of the fixtures listed in
//!   [`UNPLANNED`]: a fixture whose removals a later step will plan, or
//!   one whose removals no step plans, so that the import stops on it until
//!   an editor accepts it (`N7-accept`);
//! - N9 holds: the expected file is the sanitiser's fixed point too, which
//!   [`check_fixed_point`] checks with the normaliser's;
//! - the expected file is in the editor's stored form as far as the runner
//!   can see, no text node with a line feed, tab, form feed or carriage
//!   return (editor.md §3.8 leaves none);
//! - the inputs of [`CRLF_INPUTS`] still hold `\r\n`, so that N0's line-end
//!   case stays tested whatever a checkout does to line ends (the
//!   repository's `.gitattributes` also turns conversion off for them).
//!
//! The admin's editor round trip, the third check of N9, reads the same
//! `.out.html` files (ADR 0013 §10, editor.md §13.4), all of them, in
//! `admin/src/rich-text/normaliser-round-trip.test.ts`. The fixtures are
//! invented markup, never production content (CLAUDE.md, public-safety
//! rules).

use std::{collections::BTreeMap, fs, path::PathBuf};

use backend3::domain::{
    image_optimise::{Dimensions, ImageFormat, ImageHeader, PixelBudget, inspect},
    normalise::{
        InlineImageFolder, InlineImages, NormaliseError, NormaliseReport, Normalised, Rule, Step,
        check_fixed_point, normalise, normalise_with_images,
    },
    rich_text::{Sanitizer, html_to_search_text, integrity::ContentEntity},
};

use super::sanitizer;
use crate::support::repository_root;

/// Fixtures whose N7 makes removals that no step plans, with why: the
/// later step that will plan them, or why no step does. Every other
/// fixture must have none.
const UNPLANNED: &[(&str, &str)] = &[
    (
        "n1-oembed-refused-id",
        "no step plans them: the wrapper of a video whose id is not 11 characters, which the \
         editor refuses too, so an editor looks for the video (D132, D326)",
    ),
    (
        "n5-mark-attributes-for-review",
        "no step plans them: the attributes the renamed marks keep (D146), among them a style \
         that reset the bold, which an editor reviews before the import may drop them \
         (N7-accept)",
    ),
    (
        "n5b-attributes-for-review",
        "no step plans them: the attributes of a heading that is split and of a list, a caption \
         and a table that show nothing, and a column whose width no cell can take, which an \
         editor reviews before the import may drop them (D146, D168, N7-accept)",
    ),
    (
        "n5b-image-sizing-dropped",
        "no step plans them: the border and the percentage width that N5b leaves after the \
         canonical declarations, which an editor reviews before the import may drop them \
         (D168, N7-accept)",
    ),
    (
        "n5b-image-width-over-bound",
        "no step plans it: the width over the 2000 px bound that N5b keeps, which stops the \
         import until a policy change raises the bound or an N7-accept entry lets it go \
         (editor.md §16 item 5, reading (e))",
    ),
    (
        "n7-iframe-scrolling-dropped",
        "no step plans them: the iframe itself, whose video id content-v1 refuses; N1 and N2 take \
         the attribute off every embed that stays",
    ),
    (
        "n7-iframe-style-dropped",
        "no step plans them: the iframe itself, as for `n7-iframe-scrolling-dropped`",
    ),
    (
        "n7-iframe-tabindex-dropped",
        "no step plans them: the iframe itself, as for `n7-iframe-scrolling-dropped`",
    ),
    (
        "n7-unplanned-removals",
        "no step plans them: Word's wrapper, classes, margin and font, which an editor reviews \
         before the import may drop them (N7-accept)",
    ),
    (
        "n7-words-beside-what-goes",
        "no step plans them: the controls and the picture that stand between two words, which an \
         editor reviews before the import may drop them (N7-accept); the words stay two",
    ),
    (
        "n7-words-beside-refused-media",
        "no step plans them: the pictures and the frames that content-v1 refuses and the controls \
         that N7 unwraps, as for `n7-words-beside-what-goes`",
    ),
];

/// The fixtures in which N1 or N2 inserted an address as the text of its
/// link, because the wrapper or the iframe showed none, with each inserted
/// text: V5(c)'s one exception (data-migration.md §10).
const INSERTED_LINK_TEXT: &[(&str, &[&str])] = &[
    (
        "n1-oembed-iframe-of-other-host",
        &[" https://video.example.org/v/42?a=1&b=2"],
    ),
    (
        "n2-iframe-of-other-host",
        &[
            " https://terkep.example.org/embed?hely=Próba&zoom=15",
            " https://video.example.org/player/42",
        ],
    ),
    (
        "n2-link-beside-what-goes",
        &[
            " https://terkep.example.org/embed?hely=1",
            " https://video.example.org/player/42",
            " https://video.example.org/player/43",
        ],
    ),
];

/// The fixtures in which a picture, a frame or a control with nothing in it
/// parted two words, with the words as the output has them: the search text of
/// the input has none there (data-migration.md §7.4, "The words around a removed
/// element"; research: DECISIONS R96 (D455) for what goes, R98 (D461) for what
/// N5b moves).
const PARTED_WORDS: &[(&str, &[&str])] = &[
    (
        "n5b-words-beside-moved-media",
        &[
            "Drótváz papírtörtés",
            "Szárad festés",
            "Kiselnök zsűrizik",
            "Agyag máz",
            "legszebb munkák",
            "szakkör oldalán",
            // Here the image splits the paragraph, and no space is written.
            "Kész váza",
        ],
    ),
    (
        "n7-words-beside-refused-media",
        &[
            "alma körte",
            "szilva barack",
            "egy kettő három",
            "Május 2.",
            "só bors.",
            "név címke",
            "kész 50% eddig",
        ],
    ),
];

/// Inputs that hold `\r\n` on purpose, for N0.
const CRLF_INPUTS: &[&str] = &["n0-upper-case-markup", "n3-center-around-embed"];

/// The name prefixes a fixture may start with.
const PREFIXES: &[&str] = &[
    "n0-", "n1-", "n2-", "n3-", "n4-", "n5-", "n5b-", "n6-", "n7-", "n8-", "n9-", "alt-",
];

/// The directory of the fixtures.
fn fixtures_dir() -> PathBuf {
    repository_root().join("tests/fixtures/normalise")
}

/// Every fixture as `name -> (input, expected output)`. A missing half of a
/// pair is an error, so a fixture cannot silently stop being checked.
pub(super) fn fixtures() -> BTreeMap<String, (String, String)> {
    let dir = fixtures_dir();
    let mut inputs = BTreeMap::new();
    let mut outputs = BTreeMap::new();
    for entry in fs::read_dir(&dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display())) {
        let path = entry.expect("a directory entry").path();
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a UTF-8 file name")
            .to_owned();
        let read = || {
            fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        };
        if let Some(name) = file.strip_suffix(".out.html") {
            outputs.insert(name.to_owned(), read());
        } else if let Some(name) = file.strip_suffix(".html") {
            inputs.insert(name.to_owned(), read());
        } else {
            assert_eq!(
                file, "README.md",
                "only fixture pairs and the README belong here"
            );
        }
    }
    for name in outputs.keys() {
        assert!(
            inputs.contains_key(name),
            "{name}.out.html has no {name}.html"
        );
    }
    inputs
        .into_iter()
        .map(|(name, input)| {
            let output = outputs
                .remove(&name)
                .unwrap_or_else(|| panic!("{name}.html has no {name}.out.html"));
            (name, (input, output))
        })
        .collect()
}

/// Normalises `body` as the importer does for post 91: its inline images
/// become files of that post (N4).
fn settle(body: &str, sanitizer: &Sanitizer) -> Result<Normalised, NormaliseError> {
    let folder = InlineImageFolder::new(ContentEntity::Posts, 91);
    normalise_with_images(body, sanitizer, InlineImages::PlannedIn(folder))
}

/// The text nodes of `html` that hold a line feed, tab, form feed or
/// carriage return, which the editor's whitespace rule never leaves in a
/// stored body (editor.md §3.8).
fn text_with_line_breaks(html: &str) -> Vec<String> {
    scraper::Html::parse_fragment(html)
        .root_element()
        .descendants()
        .filter_map(|node| node.value().as_text().map(|text| text.to_string()))
        .filter(|text| text.contains(['\n', '\t', '\u{c}', '\r']))
        .collect()
}

/// Fails when a reader of `expected` reads another text than one of
/// `input`, but for the addresses that N1 and N2 insert
/// ([`INSERTED_LINK_TEXT`]) and the words that a box parted
/// ([`PARTED_WORDS`]; V5(c)).
fn assert_text_kept(name: &str, input: &str, expected: &str) {
    let listed = |list: &[(&str, &'static [&'static str])]| {
        list.iter()
            .find_map(|(listed, texts)| (*listed == name).then_some(*texts))
            .unwrap_or_default()
    };
    let without_addresses = listed(INSERTED_LINK_TEXT)
        .iter()
        .fold(html_to_search_text(expected), |text, address| {
            text.replacen(address, "", 1)
        });
    let text = listed(PARTED_WORDS)
        .iter()
        .fold(without_addresses, |text, words| {
            assert!(
                text.contains(words),
                "{name}: {words:?} are not in the output"
            );
            text.replacen(words, &words.replace(' ', ""), 1)
        });
    assert_eq!(
        text,
        html_to_search_text(input),
        "{name}: the text a reader reads changed (V5(c))"
    );
}

/// Fails unless `report` shows the step that the fixture's name starts with
/// (see the module documentation).
fn assert_step_is_seen(name: &str, report: &NormaliseReport) {
    let hits = |step| {
        report
            .hits()
            .filter(|(rule, _)| rule.step() == step)
            .count()
    };
    match name.split('-').next() {
        Some("n0" | "n8") => assert!(
            report
                .hits()
                .all(|(rule, _)| rule == Rule::WhiteSpaceCollapsed),
            "{name}: {report:?}"
        ),
        Some("n9") => {
            assert!(!report.has_hits(), "{name}: {report:?}");
        }
        Some("n1") => assert!(
            hits(Step::N1) > 0 || report.has_unplanned_removals(),
            "{name}: N1 neither changed nor left anything"
        ),
        Some("n2") => assert!(hits(Step::N2) > 0, "{name}: no N2 hit"),
        Some("n3") => assert!(hits(Step::N3) > 0, "{name}: no N3 hit"),
        Some("n4") => assert!(hits(Step::N4) > 0, "{name}: no N4 hit"),
        Some("n5") => assert!(hits(Step::N5) > 0, "{name}: no N5 hit"),
        Some("n5b") => assert!(hits(Step::N5b) > 0, "{name}: no N5b hit"),
        Some("n6") => assert!(
            hits(Step::N6) > 0 || !report.dead_host_kept().is_empty(),
            "{name}: N6 neither rewrote nor reported anything"
        ),
        Some("n7") => assert!(
            hits(Step::N7) > 0 || report.has_unplanned_removals(),
            "{name}: N7 neither changed nor reported anything"
        ),
        Some("alt") => assert!(
            !report.images_without_alt().is_empty(),
            "{name}: no image without alt text"
        ),
        _ => panic!("{name}: the name starts with no step"),
    }
}

#[test]
fn every_fixture_comes_out_as_expected_and_stays_there() {
    let fixtures = fixtures();
    assert!(
        fixtures.len() >= 20,
        "the seed fixtures are missing: {}",
        fixtures.len()
    );
    let sanitizer = sanitizer();
    for (name, (input, expected)) in &fixtures {
        let once =
            settle(input, &sanitizer).unwrap_or_else(|error| panic!("{name}: refused: {error}"));
        assert_eq!(&once.html, expected, "{name}: the output changed");
        let again = normalise(expected, &sanitizer)
            .unwrap_or_else(|error| panic!("{name}: the expected output was refused: {error}"));
        assert_eq!(&again.html, expected, "{name}: not a fixed point");
        assert!(
            !again.report.has_hits() && !again.report.has_unplanned_removals(),
            "{name}: the expected output still hits {:?}",
            again.report
        );
        assert_eq!(
            again.report.dead_host_kept(),
            once.report.dead_host_kept(),
            "{name}"
        );
        assert_eq!(
            again.report.images_without_alt(),
            once.report.images_without_alt(),
            "{name}"
        );
        assert_eq!(
            again.report.wide_images(),
            [],
            "{name}: N7 dropped every width over the bound"
        );
        assert_eq!(again.inline_images, [], "{name}: `normalise` plans no file");
        assert_eq!(
            once.inline_images.is_empty(),
            !name.starts_with("n4-"),
            "{name}: only an N4 fixture has inline images"
        );

        assert_step_is_seen(name, &once.report);
        assert_text_kept(name, input, expected);

        match UNPLANNED.iter().find(|(listed, _)| listed == name) {
            None => assert!(
                !once.report.has_unplanned_removals(),
                "{name}: N7 removes what no step planned: {:?}; plan it in its step, or list \
                 the fixture in UNPLANNED with why",
                once.report.unplanned_removals().collect::<Vec<_>>()
            ),
            Some((_, why)) => assert!(
                once.report.has_unplanned_removals(),
                "{name} is listed as unplanned ({why}), but N7 removed nothing unplanned"
            ),
        }

        assert_eq!(
            check_fixed_point(expected, &sanitizer),
            Ok(()),
            "{name}: N9 fails"
        );

        assert_eq!(
            text_with_line_breaks(expected),
            Vec::<String>::new(),
            "{name}: the editor would strip these"
        );
    }
}

#[test]
fn each_inline_mark_fixture_counts_its_elements_under_its_rule() {
    // One hit per legacy element, under its own rule, and nothing else:
    // the run report's N5 counts are the element counts of data-migration.md
    // §7.1 ("1 `span.marker`, 1 `big`, 1 `ins`, 23 `span[dir]`"). Every hit
    // of the body is listed, N7's planned changes too (the table's `border`
    // and `cellpadding`, and the locked styles of the table and its
    // `tbody`), so that nothing is counted unseen.
    let fixtures = fixtures();
    let sanitizer = sanitizer();
    let expected: &[(&str, &[(Rule, usize)])] = &[
        ("n5-b-to-strong", &[(Rule::BToStrong, 2)]),
        ("n5-i-to-em", &[(Rule::IToEm, 1)]),
        ("n5-ins-to-u", &[(Rule::InsToU, 1)]),
        ("n5-strike-to-s", &[(Rule::StrikeToS, 1)]),
        ("n5-del-to-s", &[(Rule::DelToS, 1)]),
        ("n5-big-unwrapped", &[(Rule::BigUnwrapped, 1)]),
        ("n5-span-marker", &[(Rule::MarkerHighlighted, 1)]),
        ("n5-span-dir-unwrapped", &[(Rule::SpanDirUnwrapped, 2)]),
        (
            "n5-span-dir-style-dropped",
            &[(Rule::SpanDirStyleDropped, 1)],
        ),
        (
            "n5-span-marker-with-dir",
            &[(Rule::MarkerHighlighted, 1), (Rule::SpanDirRemoved, 1)],
        ),
        (
            "n5-marks-in-a-table",
            &[
                (Rule::BigUnwrapped, 1),
                (Rule::MarkerHighlighted, 1),
                (Rule::LockedMarkupAdded, 2),
                (Rule::TableBorderDropped, 1),
                (Rule::TableCellpaddingDropped, 1),
            ],
        ),
        (
            "n5-mark-attributes-for-review",
            &[(Rule::BToStrong, 1), (Rule::IToEm, 1), (Rule::StrikeToS, 1)],
        ),
    ];
    for (name, hits) in expected {
        let (input, _) = &fixtures[*name];
        let report = normalise(input, &sanitizer)
            .expect("a fixture settles")
            .report;
        assert_eq!(report.hits().collect::<Vec<_>>(), *hits, "{name}");
    }
    // The renamed marks keep their attributes for N7 (D146), which removes
    // them as nothing planned: each is listed for the editors' review.
    let unplanned: Vec<_> = normalise(&fixtures["n5-mark-attributes-for-review"].0, &sanitizer)
        .expect("a fixture settles")
        .report
        .unplanned_removals()
        .map(|(removal, count)| (removal.to_string(), count))
        .collect();
    assert_eq!(
        unplanned,
        [
            ("attribute_not_allowed em[class]".to_owned(), 1),
            ("attribute_not_allowed s[title]".to_owned(), 1),
            ("attribute_not_allowed strong[id]".to_owned(), 1),
            ("attribute_not_allowed strong[style]".to_owned(), 1),
        ]
    );
    // Every other `n5-` fixture shows N5's block rules, and no inline one.
    let inline = [
        Rule::BToStrong,
        Rule::IToEm,
        Rule::InsToU,
        Rule::StrikeToS,
        Rule::DelToS,
        Rule::BigUnwrapped,
        Rule::MarkerHighlighted,
        Rule::SpanDirUnwrapped,
        Rule::SpanDirStyleDropped,
        Rule::SpanDirRemoved,
    ];
    let listed: Vec<_> = expected.iter().map(|(name, _)| *name).collect();
    for (name, (input, _)) in &fixtures {
        if !name.starts_with("n5-") || listed.contains(&name.as_str()) {
            continue;
        }
        let report = normalise(input, &sanitizer)
            .expect("a fixture settles")
            .report;
        assert!(
            report.hits().all(|(rule, _)| !inline.contains(&rule)),
            "{name}: an inline-mark fixture; list its hits in this test"
        );
    }
    // And every inline rule has a fixture that shows it.
    for rule in inline {
        assert!(
            expected
                .iter()
                .any(|(_, hits)| hits.iter().any(|(hit, _)| *hit == rule)),
            "{rule:?} has no fixture"
        );
    }
}

#[test]
fn the_production_shapes_report_what_the_sign_off_sheet_lists() {
    use backend3::domain::normalise::AltState::{Blank, Missing};

    let fixtures = fixtures();
    let sanitizer = sanitizer();
    let report = |name: &str| {
        settle(&fixtures[name].0, &sanitizer)
            .expect("a fixture settles")
            .report
    };
    let links = report("n6-dead-host-links");
    assert_eq!(links.count(Rule::DeadHostLinkRewritten), 2);
    assert_eq!(links.dead_host_kept(), []);
    let kept = report("n6-dead-host-kept");
    assert_eq!(kept.count(Rule::DeadHostLinkRewritten), 0);
    assert_eq!(kept.dead_host_kept().len(), 2, "the href and the text");
    let alts: Vec<_> = report("alt-missing-and-blank")
        .images_without_alt()
        .iter()
        .map(|image| (image.position, image.alt))
        .collect();
    assert_eq!(alts, [(1, Missing), (2, Blank), (3, Blank)]);
    let embed = report("n3-center-around-embed");
    assert_eq!(
        embed.hits().collect::<Vec<_>>(),
        [
            (Rule::YoutubeIframeShaped, 1),
            (Rule::CenterUnwrapped, 1),
            (Rule::EmbedWrapped, 1),
            (Rule::BlockWhiteSpaceRemoved, 2)
        ]
    );
    let n3 = |name: &str| {
        let report = report(name);
        [
            Rule::CenterBlockAligned,
            Rule::CenterRunWrapped,
            Rule::CenterAlignmentDropped,
            Rule::CenterAlignmentUnclear,
        ]
        .map(|rule| report.count(rule))
    };
    assert_eq!(n3("n3-center-alignment-dropped"), [0, 0, 1, 0]);
    assert_eq!(n3("n3-center-parts-words"), [0, 0, 1, 0]);
    assert_eq!(n3("n3-center-unclear-alignment"), [1, 0, 0, 1]);
    assert_eq!(n3("n3-center-around-list-and-quote"), [0, 3, 0, 0]);
    assert_eq!(n3("n3-center-around-table"), [3, 0, 0, 0]);
    assert_eq!(n3("n3-center-in-cell"), [1, 0, 0, 0]);
    let step = |name: &str, wanted| {
        report(name)
            .hits()
            .filter(|(rule, _)| rule.step() == wanted)
            .collect::<Vec<_>>()
    };
    let n5 = |name: &str| step(name, Step::N5);
    assert_eq!(
        n5("n5-paragraph-align"),
        [
            (Rule::ParagraphAlignMapped, 3),
            (Rule::ParagraphAlignDropped, 2)
        ],
        "the attribute that a style overrides and the one that maps to nothing are dropped"
    );
    assert_eq!(
        n5("n5-paragraph-align-in-center"),
        [(Rule::ParagraphAlignMapped, 1)]
    );
    assert_eq!(n5("n5-table-align"), [(Rule::TableAlignDropped, 2)]);
    assert_eq!(n5("n5-minor-headings"), [(Rule::HeadingToH4, 2)]);
    assert_eq!(n5("n5-italic-heading"), [(Rule::ItalicHeadingToEm, 2)]);
    assert_eq!(n5("n5-paragraph-lang"), [(Rule::ParagraphLangStripped, 2)]);
    // The image over the 2000 px bound is listed for the policy change of
    // editor.md §16 item 5, and the image without alt for the editors.
    let wide: Vec<_> = report("n5b-image-width-over-bound")
        .wide_images()
        .iter()
        .map(|image| (image.position, image.width.to_string()))
        .collect();
    assert_eq!(wide, [(1, "2400".to_owned())]);
    let alts: Vec<_> = report("n5b-image-without-alt")
        .images_without_alt()
        .iter()
        .map(|image| (image.position, image.alt))
        .collect();
    assert_eq!(alts, [(1, Missing)]);
    for name in fixtures
        .keys()
        .filter(|name| *name != "n5b-image-width-over-bound")
    {
        assert_eq!(report(name.as_str()).wide_images(), [], "{name}");
    }
}

/// A fixture's name and the exact rule hits of its input.
type Hits<'a> = (&'a str, &'a [(Rule, usize)]);

/// The `n5b-` pairs of the embeds with their hits: N2's for the iframe, and
/// one of N5b per embed and rule.
const PLACED_EMBEDS: &[Hits<'_>] = &[
    (
        "n5b-embed-in-text",
        &[
            (Rule::YoutubeIframeShaped, 1),
            (Rule::EmbedParagraphSplit, 1),
        ],
    ),
    (
        "n5b-embed-in-cell-list-and-quote",
        &[
            (Rule::YoutubeIframeShaped, 2),
            (Rule::PadletIframeShaped, 1),
            (Rule::EmbedMovedBeforeBlock, 3),
        ],
    ),
    (
        "n5b-embed-in-heading-and-link",
        &[
            (Rule::YoutubeIframeShaped, 1),
            (Rule::PadletIframeShaped, 1),
            (Rule::EmbedMovedBeforeBlock, 2),
            (Rule::EmbedLinkDropped, 1),
        ],
    ),
    (
        "n5b-embed-marker-dropped",
        &[
            (Rule::YoutubeIframeShaped, 1),
            (Rule::EmbedMovedBeforeBlock, 1),
            (Rule::EmbedMarkerDropped, 1),
        ],
    ),
    (
        "n5b-embed-beside-image",
        &[
            (Rule::YoutubeIframeShaped, 1),
            (Rule::CenterUnwrapped, 1),
            (Rule::CenterRunWrapped, 1),
            (Rule::ImageWrapped, 1),
            (Rule::ImageHeightAuto, 1),
            (Rule::ImageShaped, 1),
            (Rule::EmbedWrapped, 1),
        ],
    ),
];

/// The `n5b-` pairs of the tables and the structure with their hits: N5b's
/// one for each thing that a rule changed (`Rule`'s documentation says what
/// one hit of each stands for), and what N3, N5 and N7 do to the same body.
const SHAPED_STRUCTURE: &[Hits<'_>] = &[
    (
        "n5b-table-width",
        &[
            (Rule::TableAlignDropped, 1),
            (Rule::TableWidthDropped, 2),
            (Rule::BlockWhiteSpaceRemoved, 12),
            (Rule::BorderSideToNone, 4),
            (Rule::StyleRespelled, 2),
            (Rule::LockedMarkupAdded, 4),
            (Rule::TableBorderDropped, 1),
            (Rule::TableCellspacingDropped, 1),
            (Rule::TableCellpaddingDropped, 1),
        ],
    ),
    (
        "n5b-table-ragged",
        &[
            (Rule::TableSpanCorrected, 3),
            (Rule::TableCellAdded, 7),
            (Rule::LockedMarkupAdded, 4),
        ],
    ),
    (
        "n5b-table-sections",
        &[
            (Rule::TableSectionsMerged, 3),
            (Rule::TableSpanCorrected, 1),
            (Rule::LockedMarkupAdded, 2),
        ],
    ),
    (
        "n5b-table-caption",
        &[
            (Rule::TableCaptionMoved, 3),
            (Rule::TextBlockSplit, 1),
            (Rule::BlockWhiteSpaceRemoved, 1),
            (Rule::LockedMarkupAdded, 6),
        ],
    ),
    (
        "n5b-table-columns",
        &[
            (Rule::TableSectionsMerged, 1),
            (Rule::TableColumnWidthMoved, 1),
            (Rule::TableColumnsDropped, 1),
            (Rule::StyleRespelled, 2),
            (Rule::LockedMarkupAdded, 2),
        ],
    ),
    (
        "n5b-table-cell-attributes",
        &[
            (Rule::TableRowHeightMoved, 2),
            (Rule::CellAttributeMapped, 7),
            (Rule::CellAttributeDropped, 1),
            (Rule::NamedColourToHex, 1),
            (Rule::LengthToPx, 1),
            (Rule::StyleRespelled, 2),
            (Rule::LockedMarkupAdded, 2),
        ],
    ),
    ("n5b-table-empty", &[(Rule::TableEmptyRemoved, 2)]),
    (
        "n5b-cell-content",
        &[
            (Rule::TableWidthDropped, 1),
            (Rule::LooseContentWrapped, 1),
            (Rule::ParagraphTightened, 6),
            (Rule::CellAlignmentMoved, 1),
            (Rule::StyleRespelled, 2),
            (Rule::LockedMarkupAdded, 4),
        ],
    ),
    (
        "n5b-lists",
        &[
            (Rule::ListContentMoved, 2),
            (Rule::ListEmptyRemoved, 1),
            (Rule::ListItemWrapped, 1),
            (Rule::ParagraphTightened, 1),
            (Rule::ListItemParagraphAdded, 2),
            (Rule::BlockWhiteSpaceRemoved, 1),
        ],
    ),
    (
        "n5b-paragraphs-tightened",
        &[(Rule::ParagraphTightened, 2), (Rule::StyleRespelled, 1)],
    ),
    (
        "n5b-loose-content",
        &[
            (Rule::LooseContentWrapped, 3),
            (Rule::BlockWhiteSpaceRemoved, 1),
            (Rule::WhiteSpaceCollapsed, 1),
        ],
    ),
    ("n5b-white-space", &[(Rule::WhiteSpaceCollapsed, 2)]),
    (
        "n5b-empty-links",
        &[
            (Rule::WhiteSpaceCollapsed, 1),
            (Rule::EmptyMarkDropped, 3),
            (Rule::EmptyLinkDropped, 2),
            (Rule::LockedMarkupAdded, 1),
        ],
    ),
    (
        "n5b-marks-nested",
        &[
            (Rule::NestedMarkUnwrapped, 3),
            (Rule::BareSpanUnwrapped, 1),
            (Rule::StyleRespelled, 1),
        ],
    ),
    (
        "n5b-marks-order",
        &[
            (Rule::ItalicHeadingToEm, 1),
            (Rule::MarkReordered, 3),
            (Rule::LockedMarkupAdded, 1),
        ],
    ),
    (
        "n5b-marks-joined",
        &[(Rule::MarksJoined, 2), (Rule::LockedMarkupAdded, 1)],
    ),
    (
        "n5b-mark-around-blocks",
        &[
            (Rule::MarkAroundBlockMoved, 2),
            (Rule::NestedMarkUnwrapped, 1),
            (Rule::LockedMarkupAdded, 4),
        ],
    ),
    ("n5b-heading-with-blocks", &[(Rule::TextBlockSplit, 1)]),
    (
        "n5b-attributes-for-review",
        &[
            (Rule::TableCaptionMoved, 1),
            (Rule::TableEmptyRemoved, 1),
            (Rule::TextBlockSplit, 1),
            (Rule::ListEmptyRemoved, 1),
            (Rule::BlockWhiteSpaceRemoved, 1),
            (Rule::LockedMarkupAdded, 2),
        ],
    ),
];

/// Fails unless each fixture of `expected` has exactly the hits given with
/// it, every fixture named after one of `steps` is in `expected`, and every
/// rule of `steps` has a fixture there.
fn assert_hits_of_steps(expected: &[Hits<'_>], steps: &[Step]) {
    let fixtures = fixtures();
    let sanitizer = sanitizer();
    for (name, hits) in expected {
        assert_eq!(all_hits(&fixtures, &sanitizer, name), *hits, "{name}");
    }
    for step in steps {
        let prefix = format!("{}-", step.as_str().to_lowercase());
        for name in fixtures.keys().filter(|name| name.starts_with(&prefix)) {
            assert!(
                expected.iter().any(|(listed, _)| listed == name),
                "{name}: list its hits in this test"
            );
        }
    }
    for rule in Rule::ALL
        .into_iter()
        .filter(|rule| steps.contains(&rule.step()))
    {
        assert!(
            expected
                .iter()
                .any(|(_, hits)| hits.iter().any(|(hit, _)| *hit == rule)),
            "{rule:?} has no fixture"
        );
    }
}

#[test]
fn each_n5b_fixture_counts_its_rules() {
    // The exact hits of each `n5b-` pair. The images' are one per image and
    // rule, so the run report's N5b counts are image counts
    // (data-migration.md §7.1, "7 floated images", "about 11 images inside
    // headings, inline formatting or links"), and a table that loses its
    // width counts once ("82 table widths").
    let sized = [(Rule::ImageHeightAuto, 1), (Rule::ImageShaped, 1)];
    let moved = |count| {
        [
            (Rule::ImageMovedBeforeBlock, count),
            (Rule::ImageHeightAuto, count),
            (Rule::ImageShaped, count),
        ]
    };
    let images: &[Hits<'_>] = &[
        ("n5b-image-legacy-size", &sized),
        ("n5b-image-wide", &sized),
        ("n5b-image-without-alt", &sized),
        ("n5b-image-width-over-bound", &sized),
        (
            "n5b-image-float-style",
            &[
                (Rule::ImageParagraphSplit, 1),
                (Rule::ImageFloatRemoved, 1),
                (Rule::ImageHeightAuto, 1),
                (Rule::ImageShaped, 1),
            ],
        ),
        (
            "n5b-image-float-class",
            &[
                (Rule::ImageFloatRemoved, 2),
                (Rule::ImageHeightAuto, 1),
                (Rule::ImageShaped, 2),
            ],
        ),
        (
            "n5b-image-in-text",
            &[
                (Rule::ImageParagraphSplit, 1),
                (Rule::ImageHeightAuto, 1),
                (Rule::ImageShaped, 1),
            ],
        ),
        ("n5b-image-in-heading", &moved(1)),
        ("n5b-image-in-inline-formatting", &moved(2)),
        ("n5b-image-in-list-item", &moved(2)),
        ("n5b-image-in-cell", &moved(2)),
        ("n5b-image-in-quote", &moved(1)),
        // Seven images and two embeds move, and one image splits its paragraph.
        // The space that each move may leave counts under no rule.
        (
            "n5b-words-beside-moved-media",
            &[
                (Rule::YoutubeIframeShaped, 1),
                (Rule::PadletIframeShaped, 1),
                (Rule::ImageParagraphSplit, 1),
                (Rule::ImageMovedBeforeBlock, 7),
                (Rule::ImageLinkDropped, 1),
                (Rule::ImageHeightAuto, 8),
                (Rule::ImageShaped, 8),
                (Rule::EmbedMovedBeforeBlock, 2),
                (Rule::LockedMarkupAdded, 1),
            ],
        ),
        (
            "n5b-image-in-link",
            &[
                (Rule::ImageMovedBeforeBlock, 2),
                (Rule::ImageLinkDropped, 2),
                (Rule::ImageHeightAuto, 2),
                (Rule::ImageShaped, 2),
            ],
        ),
        (
            "n5b-image-centred",
            &[
                (Rule::CenterUnwrapped, 1),
                (Rule::CenterRunWrapped, 1),
                (Rule::ImageWrapped, 1),
                (Rule::ImageHeightAuto, 1),
                (Rule::ImageShaped, 1),
            ],
        ),
        (
            "n5b-image-bare",
            &[(Rule::ImageWrapped, 1), (Rule::ImageShaped, 1)],
        ),
        // N7 reviews the first image's border (D168); N5b counts the second's.
        (
            "n5b-image-sizing-dropped",
            &[
                (Rule::ImageHeightAuto, 2),
                (Rule::ImageShaped, 2),
                (Rule::ImageSizingDropped, 1),
            ],
        ),
    ];
    assert_hits_of_steps(
        &[images, PLACED_EMBEDS, SHAPED_STRUCTURE].concat(),
        &[Step::N5b],
    );
}

#[test]
fn each_inline_image_fixture_counts_its_rules_and_plans_its_files() {
    // The exact hits of each `n4-` pair, N5b's among them: it places the
    // written image like any other.
    let expected: &[Hits<'_>] = &[
        (
            "n4-inline-images-to-files",
            &[
                (Rule::InlineImageExtracted, 2),
                (Rule::ImageParagraphSplit, 1),
                (Rule::ImageHeightAuto, 1),
                (Rule::ImageShaped, 2),
            ],
        ),
        (
            "n4-inline-pixel-removed",
            &[
                (Rule::InlineImageExtracted, 1),
                (Rule::InlinePixelRemoved, 2),
                (Rule::ImageShaped, 1),
            ],
        ),
    ];
    assert_hits_of_steps(expected, &[Step::N4]);

    // The files that the bodies name: each once, in document order, with a
    // number for the written images only and the bytes of a whole picture.
    let fixtures = fixtures();
    let files: &[(&str, &[(u32, u32)])] = &[
        ("n4-inline-images-to-files", &[(2, 2), (3, 1)]),
        ("n4-inline-pixel-removed", &[(2, 2)]),
    ];
    for (name, sizes) in files {
        let (input, output) = &fixtures[*name];
        let planned = settle(input, &sanitizer())
            .expect("a fixture settles")
            .inline_images;
        assert_eq!(planned.len(), sizes.len(), "{name}");
        for (number, (image, (width, height))) in (1..).zip(planned.iter().zip(*sizes)) {
            assert_eq!(
                image.path,
                format!("uploads/posts/91/inline-{number}.png"),
                "{name}"
            );
            assert_eq!(
                output
                    .matches(&format!(r#"src="/storage/{}""#, image.path))
                    .count(),
                1,
                "{name}: {output}"
            );
            let size = Dimensions::new(*width, *height).expect("a size");
            assert_eq!(image.dimensions, size, "{name}");
            assert_eq!(
                inspect(&image.bytes, PixelBudget::DEFAULT),
                Ok(ImageHeader {
                    format: ImageFormat::Png,
                    dimensions: size,
                }),
                "{name}"
            );
        }
    }
}

#[test]
fn each_embed_fixture_counts_its_rules() {
    // The exact hits of each `n1-` and `n2-` pair: one per wrapper or
    // iframe, so the run report's counts are those of data-migration.md §7.1
    // ("8 wrappers", "13 posts").
    let wrapped = |rule, count| [(rule, count), (Rule::EmbedWrapped, count)];
    let linked = [(Rule::OembedToLink, 1), (Rule::LockedMarkupAdded, 1)];
    let expected: &[Hits<'_>] = &[
        ("n1-oembed-youtube", &wrapped(Rule::OembedToYoutube, 1)),
        ("n1-oembed-padlet", &wrapped(Rule::OembedToPadlet, 1)),
        ("n1-oembed-other-service", &linked),
        ("n1-oembed-iframe-of-other-host", &linked),
        // Left as it is: N7's removals are unplanned, which are no hits.
        ("n1-oembed-refused-id", &[]),
        ("n2-youtube-iframe", &wrapped(Rule::YoutubeIframeShaped, 2)),
        (
            "n2-youtube-list-and-title",
            &wrapped(Rule::YoutubeIframeShaped, 2),
        ),
        (
            "n2-youtube-options-dropped",
            &[
                (Rule::YoutubeIframeShaped, 1),
                (Rule::EmbedOptionsDropped, 1),
                (Rule::EmbedWrapped, 1),
            ],
        ),
        ("n2-padlet-iframe", &wrapped(Rule::PadletIframeShaped, 1)),
        (
            "n2-iframe-of-other-host",
            &[(Rule::IframeToLink, 2), (Rule::LockedMarkupAdded, 2)],
        ),
        // The spaces beside the links count under no rule.
        (
            "n2-link-beside-what-goes",
            &[
                (Rule::IframeToLink, 3),
                (Rule::InlinePixelRemoved, 1),
                (Rule::ImageParagraphSplit, 1),
                (Rule::ImageMovedBeforeBlock, 1),
                (Rule::ImageShaped, 2),
                (Rule::ParagraphTightened, 1),
                (Rule::LockedMarkupAdded, 3),
            ],
        ),
    ];
    assert_hits_of_steps(expected, &[Step::N1, Step::N2]);
}

#[test]
fn the_n5b_fixtures_for_review_list_what_n7_removes() {
    // What N7 removes that no step planned, so that the import stops on
    // these rows until an `N7-accept` entry accepts them: what N5b leaves
    // for N7's review (D168), and an image's width over the bound (reading
    // (e)).
    let fixtures = fixtures();
    let sanitizer = sanitizer();
    let unplanned = |name: &str| -> Vec<(String, usize)> {
        normalise(&fixtures[name].0, &sanitizer)
            .expect("a fixture settles")
            .report
            .unplanned_removals()
            .map(|(removal, count)| (removal.to_string(), count))
            .collect()
    };
    assert_eq!(
        unplanned("n5b-image-sizing-dropped"),
        [
            (
                "style_declaration_rejected img[style] border-style".to_owned(),
                1
            ),
            (
                "style_declaration_rejected img[style] border-width".to_owned(),
                1
            ),
            ("style_declaration_rejected img[style] width".to_owned(), 1),
        ]
    );
    assert_eq!(
        unplanned("n5b-image-width-over-bound"),
        [("style_declaration_rejected img[style] width".to_owned(), 1)]
    );
    // Each once: the heading is split into two, and the empty caption, list
    // and table are gone.
    assert_eq!(
        unplanned("n5b-attributes-for-review"),
        [
            "element_unwrapped col",
            "element_unwrapped colgroup",
            "attribute_not_allowed h2[align]",
            "attribute_not_allowed h2[class]",
            "attribute_not_allowed p[id]",
            "attribute_not_allowed table[class]",
            "attribute_not_allowed ul[class]",
        ]
        .map(|removal| (removal.to_owned(), 1))
    );
    // These are the `n5b-` pairs in UNPLANNED.
    let listed: Vec<_> = UNPLANNED
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| name.starts_with("n5b-"))
        .collect();
    assert_eq!(
        listed,
        [
            "n5b-attributes-for-review",
            "n5b-image-sizing-dropped",
            "n5b-image-width-over-bound"
        ]
    );
}

/// The N7 counts of one `n7-` fixture: the planned rule it is named after
/// (`n7-` and the rule's name with `-` for `_`), every N7 count of its body
/// in the order of `Rule`, and what the counts are.
struct N7Fixture {
    /// The rule the fixture is named after.
    rule: Rule,
    /// Every N7 count of its body.
    hits: &'static [(Rule, usize)],
    /// What the counts are, for the failure message.
    why: &'static str,
}

/// The locked styles that a legacy table and its `tbody` always get.
const TABLE: (Rule, usize) = (Rule::LockedMarkupAdded, 2);

/// One fixture per planned N7 rule (data-migration.md §7.1 N7: "These are
/// planned N7 changes, counted per rule"), with its own rule and the
/// locked markup that a legacy table or link always gets beside it.
const N7_FIXTURES: &[N7Fixture] = &[
    N7Fixture {
        rule: Rule::NamedColourToHex,
        hits: &[(Rule::NamedColourToHex, 3)],
        why: "black, windowtext and WhiteSmoke",
    },
    N7Fixture {
        rule: Rule::BorderSideToNone,
        hits: &[(Rule::BorderSideToNone, 3), TABLE],
        why: "a side that was `none` already is not counted",
    },
    N7Fixture {
        rule: Rule::LengthToPx,
        hits: &[(Rule::LengthToPx, 3), TABLE],
        why: "2.5cm, 15pt and 0.75pt",
    },
    N7Fixture {
        rule: Rule::StyleRespelled,
        hits: &[(Rule::StyleRespelled, 1)],
        why: "upper case and a trailing `;`",
    },
    N7Fixture {
        rule: Rule::AttributeRespelled,
        hits: &[(Rule::AttributeRespelled, 1)],
        why: "the default `start`",
    },
    N7Fixture {
        rule: Rule::LinkTargetReplaced,
        hits: &[(Rule::LinkTargetReplaced, 1), (Rule::LockedMarkupAdded, 1)],
        why: "`_self`, and the missing `rel`",
    },
    N7Fixture {
        rule: Rule::LockedMarkupAdded,
        hits: &[(Rule::LockedMarkupAdded, 1)],
        why: "the link; N5b writes the image's locked declarations before N7 sees it",
    },
    N7Fixture {
        rule: Rule::InvalidStyleValueDropped,
        hits: &[TABLE, (Rule::InvalidStyleValueDropped, 1)],
        why: "100%px",
    },
    N7Fixture {
        rule: Rule::UnclearAlignmentDropped,
        hits: &[(Rule::UnclearAlignmentDropped, 1)],
        why: "the `start` behind N5's `right`",
    },
    N7Fixture {
        rule: Rule::TableBorderDropped,
        hits: &[TABLE, (Rule::TableBorderDropped, 1)],
        why: "",
    },
    N7Fixture {
        rule: Rule::TableCellspacingDropped,
        hits: &[TABLE, (Rule::TableCellspacingDropped, 1)],
        why: "",
    },
    N7Fixture {
        rule: Rule::TableCellpaddingDropped,
        hits: &[TABLE, (Rule::TableCellpaddingDropped, 1)],
        why: "",
    },
    N7Fixture {
        rule: Rule::IframeTabindexDropped,
        hits: &[(Rule::IframeTabindexDropped, 1)],
        why: "",
    },
    N7Fixture {
        rule: Rule::IframeScrollingDropped,
        hits: &[(Rule::IframeScrollingDropped, 1)],
        why: "",
    },
    N7Fixture {
        rule: Rule::IframeStyleDropped,
        hits: &[(Rule::IframeStyleDropped, 1)],
        why: "`border` and `overflow`, one attribute",
    },
    N7Fixture {
        rule: Rule::CommentRemoved,
        hits: &[(Rule::CommentRemoved, 1)],
        why: "",
    },
    N7Fixture {
        rule: Rule::ScriptRemoved,
        hits: &[(Rule::ScriptRemoved, 1)],
        why: "",
    },
];

/// Every rule hit of the fixture `name`, in the order of `Rule`.
fn all_hits(
    fixtures: &BTreeMap<String, (String, String)>,
    sanitizer: &Sanitizer,
    name: &str,
) -> Vec<(Rule, usize)> {
    let (input, _) = fixtures
        .get(name)
        .unwrap_or_else(|| panic!("{name} has no fixture"));
    settle(input, sanitizer)
        .unwrap_or_else(|error| panic!("{name}: refused: {error}"))
        .report
        .hits()
        .collect()
}

/// The N7 counts of the fixture `name`, in the order of `Rule`.
fn n7_hits(
    fixtures: &BTreeMap<String, (String, String)>,
    sanitizer: &Sanitizer,
    name: &str,
) -> Vec<(Rule, usize)> {
    let (input, _) = fixtures
        .get(name)
        .unwrap_or_else(|| panic!("{name} has no fixture"));
    normalise(input, sanitizer)
        .unwrap_or_else(|error| panic!("{name}: refused: {error}"))
        .report
        .hits()
        .filter(|(rule, _)| rule.step() == Step::N7)
        .collect()
}

#[test]
fn n7_counts_its_planned_changes_per_rule() {
    let fixtures = fixtures();
    let sanitizer = sanitizer();
    for N7Fixture { rule, hits, why } in N7_FIXTURES {
        let name = format!("n7-{}", rule.as_str().replace('_', "-"));
        assert_eq!(
            n7_hits(&fixtures, &sanitizer, &name),
            *hits,
            "{name}: {why}"
        );
    }
    // Every planned N7 rule has its fixture.
    for rule in Rule::ALL.into_iter().filter(|rule| rule.step() == Step::N7) {
        assert!(
            N7_FIXTURES.iter().any(|fixture| fixture.rule == rule),
            "{rule:?} has no fixture"
        );
    }
    assert_eq!(
        n7_hits(&fixtures, &sanitizer, "n3-center-unclear-alignment"),
        [(Rule::UnclearAlignmentDropped, 1)],
        "N3's unclear block: N7 drops the `inherit` behind N3's centring"
    );
}

#[test]
fn n7_lists_what_no_step_plans() {
    let fixtures = fixtures();
    let sanitizer = sanitizer();
    assert_eq!(n7_hits(&fixtures, &sanitizer, "n7-unplanned-removals"), []);
    let unplanned: Vec<_> = normalise(&fixtures["n7-unplanned-removals"].0, &sanitizer)
        .expect("a fixture settles")
        .report
        .unplanned_removals()
        .map(|(removal, count)| (removal.to_string(), count))
        .collect();
    assert_eq!(
        unplanned,
        [
            ("element_unwrapped div".to_owned(), 1),
            ("attribute_not_allowed p[class]".to_owned(), 1),
            ("style_rejected p[style] font-family".to_owned(), 1),
            ("style_rejected p[style] margin".to_owned(), 1),
        ]
    );
}

/// The space that keeps two words apart in the place of a removed element
/// counts under no rule: N7 lists the element, and N4 counts its image.
#[test]
fn the_space_in_the_place_of_a_removed_element_is_no_rule_hit() {
    let fixtures = fixtures();
    let sanitizer = sanitizer();
    let unplanned = |name: &str| -> Vec<_> {
        settle(&fixtures[name].0, &sanitizer)
            .expect("a fixture settles")
            .report
            .unplanned_removals()
            .map(|(removal, count)| (removal.to_string(), count))
            .collect()
    };
    let name = "n7-words-beside-what-goes";
    assert_eq!(
        all_hits(&fixtures, &sanitizer, name),
        [(Rule::ScriptRemoved, 1)]
    );
    assert_eq!(
        unplanned(name),
        [("button", 3), ("list", 1), ("select", 1), ("svg", 1)]
            .map(|(element, count)| (format!("element_removed {element}"), count))
    );
    let name = "n7-words-beside-refused-media";
    assert_eq!(
        all_hits(&fixtures, &sanitizer, name),
        [
            (Rule::InlinePixelRemoved, 1),
            // The link around a refused picture, which N7 gave its locked
            // markup in the pass before.
            (Rule::EmptyLinkDropped, 1),
            (Rule::LockedMarkupAdded, 1),
        ]
    );
    assert_eq!(
        unplanned(name),
        [
            ("element_unwrapped input", 4),
            ("element_unwrapped progress", 1),
            ("image_src_rejected img[src]", 2),
            ("embed_src_rejected iframe[src]", 1),
            ("iframe_content_removed iframe", 1),
            ("image_without_src_removed img", 5),
            ("iframe_without_src_removed iframe", 3),
        ]
        .map(|(removal, count)| (removal.to_owned(), count))
    );
}

#[test]
fn the_fixture_names_and_lists_describe_their_cases() {
    let fixtures = fixtures();
    for name in fixtures.keys() {
        assert!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "{name}: use lower-case words joined by `-`"
        );
        assert!(
            PREFIXES.iter().any(|prefix| name.starts_with(prefix)),
            "{name}: start with the step it shows, one of {PREFIXES:?}"
        );
    }
    for (name, _) in UNPLANNED {
        assert!(
            fixtures.contains_key(*name),
            "{name} is listed but has no fixture"
        );
    }
    for name in CRLF_INPUTS {
        assert!(
            fixtures[*name].0.contains("\r\n"),
            "{name}.html lost its \\r\\n line ends; restore them (see .gitattributes)"
        );
    }
}
