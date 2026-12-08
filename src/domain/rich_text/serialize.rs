//! Writes a parsed body as HTML: [`HtmlWriter`], the one serializer of the
//! sanitiser and of the import normaliser.
//!
//! It writes the dialect of editor.md §3.8, byte for byte what html5ever
//! 0.40.1's own `HtmlSerializer` writes for a tree that html5ever parsed. It
//! exists for its cost. html5ever's serializer looks for the next `<` or `>`
//! in the whole rest of a text or an attribute value each time it meets a
//! `&`, a U+00A0 or another character whose UTF-8 form starts with the same
//! byte as U+00A0's (such as `§` or `»`), so a long text with many of them
//! costs its length times their number. Here every search starts where the
//! last one stopped and ends at the next character that is escaped, so each
//! byte of a text is looked at once. The test
//! `text_with_many_escapes_is_searched_once_each_time_it_is_written`
//! (`src/domain/normalise/cost.rs`) counts those bytes and fails when the
//! sanitiser or the normaliser writes a text in another way.
//!
//! The trees are walked elsewhere and come in through html5ever's
//! [`Serializer`] trait: the structural pass and the normaliser call its
//! methods from their own walks, and ammonia's tree is walked by ammonia
//! (`sanitize.rs`). The proptests below and in `sanitize.rs` compare the
//! output with html5ever's. When an html5ever release searches a text once,
//! this module can go.

use std::io;

use html5ever::serialize::{AttrRef, Serializer};
use html5ever::{QualName, local_name, ns};

#[cfg(test)]
thread_local! {
    /// The bytes that [`escape`] looked at on this thread so far. Of the
    /// thread, so that tests that run at the same time do not count each
    /// other's.
    static SEARCHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The bytes of text and attribute values that this thread has searched for
/// characters to escape so far.
#[cfg(test)]
pub(in crate::domain) fn searched() -> usize {
    SEARCHED.get()
}

/// Counts searched bytes in the unit tests.
///
/// - `bytes`: how many bytes one search looked at.
#[cfg(test)]
fn count_searched(bytes: usize) {
    SEARCHED.set(SEARCHED.get() + bytes);
}

/// Does nothing: only the unit tests count searched bytes.
#[cfg(not(test))]
const fn count_searched(_bytes: usize) {}

/// How an open element's content and end are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    /// Escaped text and child elements, then an end tag.
    Escaped,
    /// Text exactly as it is, because the parser reads it raw, then an end
    /// tag.
    Raw,
    /// Nothing, and no end tag.
    Void,
}

impl Content {
    /// The kind of the element `name` (WHATWG HTML, "serializing HTML
    /// fragments"). `noscript` is raw because html5ever parses with
    /// scripting enabled, as its parser options' default says.
    fn of(name: &QualName) -> Self {
        if name.ns != ns!(html) {
            return Self::Escaped;
        }
        match &*name.local {
            "area" | "base" | "basefont" | "bgsound" | "br" | "col" | "embed" | "frame" | "hr"
            | "img" | "input" | "keygen" | "link" | "meta" | "param" | "source" | "track"
            | "wbr" => Self::Void,
            "iframe" | "noembed" | "noframes" | "noscript" | "plaintext" | "script" | "style"
            | "xmp" => Self::Raw,
            _ => Self::Escaped,
        }
    }
}

/// An html5ever [`Serializer`] that writes into a string, in time linear in
/// what it writes (see the module documentation).
///
/// No method ever returns an error; the `io::Result` is the trait's.
#[derive(Debug, Default)]
pub(in crate::domain) struct HtmlWriter {
    html: String,
    /// The elements started and not yet ended, outermost first.
    open: Vec<Content>,
}

impl HtmlWriter {
    /// A writer with room for `capacity` bytes.
    ///
    /// - `capacity`: a guess at the output's length.
    pub(in crate::domain) fn with_capacity(capacity: usize) -> Self {
        Self {
            html: String::with_capacity(capacity),
            open: Vec::new(),
        }
    }

    /// The HTML written so far.
    pub(in crate::domain) fn into_html(self) -> String {
        self.html
    }
}

impl Serializer for HtmlWriter {
    fn start_elem<'a, AttrIter>(&mut self, name: QualName, attrs: AttrIter) -> io::Result<()>
    where
        AttrIter: Iterator<Item = AttrRef<'a>>,
    {
        self.html.push('<');
        self.html.push_str(&name.local);
        for (attribute, value) in attrs {
            self.html.push(' ');
            // The parser gives an attribute no other namespace than these.
            self.html.push_str(match attribute.ns {
                ns!(xml) => "xml:",
                ns!(xmlns) if attribute.local != local_name!("xmlns") => "xmlns:",
                ns!(xlink) => "xlink:",
                _ => "",
            });
            self.html.push_str(&attribute.local);
            self.html.push_str("=\"");
            escape(value, true, &mut self.html);
            self.html.push('"');
        }
        self.html.push('>');
        self.open.push(Content::of(&name));
        Ok(())
    }

    fn end_elem(&mut self, name: QualName) -> io::Result<()> {
        if self.open.pop() != Some(Content::Void) {
            self.html.push_str("</");
            self.html.push_str(&name.local);
            self.html.push('>');
        }
        Ok(())
    }

    fn write_text(&mut self, text: &str) -> io::Result<()> {
        if self.open.last() == Some(&Content::Raw) {
            self.html.push_str(text);
        } else {
            escape(text, false, &mut self.html);
        }
        Ok(())
    }

    fn write_comment(&mut self, text: &str) -> io::Result<()> {
        self.html.push_str("<!--");
        self.html.push_str(text);
        self.html.push_str("-->");
        Ok(())
    }

    fn write_doctype(&mut self, name: &str) -> io::Result<()> {
        self.html.push_str("<!DOCTYPE ");
        self.html.push_str(name);
        self.html.push('>');
        Ok(())
    }

    fn write_processing_instruction(&mut self, target: &str, data: &str) -> io::Result<()> {
        self.html.push_str("<?");
        self.html.push_str(target);
        self.html.push(' ');
        self.html.push_str(data);
        self.html.push('>');
        Ok(())
    }
}

/// Appends `text` to `out` with the characters of editor.md §3.8 escaped.
///
/// - `text`: a text or an attribute value.
/// - `in_attribute`: whether it is an attribute value, in which `"` is
///   escaped too.
/// - `out`: where it is written.
fn escape(text: &str, in_attribute: bool, out: &mut String) {
    let mut rest = text;
    loop {
        let next = rest.char_indices().find_map(|(at, character)| {
            let reference = match character {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '\u{a0}' => "&nbsp;",
                '"' if in_attribute => "&quot;",
                _ => return None,
            };
            Some((at, at + character.len_utf8(), reference))
        });
        let Some((start, end, reference)) = next else {
            count_searched(rest.len());
            out.push_str(rest);
            return;
        };
        count_searched(end);
        out.push_str(&rest[..start]);
        out.push_str(reference);
        rest = &rest[end..];
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::domain::rich_text::report::parse_like_ammonia;
    use html5ever::serialize::{
        HtmlSerializer, Serialize as _, SerializeOpts, TraversalScope, serialize,
    };
    use proptest::prelude::*;

    /// Markup that reaches every branch of the writer: each kind of element,
    /// each attribute namespace, and every escaped character beside ones
    /// that share its first byte.
    #[rustfmt::skip]
    const PARTS: &[&str] = &[
        "<p>", "</p>", "<a href='/x?a=1&b=\"2\"'>", "</a>", "<strong>", "</strong>", "<br>", "<hr>",
        "<img src='/storage/uploads/a.jpg' alt='<§\u{a0}&nbsp;\">'>", "<input value=x>", "<wbr>",
        "<table>", "<tr>", "<td>", "</td>", "</table>", "<col>", "<pre>\n\n", "</pre>",
        "<iframe title='&amp;&lt;'>", "</iframe>", "<xmp>", "</xmp>", "<noscript>", "</noscript>",
        "<style>", "</style>", "<script>", "</script>", "<noembed>", "</noembed>", "<noframes>",
        "</noframes>", "<textarea>", "</textarea>", "<title>", "</title>", "<template>",
        "</template>", "<plaintext>", "<!-- & -->", "<?pi x?>", "<!doctype html>",
        "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink'>",
        "<use xlink:href='#a&b' xml:lang='hu'/>", "<style/>", "<foreignObject>", "</svg>",
        "<math>", "<mi>", "</math>", "<x:y z:w=1>", "</x:y>", "&", "&amp;", "&lt;", "&gt;", "<", ">",
        "\"", "'", "\u{a0}", "&nbsp;", "»", "§", "\u{80}", "Âà", "é", "ő", "€", "😀", " ", "\n", "x",
    ];

    /// Tag soup from [`PARTS`].
    pub(in crate::domain::rich_text) fn arb_soup() -> impl Strategy<Value = String> {
        prop::collection::vec(prop::sample::select(PARTS), 0..24).prop_map(|parts| parts.concat())
    }

    /// What [`HtmlWriter`] and what html5ever's serializer write for the tree
    /// of `html`.
    fn both(html: &str) -> (String, String) {
        let parsed = parse_like_ammonia(html);
        let root = parsed.root_element();
        let mut writer = HtmlWriter::default();
        root.serialize(&mut writer, TraversalScope::ChildrenOnly(None))
            .expect("the writer never fails");
        let mut expected = Vec::new();
        serialize(&mut expected, &root, SerializeOpts::default()).expect("a Vec never fails");
        let expected = String::from_utf8(expected).expect("html5ever writes UTF-8");
        (writer.into_html(), expected)
    }

    fn escaped(text: &str, in_attribute: bool) -> String {
        let mut out = String::new();
        escape(text, in_attribute, &mut out);
        out
    }

    #[test]
    fn only_the_characters_of_the_dialect_are_escaped() {
        let text = "a&b<c>d\u{a0}e\"f'g»§\u{80}é€😀";
        assert_eq!(
            escaped(text, false),
            "a&amp;b&lt;c&gt;d&nbsp;e\"f'g»§\u{80}é€😀"
        );
        assert_eq!(
            escaped(text, true),
            "a&amp;b&lt;c&gt;d&nbsp;e&quot;f'g»§\u{80}é€😀"
        );
        assert_eq!(escaped("", false), "");
    }

    #[test]
    fn every_part_is_written_as_html5ever_writes_it() {
        for part in PARTS {
            // Alone, and with text and an element that may land inside it.
            for html in [(*part).to_owned(), format!("{part}a&\u{a0}<b>\"c</b>")] {
                let (written, expected) = both(&html);
                assert_eq!(written, expected, "{html}");
            }
        }
    }

    #[test]
    fn every_kind_of_element_is_written_as_html5ever_writes_it() {
        /// The void elements, the raw-text ones, and some that are neither.
        #[rustfmt::skip]
        const NAMES: &[&str] = &[
            "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img",
            "input", "keygen", "link", "meta", "param", "source", "track", "wbr",
            "iframe", "noembed", "noframes", "noscript", "plaintext", "script", "style", "xmp",
            "command", "image", "isindex", "menuitem", "p", "svg", "template", "textarea", "title",
        ];

        /// Writes an element with a text in it, and a text after it.
        fn write(serializer: &mut impl Serializer, name: &QualName) -> io::Result<()> {
            serializer.start_elem(name.clone(), std::iter::empty())?;
            serializer.write_text("a&\u{a0}<")?;
            serializer.end_elem(name.clone())?;
            serializer.write_text("b&")
        }

        // The serializers are called directly, because a fragment's parse
        // drops some of these elements (`frame`) wherever they stand.
        for local in NAMES {
            // In SVG and MathML no name is void or raw.
            for namespace in [ns!(html), ns!(svg), ns!(mathml)] {
                let name = QualName::new(None, namespace, (*local).into());
                let mut writer = HtmlWriter::default();
                write(&mut writer, &name).expect("the writer never fails");
                let mut expected = HtmlSerializer::new(Vec::new(), SerializeOpts::default());
                write(&mut expected, &name).expect("a Vec never fails");
                let expected = String::from_utf8(expected.writer).expect("html5ever writes UTF-8");
                assert_eq!(writer.into_html(), expected, "{name:?}");
            }
        }
    }

    #[test]
    fn nodes_outside_a_fragments_tree_are_written_as_html5ever_writes_them() {
        // A fragment's parse drops a doctype and reads a processing
        // instruction as a comment, so no parsed tree reaches these two.
        let mut writer = HtmlWriter::with_capacity(64);
        writer.write_doctype("html").expect("never fails");
        writer
            .write_processing_instruction("php", "x")
            .expect("never fails");
        assert_eq!(writer.into_html(), "<!DOCTYPE html><?php x>");
    }

    proptest! {
        #[test]
        fn the_writer_agrees_with_html5ever(html in arb_soup()) {
            let (written, expected) = both(&html);
            prop_assert_eq!(written, expected);
        }

        #[test]
        fn each_byte_is_searched_once(text in "[a&<>\u{a0}§»\"é]{0,64}", in_attribute: bool) {
            let before = searched();
            escaped(&text, in_attribute);
            prop_assert_eq!(searched() - before, text.len());
        }
    }
}
