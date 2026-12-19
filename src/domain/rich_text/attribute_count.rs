//! The attribute bound of the sanitiser: one tag of a body carries at most
//! [`MAX_ATTRIBUTES_PER_TAG`](super::policy::MAX_ATTRIBUTES_PER_TAG)
//! attributes (editor.md §7.2, ADR 0093; research: DECISIONS R41 (D181)),
//! and so do all the `<html>` start tags of a body together, because the
//! parser gathers their attributes on one element (ADR 0093 §6; research:
//! DECISIONS R63 (D283)).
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
//! # The `<html>` start tags of a body
//!
//! The tree builder gives the attributes of every `<html>` start tag to one
//! element, the root `html` element of the fragment, each name once, unless
//! the tag is inside a `template` (the HTML standard's "in body" insertion
//! mode, a start tag whose tag name is "html"; html5ever 0.40.1 follows
//! it). The bound applies to that element too, so the scan keeps one more
//! count, over every `<html>` start tag of the input together, with the same
//! rules as a tag's own count: every attribute counts as it is written, a
//! name that another `<html>` tag already had included (ADR 0093 §6;
//! research: DECISIONS R63 (D283, D284)).
//!
//! A reading learns its tag's name when it leaves the tag name state. The
//! tokenizer lower-cases the ASCII letters of a tag name, so the name is
//! `html` when its bytes are, ASCII case-insensitively. Only a start tag
//! counts: the parser drops the attributes of an `</html>` end tag, which
//! count only as that tag's own. Every reading in the tag name state started
//! at or before the newest start, and an older one holds that start's `<` in
//! its name, so only the newest can be named `html`: the scan keeps where
//! that name began and compares at most four bytes when the readings leave
//! the state. A reading that leaves it as an `<html>` start tag is marked, a
//! merged reading is marked when one of the readings it stands for is, and
//! each byte at which a marked reading starts an attribute adds one to the
//! count. So the count is never below the attributes that the root element
//! receives, and the work per byte stays the same.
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
//!
//! The count of the `<html>` start tags can be too high in the same text, and
//! in three more cases, where the root receives less than the tags carry: an
//! `<html>` tag in SVG or `MathML` content, which becomes an element of its
//! own, one inside a `template`, which the parser ignores, and a name that
//! several `<html>` tags repeat, which the root keeps once. The editor
//! and the paste filter write no `<html>` tag, and the importer's normaliser
//! writes one as a tag only in SVG or `MathML` content, beside the `<html`
//! text that a comment or raw text may hold, the case above: the root of its
//! parse, which receives the attributes of a legacy body's `<html>` tags, is
//! not written out (editor.md §14, R27).

/// Where the input first had more attributes than the limit on one tag, or
/// on its `<html>` start tags together, and the most it had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttributesExceeded {
    /// The 1-based line of the attribute that went over the limit. A line
    /// ends at a line feed, a carriage return, or both together, as the
    /// tokenizer counts lines.
    pub line: u64,
    /// The most attributes the scan counted on one tag of the whole input,
    /// or on all its `<html>` start tags together, whichever is more.
    pub count: usize,
}

/// Scans `input` once and reports where a tag, or the `<html>` start tags
/// together, first have more than `limit` attributes, or `None` when none
/// has. The sanitiser calls it with
/// [`MAX_ATTRIBUTES_PER_TAG`](super::policy::MAX_ATTRIBUTES_PER_TAG).
///
/// - `input`: the HTML fragment the sanitiser is about to parse.
/// - `limit`: the most attributes allowed on one tag, and on the `<html>`
///   start tags together.
#[must_use]
pub fn exceeds_attributes(input: &str, limit: usize) -> Option<AttributesExceeded> {
    let bytes = input.as_bytes();
    let scan = scan(bytes, limit);
    scan.first_over.map(|at| AttributesExceeded {
        line: line_of(bytes, at),
        count: scan.most.max(scan.html),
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

/// The readings in one state, merged into one (see the module
/// documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Reading {
    /// The highest count of attributes of the readings.
    count: usize,
    /// Whether one of the readings is of an `<html>` start tag, whose
    /// attributes also add to the count of all `<html>` start tags. A
    /// reading in the tag name state is not marked yet.
    html: bool,
}

impl Reading {
    /// The reading that stands for both `self` and `other`, which are in the
    /// same state at the same byte and so read the rest of the input alike.
    ///
    /// - `other`: the other reading.
    fn merge(self, other: Self) -> Self {
        Self {
            count: self.count.max(other.count),
            html: self.html || other.html,
        }
    }
}

/// The reading in each state, or `None` when no reading is in it.
type Readings = [Option<Reading>; STATES.len()];

impl State {
    /// This state's slot in [`Readings`].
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

/// The two kinds of tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagKind {
    /// A start tag, `<` and its name.
    Start,
    /// An end tag, `</` and its name.
    End,
}

/// Which tag starts with the byte at `at`, if one does: a start tag at an
/// ASCII letter after `<`, an end tag at one after `</`.
///
/// - `bytes`: the input.
/// - `at`: the index of the byte, which must be in `bytes`.
fn tag_start(bytes: &[u8], at: usize) -> Option<TagKind> {
    if !bytes[at].is_ascii_alphabetic() {
        return None;
    }
    match at.checked_sub(1).map(|before| bytes[before]) {
        Some(b'<') => Some(TagKind::Start),
        Some(b'/')
            if at
                .checked_sub(2)
                .is_some_and(|before| bytes[before] == b'<') =>
        {
            Some(TagKind::End)
        }
        _ => None,
    }
}

/// Where the newest tag start of the input is: the only reading in the tag
/// name state that can be named `html` (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NewestStart {
    /// The index of the first byte of its tag name.
    at: usize,
    /// Its kind of tag.
    kind: TagKind,
}

impl NewestStart {
    /// Whether the tag that started here is an `<html>` start tag, when its
    /// name ends before the byte at `end`.
    ///
    /// - `bytes`: the input.
    /// - `end`: the index of the byte that ends the tag name, after `at`.
    fn is_html_start_tag(self, bytes: &[u8], end: usize) -> bool {
        // The tokenizer lower-cases only ASCII letters in a tag name, as
        // `eq_ignore_ascii_case` compares them; a NUL, which it reads as
        // U+FFFD, or any other byte makes another name.
        self.kind == TagKind::Start
            && bytes
                .get(self.at..end)
                .is_some_and(|name| name.eq_ignore_ascii_case(b"html"))
    }
}

/// What a scan found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Scan {
    /// The most attributes counted on one tag.
    most: usize,
    /// The attributes counted on all `<html>` start tags together.
    html: usize,
    /// The index of the byte that started the first attribute over the
    /// limit, on one tag or on the `<html>` start tags together.
    first_over: Option<usize>,
}

/// Runs the readings of every tag start over `bytes` (see the module
/// documentation), to the end of the input.
///
/// - `bytes`: the input.
/// - `limit`: the count above which [`Scan::first_over`] is set.
fn scan(bytes: &[u8], limit: usize) -> Scan {
    let mut readings: Readings = [None; STATES.len()];
    let mut live = false;
    // Never read before the first start: the tag name state is empty until
    // then.
    let mut newest = NewestStart {
        at: 0,
        kind: TagKind::Start,
    };
    let mut found = Scan {
        most: 0,
        html: 0,
        first_over: None,
    };
    for (at, &byte) in bytes.iter().enumerate() {
        let starts = tag_start(bytes, at);
        // Outside every tag, only a new start matters.
        if !live && starts.is_none() {
            continue;
        }
        let mut next: Readings = [None; STATES.len()];
        // Whether a reading of an `<html>` start tag starts an attribute at
        // this byte. Several such readings at one byte add one, so readings
        // that start in text do not multiply the count of the tag that the
        // parser reads.
        let mut html_attribute = false;
        for state in STATES {
            let Some(reading) = readings[state.slot()] else {
                continue;
            };
            let Some((to, started)) = step(state, byte) else {
                continue;
            };
            // The readings leave the tag name state with their tag's name.
            let html = if state == State::TagName && to != State::TagName {
                newest.is_html_start_tag(bytes, at)
            } else {
                reading.html
            };
            let count = reading.count + usize::from(started);
            if started {
                found.most = found.most.max(count);
                if count > limit && found.first_over.is_none() {
                    found.first_over = Some(at);
                }
                html_attribute |= html;
            }
            let reading = Reading { count, html };
            let slot = &mut next[to.slot()];
            *slot = Some(slot.map_or(reading, |other| other.merge(reading)));
        }
        if html_attribute {
            found.html += 1;
            if found.html > limit && found.first_over.is_none() {
                found.first_over = Some(at);
            }
        }
        if let Some(kind) = starts {
            // A tag name starts with no attribute, and a reading already in
            // the tag name state has none either; its name is not known yet.
            next[State::TagName.slot()] = Some(Reading {
                count: 0,
                html: false,
            });
            newest = NewestStart { at, kind };
        }
        live = next.iter().any(Option::is_some);
        readings = next;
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
    use super::super::report::{IntegrationPointSink, parse_like_ammonia};
    use super::*;

    /// The most attributes the scan counts on one tag of `input`.
    fn most(input: &str) -> usize {
        scan(input.as_bytes(), usize::MAX).most
    }

    /// The attributes the scan counts on the `<html>` start tags of `input`
    /// together.
    fn html_count(input: &str) -> usize {
        scan(input.as_bytes(), usize::MAX).html
    }

    /// The count that a refusal of `input` names: the most on one tag, or
    /// on the `<html>` start tags together.
    fn counted(input: &str) -> usize {
        most(input).max(html_count(input))
    }

    /// The attributes that html5ever's tree builder gives the root `html`
    /// element when it parses `input` as the sanitiser does: those of every
    /// `<html>` start tag that it reads in HTML content outside a
    /// `template`, each name once.
    fn root_attributes(input: &str) -> usize {
        parse_like_ammonia(input)
            .root_element()
            .value()
            .attrs()
            .count()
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
        tag_from(name, 0, count, separator)
    }

    /// A tag `<{name}` with `count` distinct attributes from `a{first}` on,
    /// each written as `separator` and its name, then `>`.
    fn tag_from(name: &str, first: usize, count: usize, separator: &str) -> String {
        let attributes = joined(count, |i| format!("{separator}a{}", first + i));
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
    fn the_html_tags_of_a_body_count_together() {
        // Two `<html>` tags of 200 attributes each: neither tag is over the
        // limit, but the parser gives all 400 to the root element.
        let over = format!(
            "<p>x</p>\n{}<p>y</p>{}",
            tag_from("html", 0, 200, " "),
            tag_from("html", 200, 200, "\n"),
        );
        assert_eq!(root_attributes(&over), 400);
        assert_eq!(most(&over), 200);
        assert_eq!(html_count(&over), 400);
        // The 257th is the 57th of the second tag, on the line after it
        // starts.
        assert_eq!(
            exceeds_attributes(&over, 256),
            Some(AttributesExceeded {
                line: 2 + 57,
                count: 400
            })
        );
        // Of 100 each, the root's 200 are within the limit.
        let within = format!(
            "{}<p>y</p>{}",
            tag_from("html", 0, 100, " "),
            tag_from("html", 100, 100, " "),
        );
        assert_eq!(root_attributes(&within), 200);
        assert_eq!(html_count(&within), 200);
        assert_eq!(exceeds_attributes(&within, 256), None);
        // At the limit, and one more.
        let at_limit = format!(
            "{}{}",
            tag_from("html", 0, 128, " "),
            tag_from("html", 128, 128, " ")
        );
        assert_eq!(html_count(&at_limit), 256);
        assert_eq!(exceeds_attributes(&at_limit, 256), None);
        let one_more = format!("{at_limit}<html a256>");
        assert_eq!(root_attributes(&one_more), 257);
        assert_eq!(
            exceeds_attributes(&one_more, 256),
            Some(AttributesExceeded {
                line: 1,
                count: 257
            })
        );
        // Every written attribute counts (D284): a name that the root
        // already has counts again, although the parser keeps it once.
        let repeated = format!("{}{}", tag("html", 200, " "), tag("html", 200, " "));
        assert_eq!(root_attributes(&repeated), 200);
        assert_eq!(html_count(&repeated), 400);
        assert_eq!(
            exceeds_attributes(&repeated, 256).map(|found| found.count),
            Some(400)
        );
        // A tag of its own over the limit names the larger count.
        let both = format!("{}{}", tag("p", 300, " "), tag("html", 10, " "));
        assert_eq!(
            exceeds_attributes(&both, 256).map(|found| found.count),
            Some(300)
        );
    }

    #[test]
    fn an_html_tag_is_named_in_any_case_after_any_separator() {
        // The tokenizer lower-cases the ASCII letters of a tag name.
        let mixed = format!(
            "{}{}{}",
            tag_from("HTML", 0, 100, " "),
            tag_from("Html", 100, 100, " "),
            tag_from("hTmL", 200, 100, " "),
        );
        assert_eq!(root_attributes(&mixed), 300);
        assert_eq!(html_count(&mixed), 300);
        assert_eq!(
            exceeds_attributes(&mixed, 256).map(|found| found.count),
            Some(300)
        );
        // Every byte that ends a tag name, `/` included.
        for separator in ["/", "\t", "\n", "\r\n", "\r", "\x0C", " / "] {
            let input = format!(
                "{}{}",
                tag_from("html", 0, 2, separator),
                tag_from("html", 2, 3, separator)
            );
            assert_eq!(html_count(&input), 5, "{separator:?}");
            assert_eq!(root_attributes(&input), 5, "{separator:?}");
        }
        // Attributes with values, quoted or not, and glued to a quote.
        let values = "<html a=1 b='2'c=\"3\"><p>x</p><html d=\"> /\" e>";
        assert_eq!(html_count(values), 5);
        assert_eq!(root_attributes(values), 5);
    }

    #[test]
    fn only_html_start_tags_count_together() {
        // An end tag's attributes count only as its own: the parser drops
        // them.
        let end = format!(
            "{}{}{}",
            tag_from("html", 0, 200, " "),
            tag_from("/html", 200, 200, " "),
            tag_from("/HTML", 400, 200, " "),
        );
        assert_eq!(root_attributes(&end), 200);
        assert_eq!(html_count(&end), 200);
        assert_eq!(most(&end), 200);
        assert_eq!(exceeds_attributes(&end, 256), None);
        // Other names, and a NUL in the name, which the tokenizer reads as
        // U+FFFD.
        for name in ["htmlx", "htm", "xhtml", "html-x", "ht\0ml", "html\0"] {
            let input = format!("{}{}", tag(name, 200, " "), tag(name, 200, " "));
            assert_eq!(html_count(&input), 0, "{name:?}");
            assert_eq!(root_attributes(&input), 0, "{name:?}");
            assert_eq!(exceeds_attributes(&input, 256), None, "{name:?}");
        }
        // A tag left open at the end of the input has a name, but no
        // attribute after it.
        assert_eq!(html_count("<html"), 0);
        assert_eq!(html_count("<html a"), 1);
    }

    #[test]
    fn html_tags_that_give_the_root_nothing_can_count() {
        // The count can be too high (see the module documentation): an
        // `<html>` tag in SVG or MathML content is an element of its own,
        // one in a `template` is ignored, and one in a comment or in raw
        // text is text.
        let attributes = joined(200, |i| format!(" a{i}"));
        for wrap in [
            ["<svg>", "</svg>"],
            ["<math>", "</math>"],
            ["<template>", "</template>"],
            ["<!--", "-->"],
            ["<textarea>", "</textarea>"],
            ["<p title=\"", "\">"],
        ] {
            let [open, close] = wrap;
            let input = format!("{open}<html{attributes}>{close}{open}<html{attributes}>{close}");
            assert_eq!(root_attributes(&input), 0, "{open}");
            assert_eq!(html_count(&input), 400, "{open}");
            assert!(exceeds_attributes(&input, 256).is_some(), "{open}");
        }
        // A reading that starts inside another tag counts too: among its
        // attributes, or in its name, which the parser reads as `p<html`.
        for input in ["<p <html a b>", "<p<html a b>"] {
            assert_eq!(html_count(input), 2, "{input}");
            assert_eq!(root_attributes(input), 0, "{input}");
        }
    }

    #[test]
    fn a_marked_reading_keeps_its_mark_when_merged() {
        // The `<p` in the quoted value starts a reading that leaves the tag
        // name state at the space after the quote, unmarked, while the
        // `<html>` reading reaches the same state at the same byte. The
        // merged reading stands for both, so it is marked: without that, the
        // attributes after the quote would count on no `<html>` tag, and the
        // count would fall below the root's, which the bound forbids.
        let input = "<html title=\"<p\" a b>";
        assert_eq!(html_count(input), 3);
        assert_eq!(root_attributes(input), 3);
        // Two such tags, neither over the limit on its own, are over it
        // together, as the parser gathers them on the root.
        let tagged = |first: usize| {
            let attributes = joined(200, |i| format!(" a{}", first + i));
            format!("<html title=\"<p\"{attributes}>")
        };
        let over = format!("{}{}", tagged(0), tagged(200));
        assert_eq!(most(&over), 201);
        assert_eq!(root_attributes(&over), 401);
        assert_eq!(html_count(&over), 402);
        assert_eq!(
            exceeds_attributes(&over, 256).map(|found| found.count),
            Some(402)
        );
    }

    #[test]
    fn marked_readings_that_start_an_attribute_at_one_byte_add_one() {
        // The `<html` among the first tag's attributes is a name of that tag
        // for the parser, and starts a reading of its own for the scan. Both
        // readings are marked, and both start the attribute `b` at the same
        // byte, which adds one: the count is the root's, not more.
        let input = "<html a <html b>";
        assert_eq!(html_count(input), 3);
        assert_eq!(root_attributes(input), 3);
        // So a body within the limit is not refused: 100 attributes, the
        // name `<html`, and 100 more are 201 on the root, not 301.
        let within = format!(
            "<html{} <html{}>",
            joined(100, |i| format!(" a{i}")),
            joined(100, |i| format!(" b{i}")),
        );
        assert_eq!(root_attributes(&within), 201);
        assert_eq!(html_count(&within), 201);
        assert_eq!(exceeds_attributes(&within, 256), None);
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

    /// The starts of the `<html>` tags of [`arb_html_tag`]: start tags, the
    /// most often, in any case, an end tag, a longer name, and places where
    /// the parser gives the root nothing.
    #[rustfmt::skip]
    const HTML_STARTS: &[&str] = &[
        "<html", "<html", "<HTML", "<Html", "</html", "<html/", "<htmlx", "<template><html",
        "<svg><html", "<p<html",
    ];

    /// One `<html>` tag of tag soup: in any case, as a start or end tag, or
    /// in a place where the parser gives the root nothing, with a run of
    /// attributes from a few dozen names, so that names repeat within a tag
    /// and across tags, and with or without its `>`.
    fn arb_html_tag() -> impl Strategy<Value = String> {
        let attribute = (
            prop::sample::select(&[" ", " ", "\n", "/", "\t", ""][..]),
            prop::sample::select(NAMES),
            0u8..4,
            prop::sample::select(&["", "", "=v", "=\"v w\"", "='v'", "=\"> /\""][..]),
        );
        (
            prop::sample::select(HTML_STARTS),
            prop::collection::vec(attribute, 0..12),
            prop::sample::select(&[">", ">", "/>", " >", ""][..]),
        )
            .prop_map(|(start, attributes, end)| {
                let mut out = start.to_owned();
                for (separator, name, number, value) in attributes {
                    let _ = write!(out, "{separator}{name}{number}{value}");
                }
                out.push_str(end);
                out
            })
    }

    /// Tags in the data state, `<html>` start tags in any case among them,
    /// each attribute with a name of its own in the whole input and with one
    /// of the forms of value, and text without `<` after each tag. The
    /// parser reads every `<html>` start tag here in the "in body" mode, so
    /// the root receives each of their attributes.
    fn arb_clean_html_tags() -> impl Strategy<Value = String> {
        prop::collection::vec(
            (
                prop::sample::select(&["html", "HTML", "Html", "p", "/html", "td", "span"][..]),
                0usize..12,
                prop::sample::select(&[" ", "\n", "/", "\t", " / "][..]),
                prop::sample::select(&["", "=x", "=\"a b\"", "='a'", " = \"a\""][..]),
                prop::sample::select(&[">", "/>", " >"][..]),
                "[a-z \n]{0,6}",
            ),
            1..8,
        )
        .prop_map(|tags| {
            let mut out = String::new();
            for (index, (name, count, separator, value, end, text)) in tags.iter().enumerate() {
                let _ = write!(out, "<{name}");
                for attribute in 0..*count {
                    let _ = write!(out, "{separator}t{index}a{attribute}{value}");
                }
                let _ = write!(out, "{end}{text}");
            }
            out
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

        // The scan's count of the `<html>` start tags together is never below
        // the attributes that the parser gives the root element, in tag soup
        // with several `<html>` tags.
        #[test]
        fn the_html_count_never_falls_below_the_roots(
            pieces in prop::collection::vec(
                prop_oneof![3 => arb_html_tag(), 2 => arb_piece()],
                0..30,
            ),
        ) {
            let input = pieces.concat();
            let root = root_attributes(&input);
            let html = html_count(&input);
            prop_assert!(html >= root, "{html} < {root} in {input:?}");
            prop_assert!(counted(&input) >= root, "in {input:?}");
        }

        // For `<html>` and other tags in the data state, with names that no
        // two attributes share, the count is exact.
        #[test]
        fn clean_html_tags_are_counted_exactly(input in arb_clean_html_tags()) {
            prop_assert_eq!(html_count(&input), root_attributes(&input), "in {:?}", input);
        }

        // The refusal agrees with the count, at every limit.
        #[test]
        fn a_refusal_names_the_count(pieces in prop::collection::vec(arb_piece(), 0..40), limit in 0usize..16) {
            let input = pieces.concat();
            let counted = counted(&input);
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
