//! The cost tests of the normaliser and of the sanitiser that its step N7
//! runs, which count their work instead of timing it. Test code only:
//! `mod.rs` declares this module under `#[cfg(test)]`.
//!
//! Each test runs the code on a shape for which a simpler version of it
//! would take time in proportion to the square of the body; the "Cost"
//! sections of `embeds.rs`, `center.rs`, `blocks.rs`, `marks.rs`,
//! `image_layout.rs`, `tables.rs`, `structure.rs` and `text_blocks.rs` say
//! how the rules avoid that. A limit in seconds guards it badly: one that
//! good code keeps on a busy CI runner lets quadratic code pass on a fast
//! machine. `src/domain/` may not read a clock anyway (ADR 0008).
//!
//! **What is counted.** A *visit*: one node that a walk or a single step
//! comes to, that is fetched by its id or that is moved to another parent,
//! and one for every node that a parse makes. `dom.rs` and the sanitiser's
//! `walks.rs` count them, and the code reaches the tree only through these
//! two, which `tests/architecture/tree_walks.rs` checks. So the count is the
//! same on every machine and under any load.
//!
//! **What is asserted.** Each test counts the visits for bodies of
//! [`PIECES`], twice and three times as many pieces, and compares what the
//! third [`PIECES`] pieces add with what the second add. Linear code adds
//! the same each time, however many rules there are and however often each
//! looks at a node, so a new linear rule needs no new limit. Code that
//! visits the other pieces again for every piece adds [`PIECES`] visits
//! more for each piece, even if it visits each pair of pieces only once.
//! The limit is [`LIMIT`] more.
//!
//! **The margins.** How many visits more each of the third pieces costs than
//! each of the second, against the limit of 8. Good code: 0 in every test,
//! so the whole limit is room for a later rule that is not quite linear.
//! Quadratic versions of the code, each tried in a scratch copy:
//!
//! | Shape | Quadratic version | More visits | Times the limit |
//! |---|---|---|---|
//! | sibling centres | every sibling read for each `center` | 128 | 16 |
//! | centres around a chain | no kept answers | 192 | 24 |
//! | italic headings | one walk for each heading | 192 | 24 |
//! | N7's table | each cell looked up in the tree | 136 | 17 |
//! | | each cell compared with every element, or the body parsed again | 272 | 34 |
//! | legacy marks | the search starts again after each mark | 192 | 24 |
//! | | the content of each mark walked | 576 | 72 |
//! | images in a paragraph | the rest moved, or each node looked up, for each image | 128 | 16 |
//! | | one split for each image | 832 | 104 |
//! | images in marks, in spans | a clean-up after each image | 128 | 16 |
//! | an image in deep spans | each ancestor asked by its own walk | 64 | 8 |
//! | the sanitiser's blocks | the structural pass reads the earlier siblings of each element | 128 | 16 |
//! | | the removal report does | 64 | 8 |
//!
//! No such version was tried for the shapes of N5b's table and structure
//! rules (ragged and wide tables, deep marks, foreign blocks and lists, and
//! many marks in one line); each test says what it would be.
//!
//! **Writing text.** One test counts something else: the bytes of text and
//! attribute values that the sanitiser's serializer (`serialize.rs`), which N8
//! uses too, searches for characters to escape. Each time a text is written,
//! each of its bytes is searched once. The test asserts the exact count, so it
//! also fails when a step writes with another serializer, which counts
//! nothing. A search of the rest of the text at each escaped character, as
//! html5ever's serializer does it, would count about 160 times as much for
//! the third [`PIECES`] pieces.
//!
//! **What is not counted.** Other work that visits no node of these trees: on
//! strings, lists and maps (the sanitiser's depth scan is such work), and
//! inside html5ever's parser and ammonia. A rule that becomes slower for
//! each node but stays linear passes too.

use super::tests::SANITIZER;
use super::{NormaliseReport, Normalised, Rule, apply_rules, dom, normalise};
use crate::domain::rich_text::RemovalRule;
use crate::domain::rich_text::serialize::searched;
use crate::domain::rich_text::walks::visits;

/// How many pieces the smallest body of a test has. The others have twice
/// and three times as many.
const PIECES: usize = 64;

/// How many visits more each of the third [`PIECES`] pieces may cost than
/// each of the second.
const LIMIT: usize = PIECES / 8;

/// What the second and the third [`PIECES`] pieces of a body add to the
/// visits of `work`.
///
/// - `body`: makes the body of so many pieces.
/// - `work`: what is counted, given the body and its number of pieces.
fn added_visits(body: impl Fn(usize) -> String, work: impl Fn(&str, usize)) -> (usize, usize) {
    let [one, two, three] = [PIECES, 2 * PIECES, 3 * PIECES].map(|pieces| {
        let body = body(pieces);
        let before = visits();
        work(&body, pieces);
        visits() - before
    });
    (two - one, three - two)
}

/// Asserts that the visits of `work` grow with the body, not with its
/// square (see the module documentation).
///
/// - `body`: makes the body of so many pieces.
/// - `work`: what is counted, given the body and its number of pieces. It
///   also checks the result, so that the visits are those of the real work.
#[track_caller]
fn assert_linear(body: impl Fn(usize) -> String, work: impl Fn(&str, usize)) {
    let (second, third) = added_visits(body, work);
    assert!(
        second >= PIECES,
        "{PIECES} more pieces add only {second} visits: is the work still counted?"
    );
    assert!(
        third <= second + LIMIT * PIECES,
        "{PIECES} more pieces add {second} visits to a body of {PIECES}, but {third} to one of \
         {}: something visits the body again for every piece",
        2 * PIECES
    );
}

/// What the rules of one pass make of `raw`, without N7, which refuses the
/// deep bodies below.
///
/// - `raw`: a body.
pub(super) fn rules(raw: &str) -> (String, NormaliseReport) {
    let mut html = dom::parse(raw);
    let mut report = NormaliseReport::default();
    apply_rules(&mut html, &mut report);
    (dom::serialise(&html), report)
}

/// What the whole normaliser makes of `raw`: every pass, the sanitiser's
/// runs, N7's review of the styles and the observations are counted too.
///
/// - `raw`: a body that settles.
fn whole(raw: &str) -> Normalised {
    normalise(raw, &SANITIZER).expect("the body settles")
}

/// `x` inside `depth` times `open` and `close`.
pub(super) fn nested(open: &str, close: &str, depth: usize) -> String {
    format!("{}x{}", open.repeat(depth), close.repeat(depth))
}

/// A legacy image.
const IMAGE: &str = r#"<img src="/storage/uploads/a.jpg" alt="a">"#;

/// The canonical image paragraph of [`IMAGE`] (editor.md §3.3).
const IMAGE_PARAGRAPH: &str = r#"<p><img src="/storage/uploads/a.jpg" alt="a" style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>"#;

#[test]
fn the_limit_tells_one_walk_from_one_walk_for_every_piece() {
    // The lightest rescan there is: each piece visits only the pieces
    // before it, so each pair of pieces is visited once.
    let body = |pieces| "<br>".repeat(pieces);
    let walk = |html: &scraper::Html, nodes| {
        assert_eq!(
            dom::children_of(*html.root_element()).take(nodes).count(),
            nodes
        );
    };
    let (second, third) = added_visits(body, |raw, pieces| walk(&dom::parse(raw), pieces));
    assert_eq!((second, third), (2 * PIECES, 2 * PIECES));
    let (second, third) = added_visits(body, |raw, pieces| {
        let html = dom::parse(raw);
        (1..=pieces).for_each(|nodes| walk(&html, nodes));
    });
    assert_eq!(third - second, 8 * LIMIT * PIECES);
}

#[test]
fn many_sibling_centres_in_a_heading_look_at_two_siblings_each() {
    // N3 asks for each `center` whether it is the only child that a reader
    // sees, and stops at the second one it finds.
    assert_linear(
        |pieces| format!("<h2>{}</h2>", "<center>x</center>".repeat(pieces)),
        |raw, pieces| {
            let out = whole(raw);
            let words = "x ".repeat(pieces);
            assert_eq!(out.html, format!("<h2>{}</h2>", words.trim_end()));
            assert_eq!(out.report.count(Rule::CenterAlignmentDropped), pieces);
        },
    );
}

#[test]
fn centres_around_a_deep_inline_chain_do_not_rescan_it() {
    // Each `center` asks whether the `span` chain below it holds a block,
    // and whether it holds visible text; without kept answers that rescans
    // the whole chain once per `center`.
    assert_linear(
        |pieces| nested("<center><span>", "</span></center>", pieces),
        |raw, pieces| {
            let (out, report) = rules(raw);
            assert!(!out.contains("<center"), "{out}");
            assert_eq!(report.count(Rule::CenterUnwrapped), pieces);
        },
    );
}

#[test]
fn nested_italic_headings_do_not_rescan_their_content() {
    // Only tag soup nests one heading in another, with a `div` between
    // them. Each italic `h2` asks which `em` and `i` below it hold no block;
    // asked per heading, that walks the content of every heading once for
    // each heading around it. N5 answers every heading in one walk. The
    // `object` is a scope boundary for the parser, so that the next `h2`
    // does not close the one around it.
    assert_linear(
        |pieces| {
            nested(
                r#"<h2 style="font-style: italic"><div><object>"#,
                "</object></div></h2>",
                pieces,
            )
        },
        |raw, pieces| {
            let (out, report) = rules(raw);
            // N5b takes the outermost `object`, which nobody sees, out of
            // its `div`, and goes no further in.
            let close = "</object></div></em></h2>";
            let inner = nested("<h2><em><div><object>", close, pieces - 1);
            assert_eq!(out, format!("<div></div><object>{inner}</object>"));
            assert_eq!(report.count(Rule::ItalicHeadingToEm), pieces);
        },
    );
}

#[test]
fn n7_reviews_a_large_legacy_table_in_one_walk() {
    // N7 reads every `style` a second time to judge its declarations; a
    // table of many styled cells, as Excel pastes them, must not make that
    // reading rescan the table, or parse it again, per cell.
    let cell = r#"<td style="border-top: 1pt solid windowtext; border-bottom: medium none; width: 100%px; font-family: Calibri">x</td>"#;
    let row = format!("<tr>{}</tr>", cell.repeat(8));
    assert_linear(
        |pieces| {
            format!(
                r#"<table border="1" cellspacing="0" cellpadding="0"><tbody>{}</tbody></table>"#,
                row.repeat(pieces / 8)
            )
        },
        |raw, pieces| {
            let report = whole(raw).report;
            assert_eq!(report.count(Rule::LengthToPx), pieces);
            assert_eq!(report.count(Rule::InvalidStyleValueDropped), pieces);
            assert_eq!(report.count(Rule::TableBorderDropped), 1);
            assert!(report.has_unplanned_removals(), "font-family is reviewed");
        },
    );
}

#[test]
fn deep_legacy_marks_are_mapped_in_one_walk() {
    // N5 looks at each element once, and an unwrap moves only the element's
    // children (`marks.rs`, "Cost").
    assert_linear(
        |pieces| nested(r#"<big><span dir="ltr"><b>"#, "</b></span></big>", pieces),
        |raw, pieces| {
            let (out, report) = rules(raw);
            assert_eq!(out, "<p><strong>x</strong></p>");
            assert_eq!(report.count(Rule::BigUnwrapped), pieces);
            assert_eq!(report.count(Rule::SpanDirUnwrapped), pieces);
            assert_eq!(report.count(Rule::BToStrong), pieces);
        },
    );
}

#[test]
fn many_images_split_their_paragraph_in_one_go() {
    // N5b splits a paragraph at all of its images at once, so each node of
    // the paragraph moves once (`image_layout.rs`, "Cost"); one split per
    // image would move the rest of the paragraph each time.
    assert_linear(
        |pieces| format!("<p>{}</p>", format!("x {IMAGE} ").repeat(pieces)),
        |raw, pieces| {
            let out = whole(raw);
            let halves = format!("<p>x</p>{IMAGE_PARAGRAPH}");
            assert_eq!(out.html, halves.repeat(pieces));
            assert_eq!(out.report.count(Rule::ImageParagraphSplit), pieces);
            assert_eq!(out.report.count(Rule::ImageShaped), pieces);
        },
    );
}

#[test]
fn many_images_in_marks_leave_their_paragraph_in_one_clean_up() {
    // Each image moves out of its `strong` in front of the paragraph, and
    // leaves its white space and its emptied mark behind, before the
    // marks still to come. Asking the paragraph whether it still shows
    // something after each move would scan that growing run once per
    // image; the clean-up after the last move asks each node once
    // (`image_layout.rs`, "Cost").
    let piece = format!(" <strong>{IMAGE}</strong>");
    assert_linear(
        |pieces| format!("<p>{}</p>", piece.repeat(pieces)),
        |raw, pieces| {
            let out = whole(raw);
            assert_eq!(out.html, IMAGE_PARAGRAPH.repeat(pieces));
            assert_eq!(out.report.count(Rule::ImageMovedBeforeBlock), pieces);
            assert_eq!(out.report.count(Rule::ImageShaped), pieces);
        },
    );
}

#[test]
fn many_images_in_spans_leave_their_block_in_one_clean_up() {
    // The same in a `div`, with an empty `span` beside each image's own:
    // the empty elements that stay are asked once too, and N5b's mark rules
    // drop them later. On the rules alone, because N7 removes the `div`.
    let piece = format!("<span></span><span>{IMAGE}</span>");
    assert_linear(
        |pieces| format!("<div>{}szöveg</div>", piece.repeat(pieces)),
        |raw, pieces| {
            let (out, report) = rules(raw);
            let images = IMAGE_PARAGRAPH.repeat(pieces);
            assert_eq!(out, format!("{images}<div></div><p>szöveg</p>"));
            assert_eq!(report.count(Rule::EmptyMarkDropped), pieces);
            assert_eq!(report.count(Rule::ImageMovedBeforeBlock), pieces);
            assert_eq!(report.count(Rule::ImageShaped), pieces);
        },
    );
}

#[test]
fn the_space_of_many_emptied_marks_stays_in_one_clean_up() {
    // The space beside the innermost image goes out through every mark, one
    // step for each; the marks side by side leave one each.
    let image = IMAGE_PARAGRAPH;
    assert_linear(
        |depth| {
            let marks = nested("<b>", "</b>", depth).replace('x', &format!(" {IMAGE}"));
            format!("<p>egy{marks}két</p>")
        },
        |raw, _| assert_eq!(rules(raw).0, format!("{image}<p>egy két</p>")),
    );
    assert_linear(
        |pieces| format!("<p>egy{}két</p>", format!("<b> {IMAGE}</b>").repeat(pieces)),
        |raw, pieces| {
            let images = image.repeat(pieces);
            assert_eq!(rules(raw).0, format!("{images}<p>egy két</p>"));
        },
    );
}

#[test]
fn many_images_between_words_leave_their_spaces_in_one_walk() {
    // N5b notes the texts behind all its media in one walk before it moves the
    // first (`image_layout.rs`, "Cost"). A look for the words beside each image
    // would pass its emptied marks again, most of all where no word follows.
    assert_linear(
        |pieces| format!("<h2>{}x</h2>", format!("x{IMAGE}").repeat(pieces)),
        |raw, pieces| {
            let images = IMAGE_PARAGRAPH.repeat(pieces);
            let words = "x ".repeat(pieces);
            assert_eq!(whole(raw).html, format!("{images}<h2>{words}x</h2>"));
        },
    );
    for (word, space) in [("b", " "), ("", "")] {
        assert_linear(
            |pieces| {
                let marks = format!("<b><i>{IMAGE}</i></b>").repeat(pieces);
                format!("<h2>a{marks}{word}</h2>")
            },
            |raw, pieces| {
                let images = IMAGE_PARAGRAPH.repeat(pieces);
                assert_eq!(whole(raw).html, format!("{images}<h2>a{space}{word}</h2>"));
            },
        );
    }
}

#[test]
fn many_legacy_embeds_are_read_and_placed_once() {
    // One walk finds the wrappers, one reads each of them and one finds the
    // bare iframes, where each link made of one looks at the words up to its
    // neighbours only; the embeds of one paragraph then split it in one go,
    // like its images (`embeds.rs` and `image_layout.rs`, "Cost").
    let wrapper = concat!(
        r#"<div data-oembed-url="https://youtu.be/AbCdEfGhIjK"><div><!-- c -->"#,
        r#"<iframe src="https://www.youtube.com/embed/AbCdEfGhIjK?rel=0"></iframe></div></div>"#,
        r#"<div data-oembed-url="https://video.example.org/1"><blockquote>x</blockquote></div>"#,
    );
    let iframe = concat!(
        r#" a <iframe src="https://padlet.com/embed/proba"></iframe>"#,
        r#"<iframe src="https://video.example.org/1"></iframe><!-- c -->b"#,
    );
    assert_linear(
        |pieces| format!("{}<p>{}</p>", wrapper.repeat(pieces), iframe.repeat(pieces)),
        |raw, pieces| {
            let out = whole(raw);
            assert_eq!(out.report.count(Rule::OembedToYoutube), pieces);
            assert_eq!(out.report.count(Rule::OembedToLink), pieces);
            assert_eq!(out.report.count(Rule::PadletIframeShaped), pieces);
            assert_eq!(out.report.count(Rule::IframeToLink), pieces);
            assert_eq!(out.report.count(Rule::EmbedWrapped), pieces);
            assert_eq!(out.report.count(Rule::EmbedParagraphSplit), pieces);
        },
    );
}

#[test]
fn many_links_in_one_line_look_only_at_what_stands_between_them() {
    // Each link looks for a word on either side of it and goes past what N7
    // removes (`embeds.rs`, "Cost"). A look at the whole line, from its start
    // or to its end, would pass the other links each time.
    let piece = r#"<iframe src="https://video.example.org/1"></iframe><img><b><!-- c --></b>"#;
    assert_linear(
        |pieces| format!("<p>{}</p>", piece.repeat(pieces)),
        |raw, pieces| {
            let out = whole(raw);
            let link = r#"<a href="https://video.example.org/1" target="_blank" rel="noopener noreferrer">https://video.example.org/1</a>"#;
            let links = format!("{link} ").repeat(pieces);
            assert_eq!(out.html, format!("<p>{}</p>", links.trim_end()));
            assert_eq!(out.report.count(Rule::IframeToLink), pieces);
        },
    );
}

#[test]
fn many_removed_elements_in_one_line_are_passed_once() {
    // One walk over the body looks for the words beside what goes from it
    // (`kinds.rs`, `part_words`). A look for a word from each such element would
    // pass the others each time, most of all where the line has no second word.
    for removed in [
        "<b><button><br></button><math></math></b>",
        "<b><img><input><iframe></iframe><meter></meter></b>",
    ] {
        for (word, space) in [("b", " "), ("", "")] {
            assert_linear(
                |pieces| format!("<p>a{}{word}</p>", removed.repeat(pieces)),
                |raw, _| assert_eq!(whole(raw).html, format!("<p>a{space}{word}</p>")),
            );
        }
    }
    // Each one with a block in it is parsed by itself once, to see whether it
    // ends the line. A parse of the line for each of them would read the others
    // again.
    assert_linear(
        |pieces| format!("<p>a{}</p>", "<button><p></p></button>b".repeat(pieces)),
        |raw, pieces| assert_eq!(whole(raw).html, format!("<p>a{}</p>", " b".repeat(pieces))),
    );
}

#[test]
fn a_wrapper_deep_in_other_wrappers_is_read_once() {
    // Only the outermost wrapper is read, so a wrapper in a wrapper in a
    // wrapper is not walked again for each of them. On the rules alone: N1
    // leaves such a wrapper for N7's review.
    assert_linear(
        |pieces| {
            nested(
                r#"<div data-oembed-url="https://video.example.org/1">"#,
                "</div>",
                pieces,
            )
        },
        |raw, pieces| {
            let (out, report) = rules(raw);
            let wrapper = r#"<div data-oembed-url="https://video.example.org/1"></div>"#;
            assert_eq!(out, format!("{}<p>x</p>", wrapper.repeat(pieces)));
            assert_eq!(report.count(Rule::OembedToLink), 0);
        },
    );
}

#[test]
fn an_image_deep_in_inline_elements_moves_out_once() {
    // The image walks its ancestors once to find its top-level block, and
    // the clean-up removes each emptied element once, innermost first. N7
    // then finds nothing nested any more.
    assert_linear(
        |pieces| {
            let (open, close) = ("<span>".repeat(pieces), "</span>".repeat(pieces));
            format!("<h2>{open}{IMAGE}{close}</h2>")
        },
        |raw, _| {
            let out = whole(raw);
            assert_eq!(out.html, IMAGE_PARAGRAPH);
            assert_eq!(out.report.count(Rule::ImageMovedBeforeBlock), 1);
        },
    );
}

#[test]
fn the_sanitiser_walks_a_body_of_many_blocks_once_in_each_step() {
    // The sanitiser alone, as every write runs it. Its removal report and
    // its structural pass each walk the body once in a pass; the `class`
    // makes the first pass write a report.
    assert_linear(
        |pieces| r#"<p class="a" style="text-align: center">x</p>"#.repeat(pieces),
        |raw, pieces| {
            let out = SANITIZER.sanitize(raw).expect("a small body");
            let block = r#"<p style="text-align: center">x</p>"#;
            assert_eq!(out.html.as_str(), block.repeat(pieces));
            assert_eq!(out.report.count(RemovalRule::AttributeNotAllowed), pieces);
        },
    );
}

#[test]
fn text_with_many_escapes_is_searched_once_each_time_it_is_written() {
    // What the second and the third `PIECES` characters add to the bytes
    // searched.
    let added = |open: &str, character: &str, close: &str, work: &dyn Fn(&str)| {
        let [one, two, three] = [PIECES, 2 * PIECES, 3 * PIECES].map(|pieces| {
            let before = searched();
            work(&format!("{open}{}{close}", character.repeat(pieces)));
            searched() - before
        });
        (two - one, three - two)
    };
    let sanitise = |raw: &str| {
        SANITIZER.sanitize(raw).expect("a small body");
    };
    let normalise = |raw: &str| {
        rules(raw);
    };
    for (open, close) in [
        ("<p>", "</p>"),
        (
            r#"<p><a href="https://example.org/?"#,
            r#"" target="_blank" rel="noopener noreferrer">x</a></p>"#,
        ),
        (r#"<p><img src="/storage/uploads/a.jpg" alt=""#, r#""></p>"#),
    ] {
        // `»` is not escaped, but starts with the same byte as U+00A0.
        for character in ["&", "\u{a0}", "»"] {
            // The bytes that `PIECES` characters add to each text written.
            let bytes = PIECES * character.len();
            // Each pass writes the body twice, after ammonia and after the
            // structural pass. The first pass changes the body, unless it
            // holds `»` and nothing else that changes; the second confirms.
            let passes = if character == "»" && !open.contains("<img") {
                1
            } else {
                2
            };
            assert_eq!(
                added(open, character, close, &sanitise),
                (2 * passes * bytes, 2 * passes * bytes),
                "{open}{character}"
            );
            // N8 writes the rules' tree once.
            assert_eq!(
                added(open, character, close, &normalise),
                (bytes, bytes),
                "{open}{character}"
            );
        }
    }
}

#[test]
fn a_ragged_table_is_laid_out_row_by_row() {
    // Each row is laid out against the cells that reach it from above, here
    // one, never against the rows before it (`table_grid.rs`, "Cost").
    let rows = r#"<tr><td rowspan="2" align="right">x</td><td>x</td></tr><tr></tr>"#;
    assert_linear(
        |pieces| {
            format!(
                "<table><thead><tr><th>x</th><th>x</th></tr></thead><tbody>{}</tbody></table>",
                rows.repeat(pieces)
            )
        },
        |raw, pieces| {
            let report = whole(raw).report;
            assert_eq!(report.count(Rule::TableSectionsMerged), 1);
            assert_eq!(report.count(Rule::TableCellAdded), pieces);
            assert_eq!(report.count(Rule::CellAttributeMapped), pieces);
        },
    );
}

#[test]
fn a_wide_row_takes_the_widths_of_its_columns_in_one_go() {
    // The sum of a cell's columns starts where the cell before it ended
    // (`tables.rs`, rule 6).
    assert_linear(
        |pieces| {
            format!(
                "<table>{}<tbody><tr>{}</tr></tbody></table>",
                r#"<col width="9">"#.repeat(pieces),
                "<td>x</td>".repeat(pieces)
            )
        },
        |raw, pieces| {
            let report = whole(raw).report;
            assert_eq!(report.count(Rule::TableColumnWidthMoved), pieces);
        },
    );
}

#[test]
fn deep_marks_around_blocks_reach_the_text_in_one_walk() {
    // The walk up from a block ends at the first mark that is known to hold
    // one, one walk down carries the marks along, and an outer mark gives up
    // its children before an inner one does (`structure.rs`, "Cost").
    assert_linear(
        |pieces| nested("<em><blockquote><p>y</p>", "</blockquote></em>", pieces),
        |raw, pieces| {
            let (out, report) = rules(raw);
            assert_eq!(out.matches("<p><em>y</em></p>").count(), pieces);
            assert_eq!(report.count(Rule::MarkAroundBlockMoved), pieces);
        },
    );
}

#[test]
fn deep_foreign_blocks_give_up_their_content_once() {
    // The same for the blocks that content-v1 does not have: an inner one
    // that went first would move its content once for every block around it.
    assert_linear(
        |pieces| nested("<div>x<br>y", "</div>", pieces),
        |raw, pieces| {
            let (out, report) = rules(raw);
            assert_eq!(out.matches("<div></div>").count(), pieces);
            assert_eq!(report.count(Rule::LooseContentWrapped), pieces);
        },
    );
}

#[test]
fn deep_lists_without_items_are_filled_once() {
    // Each list looks at its own children only (`structure.rs`, "Cost").
    assert_linear(
        |pieces| nested("<ul>", "</ul>", pieces),
        |raw, pieces| {
            let (_, report) = rules(raw);
            assert_eq!(report.count(Rule::ListContentMoved), pieces);
            assert_eq!(report.count(Rule::ListItemParagraphAdded), pieces - 1);
        },
    );
}

#[test]
fn many_elements_that_leave_the_body_are_reviewed_in_one_walk() {
    // They are written and sanitised together (`dom::serialise_aside`,
    // `sanitise::review_aside`), not one by one with the body.
    assert_linear(
        |pieces| r#"<ul class="x"></ul><h2 class="x"><hr></h2>"#.repeat(pieces),
        |raw, pieces| {
            let out = whole(raw);
            assert_eq!(out.html, "<hr>".repeat(pieces));
            let listed: usize = out.report.unplanned_removals().map(|(_, n)| n).sum();
            assert_eq!(listed, 2 * pieces);
        },
    );
}

#[test]
fn many_blocks_that_go_between_two_words_are_passed_once() {
    // Each looks for the words on either side of it (`kinds::remove_block`).
    // N3 and the list rule go from the last one to the first, the table rule
    // from the first to the last, and a walk to the far word would pass what
    // the others left each time.
    for block in [
        "<center></center>",
        "<ul></ul>",
        "<table></table>",
        "<p><img src=\"/storage/uploads/a.jpg\"></p>",
    ] {
        assert_linear(
            |pieces| {
                let piece = format!("{block}<i></i>");
                format!("<blockquote>a{}b</blockquote>", piece.repeat(pieces))
            },
            |raw, _| {
                let (out, _) = rules(raw);
                assert!(
                    out.contains("<blockquote>a b"),
                    "{block}: {}",
                    &out[out.len() - 80..]
                );
            },
        );
    }
}

#[test]
fn many_headings_of_which_nothing_is_left_are_passed_once() {
    // Each leaves a border until the lines have their blocks
    // (`structure.rs`, "The line that a split heading ends"): one that ends a
    // line of text, one that stands in a row of items, and many in one row.
    const HEADING: &str = "<h2><p></p></h2>";
    let bodies: [fn(usize) -> String; 3] = [
        |pieces| format!("a{HEADING}").repeat(pieces),
        |pieces| format!("<li>a</li>{HEADING}").repeat(pieces),
        |pieces| format!("<li>a</li>{}<li>a</li>", HEADING.repeat(pieces)),
    ];
    for body in bodies {
        assert_linear(body, |raw, pieces| {
            let (out, report) = rules(raw);
            assert_eq!(report.count(Rule::TextBlockSplit), pieces);
            assert!(!out.contains("aa") && !out.contains("<div>"), "{out}");
            assert_eq!(
                out.matches("<ul>").count(),
                usize::from(raw.contains("<li>"))
            );
        });
    }
}

#[test]
fn many_marks_in_one_line_are_joined_in_one_go() {
    // The line is read in one walk and written anew once (`text_blocks.rs`,
    // "Cost"); a line written again for each join would move its start each
    // time.
    assert_linear(
        |pieces| {
            let piece = "<u><strong>x </strong></u><strong></strong>";
            format!("<p>{}</p>", piece.repeat(pieces))
        },
        |raw, pieces| {
            let out = whole(raw);
            let text = "x ".repeat(pieces);
            assert_eq!(
                out.html,
                format!("<p><strong><u>{}</u></strong></p>", text.trim_end())
            );
            assert_eq!(out.report.count(Rule::MarksJoined), 2 * (pieces - 1));
        },
    );
}
