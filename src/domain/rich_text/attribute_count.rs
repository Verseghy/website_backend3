//! The attribute bound of the sanitiser: one tag of a body carries at most
//! [`MAX_ATTRIBUTES_PER_TAG`](super::policy::MAX_ATTRIBUTES_PER_TAG)
//! attributes (editor.md §7.2, ADR 0093; research: DECISIONS R41 (D181)).
//!
//! [`exceeds_attributes`] checks the bound before any parser reads the body,
//! the depth scan's tokenizer included: `Sanitizer::sanitize` checks the
//! size first, then this bound, then the depth (`super::depth`). It is a scan
//! of our own over the bytes, not a parser: one pass, with the same small
//! amount of work for every byte.
//!
//! # What counts as an attribute
//!
//! The scan counts the attributes as the tokenizer of the HTML standard
//! starts them ("Tokenization", the tag and attribute states), which
//! html5ever 0.40.1 follows: every attribute of a tag, start or end tag, as
//! it is written. A name that the tag already has counts again, and so does
//! an attribute that starts without a space before it, right after a quoted
//! value or a `/` (`a="1"b`, `a/b`). The tokenizer's own list of a tag's
//! attributes keeps only the first of each name, so the scan's count is
//! never below that list's length.
//!
//! # Where a tag can start
//!
//! Which bytes the tokenizer reads as a tag depends on its state, and part of
//! that state comes from the tree builder (raw text after `<style>`, a CDATA
//! section in SVG; `super::depth` explains it). This scan follows none of
//! that. Every tag the tokenizer reads, in any state, starts with a `<`
//! followed by an ASCII letter, or a `</` followed by one, so the scan takes
//! every such place as the start of a tag. From there the tokenizer reads
//! the tag with its tag and attribute states alone, and nothing else decides
//! where the tag ends, so the scan runs those states from each start. Two
//! starts whose readings are in the same state at the same byte read the
//! rest of the input alike, so the scan keeps one count per state, the
//! highest. The work per byte is therefore the same however many tags may
//! have started, and the highest count is never below the count of the tag
//! that a parse reads, whichever state the parser is in.
//!
//! The standard's self-closing start tag state and its after attribute value
//! (quoted) state read every byte as its before attribute name state does,
//! once their parse errors are set aside, so the scan folds them into that
//! one state.
//!
//! # Where the count can be too high
//!
//! A `<` followed by a letter where the parser reads text starts a reading
//! too: in a comment, in the raw text of an element such as `style`, in a
//! CDATA section of SVG or `MathML` content, in a quoted attribute value. The
//! words after it count as attributes up to the next `>` outside its quotes,
//! and a quote that it opens after `=` can carry it past the end of the
//! comment or the raw text. So the scan can refuse a body whose parse has no
//! tag over the limit, but only one in which such text is followed by more
//! words than the limit before any such `>`. The editor and the paste filter
//! write `<` as `&lt;` in text and in attribute values, and write no comment
//! and no raw-text element, so no body they write holds such text. The
//! importer's normaliser hands the sanitiser each legacy body serialised from
//! its own parse, which escapes `<` in text and attribute values too, so a
//! legacy body can hold such text only in a comment or in raw text, such as
//! an inline script (editor.md §14, R27).

/// Where a tag of an input first had more attributes than the limit, and
/// the most that one tag had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributesExceeded {
    /// The 1-based line of the attribute that went over the limit. A line
    /// ends at a line feed, a carriage return, or both together, as the
    /// tokenizer counts lines.
    pub line: u64,
    /// The most attributes the scan counted on one tag of the whole input.
    pub count: usize,
}

/// Scans `input` once and reports where a tag first has more than `limit`
/// attributes, or `None` when no tag has. The sanitiser calls it with
/// [`MAX_ATTRIBUTES_PER_TAG`](super::policy::MAX_ATTRIBUTES_PER_TAG).
///
/// - `input`: the HTML fragment the sanitiser is about to parse.
/// - `limit`: the most attributes allowed on one tag.
#[must_use]
pub fn exceeds_attributes(input: &str, limit: usize) -> Option<AttributesExceeded> {
    let bytes = input.as_bytes();
    let scan = scan(bytes, limit);
    scan.first_over.map(|at| AttributesExceeded {
        line: line_of(bytes, at),
        count: scan.most,
    })
}

/// The tokenizer's states inside a tag, as far as the count needs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// The tag name.
    TagName,
    /// Before an attribute name; also the self-closing and the after quoted
    /// value states (see the module documentation).
    BeforeName,
    /// An attribute name.
    Name,
    /// After an attribute name, before a possible `=`.
    AfterName,
    /// After `=`, before the value.
    BeforeValue,
    /// A value in double quotes.
    DoubleQuoted,
    /// A value in single quotes.
    SingleQuoted,
    /// A value without quotes.
    Unquoted,
}

/// Every [`State`], in the order of their slots in [`Counts`].
const STATES: [State; 8] = [
    State::TagName,
    State::BeforeName,
    State::Name,
    State::AfterName,
    State::BeforeValue,
    State::DoubleQuoted,
    State::SingleQuoted,
    State::Unquoted,
];

/// The highest count of a reading in each state, or `None` when no reading
/// is in it.
type Counts = [Option<usize>; STATES.len()];

impl State {
    /// This state's slot in [`Counts`].
    const fn slot(self) -> usize {
        self as usize
    }
}

/// What one byte does to a reading in `state`: the state after it, and
/// whether the byte started an attribute; `None` when the byte ends the tag.
///
/// - `state`: the reading's state before the byte.
/// - `byte`: the next byte of the input. Every byte that changes a state is
///   ASCII, and every other byte, the parts of a longer UTF-8 character
///   included, keeps a reading in the state that the first one chose, so
///   bytes stand in for characters exactly.
const fn step(state: State, byte: u8) -> Option<(State, bool)> {
    // The tokenizer reads a carriage return as a line feed.
    let space = matches!(byte, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ');
    match state {
        State::TagName => match byte {
            _ if space => Some((State::BeforeName, false)),
            b'/' => Some((State::BeforeName, false)),
            b'>' => None,
            _ => Some((State::TagName, false)),
        },
        State::BeforeName => match byte {
            _ if space => Some((State::BeforeName, false)),
            b'/' => Some((State::BeforeName, false)),
            b'>' => None,
            // `=`, quotes and `<` start a name too, with a parse error.
            _ => Some((State::Name, true)),
        },
        State::Name => match byte {
            _ if space => Some((State::AfterName, false)),
            b'/' => Some((State::BeforeName, false)),
            b'>' => None,
            b'=' => Some((State::BeforeValue, false)),
            _ => Some((State::Name, false)),
        },
        State::AfterName => match byte {
            _ if space => Some((State::AfterName, false)),
            b'/' => Some((State::BeforeName, false)),
            b'>' => None,
            b'=' => Some((State::BeforeValue, false)),
            _ => Some((State::Name, true)),
        },
        State::BeforeValue => match byte {
            _ if space => Some((State::BeforeValue, false)),
            b'"' => Some((State::DoubleQuoted, false)),
            b'\'' => Some((State::SingleQuoted, false)),
            b'>' => None,
            _ => Some((State::Unquoted, false)),
        },
        // A character reference in a value reads only letters, digits, `#`
        // and `;`, so it never takes a byte that would end the value.
        State::DoubleQuoted => match byte {
            b'"' => Some((State::BeforeName, false)),
            _ => Some((State::DoubleQuoted, false)),
        },
        State::SingleQuoted => match byte {
            b'\'' => Some((State::BeforeName, false)),
            _ => Some((State::SingleQuoted, false)),
        },
        State::Unquoted => match byte {
            _ if space => Some((State::BeforeName, false)),
            b'>' => None,
            _ => Some((State::Unquoted, false)),
        },
    }
}

/// Whether a tag starts with the byte at `at`: an ASCII letter after `<`, or
/// after `</`.
///
/// - `bytes`: the input.
/// - `at`: the index of the byte, which must be in `bytes`.
fn starts_tag(bytes: &[u8], at: usize) -> bool {
    bytes[at].is_ascii_alphabetic()
        && match at.checked_sub(1).map(|before| bytes[before]) {
            Some(b'<') => true,
            Some(b'/') => at
                .checked_sub(2)
                .is_some_and(|before| bytes[before] == b'<'),
            _ => false,
        }
}

/// What a scan found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Scan {
    /// The most attributes counted on one tag.
    most: usize,
    /// The index of the byte that started the first attribute over the
    /// limit.
    first_over: Option<usize>,
}

/// Runs the readings of every tag start over `bytes` (see the module
/// documentation), to the end of the input.
///
/// - `bytes`: the input.
/// - `limit`: the count above which [`Scan::first_over`] is set.
fn scan(bytes: &[u8], limit: usize) -> Scan {
    let mut counts: Counts = [None; STATES.len()];
    let mut live = false;
    let mut found = Scan {
        most: 0,
        first_over: None,
    };
    for (at, &byte) in bytes.iter().enumerate() {
        let starts = starts_tag(bytes, at);
        // Outside every tag, only a new start matters.
        if !live && !starts {
            continue;
        }
        let mut next: Counts = [None; STATES.len()];
        for state in STATES {
            let Some(count) = counts[state.slot()] else {
                continue;
            };
            let Some((to, started)) = step(state, byte) else {
                continue;
            };
            let count = count + usize::from(started);
            if started {
                found.most = found.most.max(count);
                if count > limit && found.first_over.is_none() {
                    found.first_over = Some(at);
                }
            }
            let slot = &mut next[to.slot()];
            *slot = Some(slot.map_or(count, |other| other.max(count)));
        }
        if starts {
            // A tag name starts with no attribute, and a reading already in
            // the tag name state has none either.
            next[State::TagName.slot()] = Some(0);
        }
        live = next.iter().any(Option::is_some);
        counts = next;
    }
    found
}

/// The 1-based line of the byte at `at`, counting a line feed, a carriage
/// return, and a carriage return followed by a line feed as one line end
/// each, as the tokenizer does.
///
/// - `bytes`: the input.
/// - `at`: the index of the byte, at most `bytes.len()`.
fn line_of(bytes: &[u8], at: usize) -> u64 {
    let ends = bytes[..at]
        .iter()
        .enumerate()
        .filter(|&(index, &byte)| {
            byte == b'\n' || (byte == b'\r' && bytes.get(index + 1) != Some(&b'\n'))
        })
        .count();
    u64::try_from(ends).map_or(u64::MAX, |ends| ends.saturating_add(1))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fmt::Write as _;

    use html5ever::interface::create_element;
    use html5ever::tendril::StrTendril;
    use html5ever::tokenizer::{
        BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
    };
    use html5ever::tree_builder::{TreeBuilder, TreeBuilderOpts};
    use html5ever::{QualName, TokenizerResult, local_name, ns};
    use proptest::prelude::*;

    use super::super::policy::{ELEMENTS, MAX_ATTRIBUTES_PER_TAG};
    use super::super::report::IntegrationPointSink;
    use super::*;

    /// The most attributes the scan counts on one tag of `input`.
    fn most(input: &str) -> usize {
        scan(input.as_bytes(), usize::MAX).most
    }

    /// The strings that `part` gives for `0..count`, one after another.
    fn joined(count: usize, part: impl Fn(usize) -> String) -> String {
        (0..count).fold(String::new(), |mut out, i| {
            out.push_str(&part(i));
            out
        })
    }

    /// A tag `<{name}` with `count` distinct attributes `a0 a1 …`, each
    /// written as `separator` and its name, then `>`.
    fn tag(name: &str, count: usize, separator: &str) -> String {
        let attributes = joined(count, |i| format!("{separator}a{i}"));
        format!("<{name}{attributes}>")
    }

    /// How html5ever's tokenizer is driven while it reads the input.
    #[derive(Debug, Clone, Copy)]
    enum Reader {
        /// By the tree builder of a fragment in a `div`, as ammonia and the
        /// removal report parse.
        Parser,
        /// By a sink that leaves the tokenizer in its data state after every
        /// tag, as the depth scan does once it stops modelling, and answers
        /// the CDATA question with `cdata`.
        Data { cdata: bool },
    }

    /// The most attributes html5ever's tokenizer keeps on one tag that it
    /// emits from `input`, driven by `reader`.
    fn html5ever_most(input: &str, reader: Reader) -> usize {
        /// Records the longest attribute list of a tag token, then hands the
        /// token on.
        struct Recorder<Inner> {
            inner: Inner,
            most: Cell<usize>,
        }
        impl<Inner: TokenSink> TokenSink for Recorder<Inner> {
            type Handle = Inner::Handle;

            fn process_token(&self, token: Token, line: u64) -> TokenSinkResult<Self::Handle> {
                if let Token::TagToken(tag) = &token {
                    self.most.set(self.most.get().max(tag.attrs.len()));
                }
                self.inner.process_token(token, line)
            }

            fn end(&self) {
                self.inner.end();
            }

            fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
                self.inner
                    .adjusted_current_node_present_but_not_in_html_namespace()
            }
        }

        /// A sink that never changes the tokenizer's state.
        struct Data {
            cdata: bool,
        }
        impl TokenSink for Data {
            type Handle = ();

            fn process_token(&self, _token: Token, _line: u64) -> TokenSinkResult<()> {
                TokenSinkResult::Continue
            }

            fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
                self.cdata
            }
        }

        fn run<Sink: TokenSink>(sink: Sink, opts: TokenizerOpts, input: &str) -> usize {
            let tokenizer = Tokenizer::new(
                Recorder {
                    inner: sink,
                    most: Cell::new(0),
                },
                opts,
            );
            let queue = BufferQueue::default();
            queue.push_back(StrTendril::from(input));
            // The tree builder returns `Script` after `</script>`; a parser
            // feeds the rest of the input after it.
            while let TokenizerResult::Script(_) = tokenizer.feed(&queue) {}
            tokenizer.end();
            tokenizer.sink.most.get()
        }

        match reader {
            Reader::Parser => {
                let sink = IntegrationPointSink::new(true);
                let context = create_element(
                    &sink,
                    QualName::new(None, ns!(html), local_name!("div")),
                    Vec::new(),
                );
                let builder =
                    TreeBuilder::new_for_fragment(sink, context, None, TreeBuilderOpts::default());
                let opts = TokenizerOpts {
                    initial_state: Some(builder.tokenizer_state_for_context_elem(false)),
                    ..TokenizerOpts::default()
                };
                run(builder, opts, input)
            }
            Reader::Data { cdata } => run(Data { cdata }, TokenizerOpts::default(), input),
        }
    }

    const READERS: [Reader; 3] = [
        Reader::Parser,
        Reader::Data { cdata: false },
        Reader::Data { cdata: true },
    ];

    #[test]
    fn the_limit_is_far_above_what_content_v1_allows() {
        // The `iframe` has the most attributes of any content-v1 element.
        let widest = ELEMENTS
            .iter()
            .map(|element| element.attributes.len())
            .max();
        assert_eq!(widest, Some(8));
        assert_eq!(MAX_ATTRIBUTES_PER_TAG, 256);
    }

    #[test]
    fn a_tag_at_the_limit_passes_and_one_more_is_refused() {
        let at_limit = format!("<p>x</p>{}", tag("p", 256, " "));
        assert_eq!(most(&at_limit), 256);
        assert_eq!(exceeds_attributes(&at_limit, 256), None);
        let over = format!("<p>x</p>\n{}", tag("p", 257, " "));
        assert_eq!(
            exceeds_attributes(&over, 256),
            Some(AttributesExceeded {
                line: 2,
                count: 257
            })
        );
        // The count is the most of the whole input, not where it stopped.
        let more = format!("{}{}", tag("p", 300, " "), tag("p", 260, " "));
        assert_eq!(
            exceeds_attributes(&more, 256),
            Some(AttributesExceeded {
                line: 1,
                count: 300
            })
        );
        for reader in READERS {
            assert_eq!(html5ever_most(&over, reader), 257, "{reader:?}");
        }
    }

    #[test]
    fn every_attribute_counts_as_written() {
        // A repeated name counts each time it is written, while html5ever
        // keeps the first one only.
        let repeated = format!("<p{}>", " a".repeat(257));
        assert_eq!(most(&repeated), 257);
        assert_eq!(html5ever_most(&repeated, Reader::Parser), 1);
        // Every separator, `/` without a space included.
        for separator in ["/", "\t", "\n", "\r\n", "\r", "\x0C", " / "] {
            let input = tag("p", 300, separator);
            assert_eq!(most(&input), 300, "{separator:?}");
            for reader in READERS {
                assert_eq!(
                    html5ever_most(&input, reader),
                    300,
                    "{separator:?} {reader:?}"
                );
            }
        }
        // Right after a quoted value.
        for quote in ['"', '\''] {
            let glued = joined(300, |i| format!("b{i}={quote}v{quote}"));
            let input = format!("<p {glued}>");
            assert_eq!(most(&input), 300);
            assert_eq!(html5ever_most(&input, Reader::Parser), 300);
        }
        // A `/` or a closing quote ends an attribute, so an `=` right after
        // one starts the name of the next. A scan that read it as the start
        // of a value would count too few.
        for input in ["<p a/=b>", "<p a=\"1\"=b>", "<p a='1'=b>", "<p a=\"x\"/=b>"] {
            assert_eq!(most(input), 2, "{input}");
            for reader in READERS {
                assert_eq!(html5ever_most(input, reader), 2, "{input} {reader:?}");
            }
        }
        // A value after `=` and white space is a value, not an attribute.
        assert_eq!(most("<p a= b= c>"), 2);
        assert_eq!(html5ever_most("<p a= b= c>", Reader::Parser), 2);
        // A name that starts with `=`, a quote or `<`.
        assert_eq!(most("<p =a \"b 'c <d>"), 4);
        assert_eq!(html5ever_most("<p =a \"b 'c <d>", Reader::Parser), 4);
        // Names of other scripts, whose bytes are not ASCII.
        let accented = joined(300, |i| format!(" é{i}ő"));
        let input = format!("<p{accented}>");
        assert_eq!(most(&input), 300);
        assert_eq!(html5ever_most(&input, Reader::Parser), 300);
    }

    #[test]
    fn end_tags_count_too() {
        let input = format!("<p>x{}", tag("/p", 257, " "));
        assert_eq!(
            exceeds_attributes(&input, 256).map(|found| found.count),
            Some(257)
        );
        assert_eq!(html5ever_most(&input, Reader::Parser), 257);
    }

    #[test]
    fn a_value_is_no_attribute() {
        let words = "szó ".repeat(400);
        for value in [
            format!("\"{words}\""),
            format!("'{words}'"),
            "x".repeat(4_000),
            // `>` and `/` inside quotes end nothing.
            format!("\"a > b / {words}\""),
        ] {
            let input = format!("<img alt={value} src=/a.jpg>");
            assert_eq!(most(&input), 2, "{value:.20}");
            assert_eq!(html5ever_most(&input, Reader::Parser), 2);
        }
        // White space before `=` leaves the `=` to the attribute's value, as
        // legacy markup such as `class = "x"` writes it, and a `>` right
        // after `=` ends the tag with an empty value.
        for (input, count) in [
            ("<p a = b>", 1),
            ("<p a\n=\n'b c'>", 1),
            ("<p a =\"b\" c>", 2),
            ("<p a=><p b c>", 2),
            ("<p a= >x<p b c>", 2),
            ("<p a =>x<p b c>", 2),
        ] {
            assert_eq!(most(input), count, "{input:?}");
            for reader in READERS {
                assert_eq!(html5ever_most(input, reader), count, "{input:?} {reader:?}");
            }
        }
    }

    #[test]
    fn a_quoted_greater_than_sign_does_not_end_the_tag() {
        let input = format!("<p title=\">\"{}", &tag("", 256, " ")[1..]);
        assert_eq!(most(&input), 257);
        assert_eq!(html5ever_most(&input, Reader::Parser), 257);
    }

    #[test]
    fn a_tag_after_text_that_looks_like_an_open_quote_is_counted() {
        // The comment ends before the quote it opened in the scan's reading
        // from `<a`; the tag after it starts a reading of its own.
        let input = format!("<!-- <a title=\" -->{}\"", tag("p", 257, " "));
        assert_eq!(most(&input), 257);
        assert_eq!(html5ever_most(&input, Reader::Parser), 257);
        // The same in the raw text of `style`, where the end tag of the
        // element may carry attributes too.
        let style = format!("<style><a title=\"</style{}", &tag("", 257, " ")[1..]);
        assert_eq!(most(&style), 257);
        assert_eq!(html5ever_most(&style, Reader::Parser), 257);
    }

    #[test]
    fn text_that_the_parser_does_not_read_as_a_tag_can_count() {
        // The count can be too high where the parser reads text (see the
        // module documentation): here, in raw text and in a comment.
        let words = "szó ".repeat(300);
        for input in [
            format!("<textarea><b {words}</textarea>"),
            format!("<!-- <b {words}-->"),
            format!("<p title=\"<b {words}\">"),
        ] {
            assert!(most(&input) > 256, "{input:.30}");
            assert!(html5ever_most(&input, Reader::Parser) <= 1, "{input:.30}");
        }
        // A `>` ends such a reading, as it ends a tag.
        assert_eq!(most(&format!("<textarea>a<b x>{words}</textarea>")), 1);
        // A `<` that no letter follows starts nothing, and an escaped one is
        // text.
        assert_eq!(most(&format!("<p>a < b {words}&lt;b {words}</p>")), 0);
    }

    #[test]
    fn a_tag_left_open_at_the_end_counts() {
        let over = tag("p", 257, " ");
        let input = over.trim_end_matches('>');
        assert_eq!(
            exceeds_attributes(input, 256),
            Some(AttributesExceeded {
                line: 1,
                count: 257
            })
        );
    }

    #[test]
    fn lines_end_as_the_tokenizer_ends_them() {
        let over = tag("p", 257, " ");
        for (before, line) in [
            ("", 1),
            ("\n", 2),
            ("\r\n", 2),
            ("\r", 2),
            ("\r\r\n\n", 4),
            ("a\nb\r\nc\rd", 4),
        ] {
            let found = exceeds_attributes(&format!("{before}{over}"), 256);
            assert_eq!(found.map(|found| found.line), Some(line), "{before:?}");
        }
        // The line of the attribute that goes over, not of the tag's start.
        let spread = joined(257, |i| format!("\na{i}"));
        let found = exceeds_attributes(&format!("<p{spread}>"), 256);
        assert_eq!(found.map(|found| found.line), Some(258));
    }

    #[test]
    fn no_tag_no_count() {
        for input in [
            "", "<", "</", "<>", "</>", "<1 a b>", "< a b>", "<!a b c>", "a b c",
        ] {
            assert_eq!(most(input), 0, "{input:?}");
            assert_eq!(exceeds_attributes(input, 0), None, "{input:?}");
        }
        assert_eq!(
            exceeds_attributes("<p a>", 0),
            Some(AttributesExceeded { line: 1, count: 1 })
        );
    }

    /// Pieces of tag soup that reach every state of the scan, and every
    /// tokenizer state that hides markup from the parser: comments, raw text,
    /// CDATA, foreign content, quotes and character references.
    #[rustfmt::skip]
    const PARTS: &[&str] = &[
        "<a", "<b ", "<P", "</p", "</style", "</textarea", "</title", "</script", "</xmp",
        "<style>", "<script>", "<textarea>", "<title>", "<xmp>", "<iframe>", "<noscript>",
        "<plaintext>", "<template>", "<svg>", "<math>", "<table>", "<td>", "<html ", "<![CDATA[",
        "]]>", "<!--", "-->", "--!>", "<!-->", "<!doctype ", "<?", "<!", "<", "</", ">", "/>", "/",
        "=", "\"", "'", " ", "\t", "\n", "\r", "\r\n", "\x0C", "\0", "x", "y1", "é", "&amp;",
        "&", "&gt", "a=b", "c='d'", "e=\"f\"", "g ", "h/", "<!--<script>", "-->", "/=", "\"=",
        "'=",
    ];

    /// Attribute names, few enough that some repeat.
    const NAMES: &[&str] = &["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"];

    /// One piece of soup: a part, or a run of attributes. Each attribute of
    /// a run comes after white space, right after what came before it (a
    /// `/` or a closing quote, which end an attribute), or after an `=`,
    /// which the tokenizer reads as the start of a name after a `/` or a
    /// value, and as the start of a value after a name and white space.
    fn arb_piece() -> impl Strategy<Value = String> {
        let run = prop::collection::vec(
            (
                prop::sample::select(&[" ", " ", " ", "", "="][..]),
                prop::sample::select(NAMES),
                prop::sample::select(&[" ", "/", "\n", "=\"v\"", "='v'", "=v ", "=\"> /\" "][..]),
            ),
            1..12,
        )
        .prop_map(|attributes| {
            attributes
                .iter()
                .fold(String::new(), |mut out, (before, name, after)| {
                    out.push_str(before);
                    out.push_str(name);
                    out.push_str(after);
                    out
                })
        });
        prop_oneof![
            4 => prop::sample::select(PARTS).prop_map(str::to_owned),
            1 => run,
        ]
    }

    /// One tag in the data state with distinct attribute names, each with
    /// one of the forms of value, white space before its `=` included, and
    /// text without `<` after it. A tag can also end right after an `=`,
    /// which then gives a name an empty value, continues an unquoted value
    /// or the tag name, or is a name of its own, once in the tag, so the
    /// names stay distinct.
    fn arb_clean_tag() -> impl Strategy<Value = String> {
        let value = prop::sample::select(
            &[
                "",
                "=x",
                "=\"a b\"",
                "='a b'",
                "= \"a\"",
                "=\"> / =\"",
                "='\"'",
                "=a&amp;b",
                "=\"\"",
                "=''",
                "=é",
                " =x",
                " = \"a b\"",
                "\n=\n'a'",
            ][..],
        );
        let separator = prop::sample::select(&["", " ", "\n", "\t", "/", " / ", "\r\n"][..]);
        (
            prop::sample::select(&["p", "a", "td", "img", "/p", "span", "x-y"][..]),
            prop::collection::vec((separator, value), 0..20),
            prop::sample::select(&[">", "/>", " >", "\n>", "=>", " =>", "\n=\n>"][..]),
            "[a-z \n&;é]{0,8}",
        )
            .prop_map(|(name, attributes, end, text)| {
                let mut written = String::new();
                for (index, &(separator, value)) in attributes.iter().enumerate() {
                    let previous = index.checked_sub(1).map(|previous| attributes[previous].1);
                    let separator = match previous {
                        // A quoted value ends its attribute: any
                        // separator will do, none included.
                        Some(previous) if previous.ends_with(['"', '\'']) => separator,
                        // An unquoted value runs to white space.
                        Some(previous) if !previous.is_empty() && matches!(separator, "" | "/") => {
                            " "
                        }
                        // After the tag name or a name without a value,
                        // `/` separates too.
                        _ if separator.is_empty() => " ",
                        _ => separator,
                    };
                    let _ = write!(written, "{separator}n{index}{value}");
                }
                format!("<{name}{written}{end}{text}")
            })
    }

    proptest! {
        #[test]
        fn the_scan_never_panics(input in any::<String>(), limit in 0usize..4) {
            let _ = exceeds_attributes(&input, limit);
        }

        // The scan's count is never below the attributes html5ever keeps on
        // any tag, however the tokenizer is driven.
        #[test]
        fn the_scan_never_counts_fewer_than_html5ever(pieces in prop::collection::vec(arb_piece(), 0..40)) {
            let input = pieces.concat();
            let counted = most(&input);
            for reader in READERS {
                let kept = html5ever_most(&input, reader);
                prop_assert!(counted >= kept, "{reader:?}: {counted} < {kept} in {input:?}");
            }
        }

        // For tags in the data state with distinct names and no `<` in text
        // or values, the scan counts exactly what html5ever keeps.
        #[test]
        fn clean_tags_are_counted_exactly(tags in prop::collection::vec(arb_clean_tag(), 1..8)) {
            let input = tags.concat();
            let counted = most(&input);
            for reader in READERS {
                prop_assert_eq!(counted, html5ever_most(&input, reader), "{:?} in {:?}", reader, input);
            }
        }

        // The refusal agrees with the count, at every limit.
        #[test]
        fn a_refusal_names_the_count(pieces in prop::collection::vec(arb_piece(), 0..40), limit in 0usize..16) {
            let input = pieces.concat();
            let counted = most(&input);
            let found = exceeds_attributes(&input, limit);
            prop_assert_eq!(found.is_some(), counted > limit);
            if let Some(found) = found {
                prop_assert_eq!(found.count, counted);
                let lines = input.matches('\n').count() + input.matches('\r').count();
                prop_assert!(found.line >= 1 && found.line <= u64::try_from(lines + 1).unwrap());
            }
        }
    }
}
