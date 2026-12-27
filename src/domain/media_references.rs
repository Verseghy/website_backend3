//! How a stored body names a file or a folder of the media library, so that
//! a rename or a move can say where it is named first (ADR 0015 §5,
//! "References": "the posts and pages whose content contains the file's
//! path, in raw or percent-encoded form"; parity FILE-01).
//!
//! A body names a library file by its address, `/storage/` and the file's
//! path below `media.root`, in an `href` or a `src`, on backend3's own host
//! or root-relative. Release 1 rewrites no link after a rename or a move, so
//! these names are what the editor is warned about before one.
//!
//! **The spellings a stored body can hold.** `posts.content` and
//! `pages.content` hold the sanitiser's output (editor.md §7; the imported
//! bodies are the normaliser's, which is the editor's fixed point too), so the
//! address is as the sanitiser writes it:
//!
//! - an `img[src]` is the `url` crate's serialisation of the path
//!   (`rich_text::url_rules::image_src`): a raw path comes out with the
//!   WHATWG path percent-encode set applied ([`Spelling::Whatwg`]), and an
//!   already encoded one keeps its escapes as they were written;
//! - an `a[href]` is kept as it was written (`url_rules::link_href`): raw, or
//!   encoded by whoever wrote it.
//!
//! The encoders that wrote the addresses there are few: the admin inserts
//! the address that the library answers, every byte but RFC 3986's
//! unreserved ones encoded (`storage_rules::library_file_url`, PHP's
//! `rawurlencode`, which the legacy file manager used too:
//! [`Spelling::Rfc3986`]); a browser and the sanitiser apply the WHATWG set;
//! JavaScript's `encodeURIComponent` keeps `!*'()` too
//! ([`Spelling::UriComponent`]); and a hand-written link may be raw
//! ([`Spelling::Raw`]). Each encoded spelling is looked for with upper-case
//! and with lower-case hexadecimal digits. Then the serialiser escapes `&`,
//! `<`, `>`, `"` and U+00A0 in an attribute value (editor.md §3.8,
//! `rich_text::serialize`), and so does every spelling here.
//!
//! **What is not found.** An address that mixes spellings (one character
//! encoded, the next of the same kind raw), a path-relative link
//! (`storage/uploads/…`, with or without a scheme in front, which resolves
//! against the page and so does not reach the file from most pages), and a
//! path in a body's text outside a link or an image. The warning is for the
//! editor; the activity log keeps the old and new path of every rename and
//! move (ADR 0011 §5), from which a link can be mended later.
//!
//! **Where a name ends.** A file's address ends with its link: the closing
//! `"` of the attribute (the serialiser always quotes with `"`), a `?` or a
//! `#`, so `a.doc` is not found in a link to `a.docx`. A folder's address is
//! followed by `/`, so its files' links are found and `uploads/a` is not
//! found in `uploads/ab`.
//!
//! **One look at a text for all entries.** [`EntryFinder`] says which of the
//! entries that somebody asked about a text names: it goes to each address of
//! the library in the text and compares what stands there with the spellings
//! of every entry. The model (`models::media_library::references`) hands it
//! every post and page, live and trashed, that holds such an address at all
//! ([`library_pattern`]), so a question about a hundred entries reads each
//! text once, as one about a single entry does.
//!
//! **A link** of a menu item, a home-page notice or a partner banner
//! (`menu_items.link`, `notices.link`, `banners.link`) may point at a
//! library file too, a downloadable form for example, in the same spellings
//! ([`Held::Link`]). The column holds the bare address, not HTML, so
//! nothing is escaped in it and a file's name also ends where the link ends.
//! It is listed and never refuses anything, as a post is (research: DECISIONS
//! R68 (D314) for the menu items, R81 (D366) for the others).
//!
//! **An event's description** (`events.description`) is plain text, in which
//! an address stands bare among words, in the same spellings
//! ([`Held::Text`]; R81 (D366)). Nothing closes it there as the `"` of an
//! attribute does, so a file's name ends at the end of the text, at a space
//! (a no-break one too), a tab or a line break, or at a mark that closes a
//! sentence, a quotation or a bracket; [`TEXT_MARKS`] lists them all. `a.pdf`
//! is found before the full stop of a sentence and before the full stops
//! typed for an ellipsis, and neither in `a.pdf.zip` nor in `a.pdfx`. Before
//! any other character, a rarer kind of space for example, it is not found. A
//! raw name with a space may go on after what looks like its end, as
//! `a.pdf (1).pdf` does after `a.pdf`: such an event is listed for both files,
//! which a warning may do.
//!
//! **Diáktoll issues and partner banners** name a file otherwise: a column
//! holds its path below `media.root`, byte for byte
//! (`super::library_refs`), so [`names_path`] compares paths and knows no
//! spelling. Such a record keeps its file where it is (R68 (D314), R70
//! (D332)), and the refusal names it as the admin shows it: an issue by its
//! date and title ([`issue_label`]), a banner by its place and alternative
//! text ([`banner_label`]).

use std::{borrow::Cow, collections::BTreeSet, fmt::Write as _};

use chrono::NaiveDate;
use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};

use super::{
    dishes::day_label,
    media_paths::UploadsPath,
    storage_rules::{SEGMENT, STORAGE_PREFIX},
    trash::Dependents,
};

/// What `encodeURIComponent` keeps: ASCII letters and digits and
/// `-_.!~*'()` (ECMAScript, "encodeURIComponent").
const URI_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// The WHATWG URL standard's path percent-encode set as the locked `url`
/// crate (2.5.9) applies it to a path: C0 controls, space, `"`, `#`, `<`,
/// `>`, `?`, `^`, `` ` ``, `{` and `}`; every byte of a non-ASCII character
/// too, and never `%`. `#` and `?` are in it here because a raw one would end
/// the path; a link that reaches such a file encodes them. A test holds this
/// set to the crate, whose set changed in 2.5.9 (`^`).
const WHATWG_PATH: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// One way of writing a path's address (the module documentation says where
/// each comes from).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spelling {
    /// The path as the volume has it, nothing encoded.
    Raw,
    /// Every byte but RFC 3986's unreserved ones (`A-Z a-z 0-9 - . _ ~`)
    /// encoded: the admin's, and the legacy file manager's.
    Rfc3986,
    /// The WHATWG path percent-encode set: a browser's, and the sanitiser's
    /// for a raw image address.
    Whatwg,
    /// JavaScript's `encodeURIComponent`.
    UriComponent,
}

impl Spelling {
    /// Every spelling, in the order in which [`spellings`] lists them.
    pub const ALL: [Self; 4] = [Self::Raw, Self::Rfc3986, Self::Whatwg, Self::UriComponent];

    /// The characters it encodes, or `None` for [`Spelling::Raw`].
    const fn set(self) -> Option<&'static AsciiSet> {
        match self {
            Self::Raw => None,
            Self::Rfc3986 => Some(SEGMENT),
            Self::Whatwg => Some(WHATWG_PATH),
            Self::UriComponent => Some(URI_COMPONENT),
        }
    }
}

/// The case of the hexadecimal digits of an escape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HexCase {
    /// `%C3%A9`, as every encoder named here writes it.
    Upper,
    /// `%c3%a9`, as a hand-written address may.
    Lower,
}

/// `text` with the characters of `set` percent-encoded as UTF-8, with hex
/// digits in `case`.
///
/// - `text`: one path segment.
/// - `set`: the ASCII characters to encode; every non-ASCII one is encoded.
/// - `case`: the case of the hex digits.
fn encode(text: &str, set: &'static AsciiSet, case: HexCase) -> String {
    let mut out = String::with_capacity(text.len());
    let mut buffer = [0; 4];
    for character in text.chars() {
        let character = character.encode_utf8(&mut buffer);
        // The crate encodes a character whole or not at all, and its own
        // output is upper-case.
        let encoded: Cow<'_, str> = utf8_percent_encode(character, set).into();
        if encoded == *character {
            out.push_str(character);
        } else {
            for byte in character.bytes() {
                // Writing into a `String` cannot fail.
                let _ = match case {
                    HexCase::Upper => write!(out, "%{byte:02X}"),
                    HexCase::Lower => write!(out, "%{byte:02x}"),
                };
            }
        }
    }
    out
}

/// `text` as the serialiser writes it in an attribute value: `&`, `<`, `>`,
/// `"` and U+00A0 as character references (editor.md §3.8).
///
/// - `text`: an address.
#[must_use]
pub fn attribute_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            character => out.push(character),
        }
    }
    out
}

/// The address of `path`, `/storage/` and the path, in `spelling` with hex
/// digits in `case`, before any HTML escape.
///
/// - `path`: a path of the library.
/// - `spelling`: how its segments are written.
/// - `case`: the case of the hex digits; [`Spelling::Raw`] has none.
#[must_use]
pub fn address(path: &UploadsPath, spelling: Spelling, case: HexCase) -> String {
    let mut address = STORAGE_PREFIX.to_owned();
    for segment in path.segments() {
        address.push('/');
        match spelling.set() {
            None => address.push_str(segment),
            Some(set) => address.push_str(&encode(segment, set, case)),
        }
    }
    address
}

/// How a column holds an address, which decides how the address is written
/// there and where a file's name ends (the module documentation says why).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Held {
    /// In the HTML of a post's or a page's body, as an attribute's value.
    Body,
    /// As the whole link of a menu item, a notice or a partner banner.
    Link,
    /// Among the words of a plain text, an event's description.
    Text,
}

impl Held {
    /// Every way, in the order of the declaration.
    pub const ALL: [Self; 3] = [Self::Body, Self::Link, Self::Text];

    /// `address` as such a column holds it.
    ///
    /// - `address`: what [`address`] gives.
    fn written(self, address: String) -> String {
        match self {
            Self::Body => attribute_text(&address),
            Self::Link | Self::Text => address,
        }
    }

    /// Whether an entry's name ends where `rest` starts; otherwise the
    /// address is another entry's, whose name only starts with this one's.
    ///
    /// - `named`: whether the entry is a file or a folder.
    /// - `rest`: what follows the entry's address in the column.
    fn ends_name(self, named: Named, rest: &str) -> bool {
        match (named, self) {
            (Named::Folder, _) => rest.starts_with('/'),
            (Named::File, Self::Body) => rest.starts_with(['"', '?', '#']),
            (Named::File, Self::Link) => rest.is_empty() || rest.starts_with(['?', '#']),
            (Named::File, Self::Text) => {
                let after_stop = rest.strip_prefix('.').unwrap_or(rest);
                after_stop.is_empty()
                    || after_stop.starts_with(TEXT_MARKS)
                    // Two full stops start an ellipsis typed as full stops,
                    // and no file extension.
                    || rest.starts_with("..")
            }
        }
    }
}

/// Every distinct spelling of the address of `path` as a column may hold it
/// (the module documentation lists them), in the order of [`Spelling::ALL`],
/// upper-case before lower-case.
///
/// - `path`: a path of the library.
/// - `held`: how the column holds an address.
#[must_use]
pub fn spellings(path: &UploadsPath, held: Held) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for spelling in Spelling::ALL {
        for case in [HexCase::Upper, HexCase::Lower] {
            let text = held.written(address(path, spelling, case));
            if !found.contains(&text) {
                found.push(text);
            }
        }
    }
    found
}

/// What the looked-for path is, which decides where its name may end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Named {
    /// A file: its address ends with the link, or with the word in a text.
    File,
    /// A folder: its address is followed by `/` and a file's name.
    Folder,
}

/// What closes a file's address in a plain text: a space, a line break, a tab
/// or a no-break space, the start of a query or a fragment, and the marks that
/// end a clause, a quotation or a bracket. The quotation marks are those that
/// close „…”, „…“, »…«, «…», ‘…’ and ‚…‘, and the straight ones. A full stop is
/// not one of them, since a file's name may hold one: the text must end or
/// one of these must stand after it (`Held::ends_name`).
const TEXT_MARKS: [char; 25] = [
    ' ', '\n', '\r', '\t', '\u{a0}', '?', '#', ',', ';', ':', '!', '…', '"', '”', '“', '»', '«',
    '\'', '’', '‘', ')', ']', '}', '<', '>',
];

/// What the address of every library file starts with. `uploads` has one
/// spelling, so an address in any spelling does.
fn library_address() -> String {
    format!("{STORAGE_PREFIX}/{}", UploadsPath::root())
}

/// The SQL `LIKE` pattern of every text that holds an address of the library:
/// a text without one names no entry, so the model reads none of those from
/// the database ([`EntryFinder`] finds nothing in them). It holds no
/// character that `LIKE` reads otherwise.
#[must_use]
pub fn library_pattern() -> String {
    format!("%{}/%", library_address())
}

/// One spelling of the address of an entry that [`EntryFinder`] looks for.
#[derive(Debug, Clone)]
struct EntryAddress {
    /// The address, as the column holds it.
    text: String,
    /// Whether the entry is a file or a folder.
    named: Named,
    /// The entry's index in the question.
    entry: usize,
}

/// Which of the asked entries a text names: the one rule behind the admin's
/// list, for one entry and for many.
///
/// A text is gone through once, from one address of the library to the next,
/// and only there compared with every spelling of every entry. One address
/// can name several entries, a file and the folders above it for example, and
/// so can one spelling: `a%20b.pdf` is the raw name of one file and the
/// encoded name of another.
#[derive(Debug, Clone)]
pub struct EntryFinder {
    /// How the texts hold an address.
    held: Held,
    /// What every address starts with (`library_address`).
    start: String,
    /// The spellings of all entries.
    addresses: Vec<EntryAddress>,
}

impl EntryFinder {
    /// A finder for the texts of one kind of column.
    ///
    /// - `held`: how the column holds an address.
    /// - `entries`: the paths asked about, each below `uploads/`, and what
    ///   each is; one may be there twice.
    #[must_use]
    pub fn new(held: Held, entries: &[(UploadsPath, Named)]) -> Self {
        let addresses = entries
            .iter()
            .enumerate()
            .flat_map(|(entry, (path, named))| {
                spellings(path, held)
                    .into_iter()
                    .map(move |text| EntryAddress {
                        text,
                        named: *named,
                        entry,
                    })
            })
            .collect();
        Self {
            held,
            start: library_address(),
            addresses,
        }
    }

    /// The entries that `text` names, as indexes of the entries given to
    /// [`EntryFinder::new`].
    ///
    /// - `text`: a value of the column.
    #[must_use]
    pub fn named_in(&self, text: &str) -> BTreeSet<usize> {
        let mut found = BTreeSet::new();
        // `match_indices` gives matches that do not overlap, and this text
        // cannot overlap itself, so these are all of them.
        for (at, _) in text.match_indices(&self.start) {
            let here = &text[at..];
            found.extend(
                self.addresses
                    .iter()
                    .filter(|address| {
                        here.strip_prefix(address.text.as_str())
                            .is_some_and(|rest| self.held.ends_name(address.named, rest))
                    })
                    .map(|address| address.entry),
            );
        }
        found
    }
}

/// `text` with `LIKE`'s wildcards and its escape character escaped by `\`,
/// the escape character that the model gives its `LIKE`.
///
/// - `text`: a literal.
#[must_use]
pub fn like_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

/// The SQL `LIKE` pattern, with `\` as its escape character, of the stored
/// paths below `path`: with an equal path, what [`names_path`] accepts.
///
/// - `path`: a path of the library.
#[must_use]
pub fn below_pattern(path: &UploadsPath) -> String {
    format!("{}/%", like_literal(path.as_str()))
}

/// Whether a record's stored path of a library file is `path`, or lies
/// below it when `path` is a folder.
///
/// - `stored`: the column's value, a path below `media.root`.
/// - `path`: the entry that is to be renamed, moved or deleted.
#[must_use]
pub fn names_path(stored: &str, path: &UploadsPath) -> bool {
    stored
        .strip_prefix(path.as_str())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// A Diáktoll issue as a refusal names it: its date, as the admin writes one
/// (ADR 0021 §5), and its title, `2026. 12. 14. „Téli szám”`.
///
/// - `date`: the issue's calendar day.
/// - `title`: its title.
#[must_use]
pub fn issue_label(date: NaiveDate, title: &str) -> String {
    format!("{} „{title}”", day_label(date))
}

/// A partner banner as a refusal names it: its place, as the banners' list
/// shows it, and its alternative text, `2. „Példa Kft.”`.
///
/// - `place`: its place from 1; `None` for a banner in the trash, which has
///   none in the list: the one it had may be a live banner's by now.
/// - `alt`: its alternative text.
#[must_use]
pub fn banner_label(place: Option<i64>, alt: &str) -> String {
    match place {
        Some(place) => format!("{place}. „{alt}”"),
        None => format!("„{alt}”"),
    }
}

/// The labels of the records in the way as the placeholder of a Hungarian
/// message shows them: joined by `; `, since a label may hold a comma, with
/// `; …` at the end when there are more records than labels.
///
/// - `records`: the [`issue_label`]s or [`banner_label`]s, and how many
///   records there are.
#[must_use]
pub fn listed_records(records: &Dependents) -> String {
    let mut parts: Vec<&str> = records.names.iter().map(String::as_str).collect();
    if usize::try_from(records.total).is_ok_and(|total| total > records.names.len()) {
        parts.push("…");
    }
    parts.join("; ")
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use url::Url;

    use super::*;
    use crate::domain::rich_text::{policy::SanitizePolicy, sanitize::Sanitizer};

    /// The checked path `text`.
    fn path(text: &str) -> UploadsPath {
        UploadsPath::parse(text).expect(text)
    }

    /// Whether `text`, a value of a column that holds addresses as `held`
    /// says, names `path`.
    fn names(held: Held, path: &UploadsPath, named: Named, text: &str) -> bool {
        let found = EntryFinder::new(held, &[(path.clone(), named)]).named_in(text);
        !found.is_empty()
    }

    /// The sanitiser of content-v1, as every admin write uses it.
    fn sanitizer() -> Sanitizer {
        Sanitizer::new(SanitizePolicy::content_v1()).expect("the policy is valid")
    }

    #[test]
    fn each_spelling_of_a_name_with_every_kind_of_character() {
        let path = path("uploads/Képek [PR] (1)/100% a&b ^.jpg");
        for (spelling, upper, lower) in [
            (
                Spelling::Raw,
                "/storage/uploads/Képek [PR] (1)/100% a&b ^.jpg",
                "/storage/uploads/Képek [PR] (1)/100% a&b ^.jpg",
            ),
            (
                Spelling::Rfc3986,
                "/storage/uploads/K%C3%A9pek%20%5BPR%5D%20%281%29/100%25%20a%26b%20%5E.jpg",
                "/storage/uploads/K%c3%a9pek%20%5bPR%5d%20%281%29/100%25%20a%26b%20%5e.jpg",
            ),
            (
                Spelling::Whatwg,
                "/storage/uploads/K%C3%A9pek%20[PR]%20(1)/100%%20a&b%20%5E.jpg",
                "/storage/uploads/K%c3%a9pek%20[PR]%20(1)/100%%20a&b%20%5e.jpg",
            ),
            (
                Spelling::UriComponent,
                "/storage/uploads/K%C3%A9pek%20%5BPR%5D%20(1)/100%25%20a%26b%20%5E.jpg",
                "/storage/uploads/K%c3%a9pek%20%5bPR%5d%20(1)/100%25%20a%26b%20%5e.jpg",
            ),
        ] {
            assert_eq!(
                address(&path, spelling, HexCase::Upper),
                upper,
                "{spelling:?}"
            );
            assert_eq!(
                address(&path, spelling, HexCase::Lower),
                lower,
                "{spelling:?}"
            );
        }
        // As the HTML holds them: the `&` of the raw and WHATWG ones escaped.
        assert_eq!(
            spellings(&path, Held::Body),
            [
                "/storage/uploads/Képek [PR] (1)/100% a&amp;b ^.jpg",
                "/storage/uploads/K%C3%A9pek%20%5BPR%5D%20%281%29/100%25%20a%26b%20%5E.jpg",
                "/storage/uploads/K%c3%a9pek%20%5bPR%5d%20%281%29/100%25%20a%26b%20%5e.jpg",
                "/storage/uploads/K%C3%A9pek%20[PR]%20(1)/100%%20a&amp;b%20%5E.jpg",
                "/storage/uploads/K%c3%a9pek%20[PR]%20(1)/100%%20a&amp;b%20%5e.jpg",
                "/storage/uploads/K%C3%A9pek%20%5BPR%5D%20(1)/100%25%20a%26b%20%5E.jpg",
                "/storage/uploads/K%c3%a9pek%20%5bPR%5d%20(1)/100%25%20a%26b%20%5e.jpg",
            ]
        );
        // A link and a plain text hold no HTML, so nothing is escaped there.
        for held in [Held::Link, Held::Text] {
            let bare = spellings(&path, held);
            assert_eq!(bare.len(), 7, "{held:?}");
            assert_eq!(
                bare[0], "/storage/uploads/Képek [PR] (1)/100% a&b ^.jpg",
                "{held:?}"
            );
            assert!(!bare.iter().any(|text| text.contains("&amp;")), "{held:?}");
        }
    }

    #[test]
    fn a_plain_name_has_one_spelling() {
        for held in Held::ALL {
            assert_eq!(
                spellings(&path("uploads/docs/terv-2026_v2.pdf"), held),
                ["/storage/uploads/docs/terv-2026_v2.pdf"],
                "{held:?}"
            );
        }
        assert_eq!(library_pattern(), "%/storage/uploads/%");
    }

    #[test]
    fn the_admins_spelling_is_the_one_the_library_answers() {
        let path = path("uploads/posts/Kép 1 (új).jpg");
        assert_eq!(
            address(&path, Spelling::Rfc3986, HexCase::Upper),
            crate::domain::storage_rules::library_file_url(&path)
        );
    }

    #[test]
    fn the_attribute_escapes_are_the_serialisers() {
        assert_eq!(
            attribute_text("a&b<c>d\"e\u{a0}f'g"),
            "a&amp;b&lt;c&gt;d&quot;e&nbsp;f'g"
        );
        assert_eq!(like_literal("100%_a\\b"), "100\\%\\_a\\\\b");
    }

    #[test]
    fn a_file_is_not_found_in_a_longer_name_and_a_folder_not_in_a_longer_folder() {
        let file = path("uploads/a.doc");
        for (body, named) in [
            (r#"<a href="/storage/uploads/a.doc">x</a>"#, true),
            (r#"<a href="/storage/uploads/a.doc#page=2">x</a>"#, true),
            (r#"<a href="/storage/uploads/a.doc?v=1">x</a>"#, true),
            // The same path with the page's scheme in front of it.
            (r#"<a href="https:/storage/uploads/a.doc">x</a>"#, true),
            (r#"<a href="/storage/uploads/a.docx">x</a>"#, false),
            (r#"<a href="/storage/uploads/a.doc/b.pdf">x</a>"#, false),
            (r#"<a href="/storage/uploads/b/a.doc">x</a>"#, false),
            (r#"<a href="/storage/uploads/A.doc">x</a>"#, false),
            // A body's text outside a link, whose end nothing marks.
            ("<p>/storage/uploads/a.doc</p>", false),
            ("<p>/storage/uploads/a.doc", false),
        ] {
            assert_eq!(names(Held::Body, &file, Named::File, body), named, "{body}");
        }
        let folder = path("uploads/a");
        for (body, named) in [
            (r#"<img src="/storage/uploads/a/b.jpg" alt="">"#, true),
            (
                r#"<a href="https://verseghy-gimnazium.net/storage/uploads/a/c/d.pdf">x</a>"#,
                true,
            ),
            (r#"<a href="/storage/uploads/ab/c.pdf">x</a>"#, false),
            (r#"<a href="/storage/uploads/a">x</a>"#, false),
        ] {
            assert_eq!(
                names(Held::Body, &folder, Named::Folder, body),
                named,
                "{body}"
            );
        }
    }

    #[test]
    fn one_look_at_a_text_finds_each_asked_entry_that_it_names() {
        let entries = [
            (path("uploads/docs/a b.pdf"), Named::File),
            (path("uploads/docs"), Named::Folder),
            // Its raw name is how the first one is encoded.
            (path("uploads/docs/a%20b.pdf"), Named::File),
            // Its name starts the first one's.
            (path("uploads/docs/a"), Named::File),
            (path("uploads/other"), Named::Folder),
            // The first one again.
            (path("uploads/docs/a b.pdf"), Named::File),
        ];
        let found = |held, text: &str| -> Vec<usize> {
            EntryFinder::new(held, &entries)
                .named_in(text)
                .into_iter()
                .collect()
        };
        assert_eq!(
            found(
                Held::Body,
                r#"<a href="/storage/uploads/docs/a%20b.pdf">x</a>"#
            ),
            [0, 1, 2, 5]
        );
        assert_eq!(
            found(
                Held::Body,
                r#"<a href="/storage/uploads/docs/a b.pdf">x</a>"#
            ),
            [0, 1, 5]
        );
        // Several addresses in one text, the second one right behind another
        // start.
        assert_eq!(
            found(
                Held::Body,
                r#"<a href="/storage/uploads/docs/a?v=1">x</a><img src="/storage/uploads/storage/uploads/other/b.jpg">"#
            ),
            [1, 3, 4]
        );
        assert_eq!(found(Held::Link, "/storage/uploads/docs/a"), [1, 3]);
        assert_eq!(
            found(
                Held::Text,
                "Lap: /storage/uploads/docs/a. Képek: /storage/uploads/other/b.jpg"
            ),
            [1, 3, 4]
        );
        for held in Held::ALL {
            for text in [
                "",
                "/storage/uploads",
                "/storage/uploads/",
                "uploads/docs/a",
            ] {
                assert!(found(held, text).is_empty(), "{held:?}: {text}");
            }
            assert!(
                EntryFinder::new(held, &[])
                    .named_in(r#"<a href="/storage/uploads/docs/a">x</a>"#)
                    .is_empty(),
                "{held:?}"
            );
        }
    }

    /// The `url` crate's own serialisation of a raw path, `?` and `#` given
    /// encoded, since raw they would end it.
    fn url_crate_spelling(path: &UploadsPath) -> String {
        let raw = format!("{STORAGE_PREFIX}/{path}")
            .replace('?', "%3F")
            .replace('#', "%23");
        Url::parse("https://same-origin.invalid/")
            .and_then(|base| base.join(&raw))
            .expect("a path joins")
            .path()
            .to_owned()
    }

    #[test]
    fn the_whatwg_set_is_the_url_crates() {
        // Every printable ASCII character but `/`, `\` and `.`-led names,
        // which no path segment holds, and some that are not ASCII.
        let printable: String = (0x20_u8..0x7f)
            .map(char::from)
            .filter(|character| !matches!(character, '/' | '\\'))
            .collect();
        let path = path(&format!("uploads/a{printable}é😀\u{a0}"));
        assert_eq!(
            address(&path, Spelling::Whatwg, HexCase::Upper),
            url_crate_spelling(&path)
        );
    }

    /// A body that links to and shows `address`, before the sanitiser.
    fn body(address: &str) -> String {
        format!(
            "<p><a href=\"{address}\">Meghívó</a></p><p><img src=\"{address}\" alt=\"Kép\"></p>"
        )
    }

    #[test]
    fn every_spelling_survives_the_sanitiser_and_is_found() {
        let sanitizer = sanitizer();
        let path = path("uploads/Képek [PR] (1)/a&b c^.jpg");
        let named = |text: &str| names(Held::Body, &path, Named::File, text);
        for spelling in Spelling::ALL {
            for case in [HexCase::Upper, HexCase::Lower] {
                let written = address(&path, spelling, case);
                // As the editor or an importer sends it: the attribute escaped.
                let stored = sanitizer
                    .sanitize(&body(&attribute_text(&written)))
                    .expect("sanitised")
                    .html;
                assert!(
                    stored.as_str().contains("<a href") && stored.as_str().contains("<img"),
                    "{spelling:?}: {stored}"
                );
                assert!(named(stored.as_str()), "{spelling:?} {case:?}: {stored}");
                // A link on the own host too.
                let absolute = format!("https://verseghy-gimnazium.net{written}");
                let stored = sanitizer
                    .sanitize(&format!(
                        "<p><a href=\"{}\">Meghívó</a></p>",
                        attribute_text(&absolute)
                    ))
                    .expect("sanitised")
                    .html;
                assert!(named(stored.as_str()), "{spelling:?}: {stored}");
            }
        }
        // The folder of the same file, in every spelling.
        let folder = path.parent().expect("a folder");
        for spelling in Spelling::ALL {
            let stored = sanitizer
                .sanitize(&body(&attribute_text(&address(
                    &path,
                    spelling,
                    HexCase::Upper,
                ))))
                .expect("sanitised")
                .html;
            assert!(
                names(Held::Body, &folder, Named::Folder, stored.as_str()),
                "{spelling:?}: {stored}"
            );
        }
    }

    #[test]
    fn a_menu_link_names_a_file_to_its_end_and_a_folder_before_a_slash() {
        let file = path("uploads/docs/a&b_1.doc");
        let file = |link: &str| names(Held::Link, &file, Named::File, link);
        for link in [
            "/storage/uploads/docs/a&b_1.doc",
            "/storage/uploads/docs/a%26b_1.doc",
            "/storage/uploads/docs/a&b_1.doc?v=2",
            "/storage/uploads/docs/a%26b_1.doc#page=3",
            "https://verseghy-gimnazium.net/storage/uploads/docs/a&b_1.doc",
        ] {
            assert!(file(link), "{link}");
        }
        for link in [
            "/storage/uploads/docs/a&b_1.docx",
            "/storage/uploads/docs/a&bX1.doc",
            "/storage/uploads/docs/a&amp;b_1.doc",
            "/storage/uploads/a&b_1.doc",
            "/docs/a&b_1.doc",
            "/",
        ] {
            assert!(!file(link), "{link}");
        }
        let folder = path("uploads/docs");
        let folder = |link: &str| names(Held::Link, &folder, Named::Folder, link);
        assert!(folder("/storage/uploads/docs/b/c.pdf"));
        for link in ["/storage/uploads/docs", "/storage/uploads/docs2/a.pdf"] {
            assert!(!folder(link), "{link}");
        }
    }

    /// Every mark after which a plain text may go on, written out here and not
    /// read from [`TEXT_MARKS`], so that a mark lost there fails the tests.
    const CLOSING_MARKS: [&str; 25] = [
        " ", "\n", "\r", "\t", "\u{a0}", "?", "#", ",", ";", ":", "!", "…", "\"", "”", "“", "»",
        "«", "'", "’", "‘", ")", "]", "}", "<", ">",
    ];

    #[test]
    fn a_text_may_go_on_after_a_mark_or_the_full_stop_of_a_sentence() {
        let file = path("uploads/a.pdf");
        let file = |text: &str| names(Held::Text, &file, Named::File, text);
        for mark in CLOSING_MARKS {
            for stop in ["", "."] {
                for after in ["", "és más"] {
                    let text = format!("Lap: /storage/uploads/a.pdf{stop}{mark}{after}");
                    assert!(file(&text), "{text:?}");
                }
            }
        }
        for rest in ["", ".", "..", "...", "... és más", "...)"] {
            let text = format!("Lap: /storage/uploads/a.pdf{rest}");
            assert!(file(&text), "{text:?}");
        }
        // Nothing else is an end: neither another character nor a full stop
        // that another character follows.
        for other in (0..=0x2fff_u32).filter_map(char::from_u32) {
            let mark = CLOSING_MARKS.contains(&other.to_string().as_str());
            for stop in ["", "."] {
                let text = format!("Lap: /storage/uploads/a.pdf{stop}{other}");
                assert_eq!(file(&text), mark || other == '.', "{text:?}");
            }
        }
    }

    #[test]
    fn a_text_names_a_file_among_words_and_a_folder_before_a_slash() {
        let file = path("uploads/docs/a&b_1.doc");
        let file = |text: &str| names(Held::Text, &file, Named::File, text);
        for text in [
            "/storage/uploads/docs/a&b_1.doc",
            "Jelentkezési lap: /storage/uploads/docs/a%26b_1.doc",
            "A lap (https://verseghy-gimnazium.net/storage/uploads/docs/a&b_1.doc) kitöltve.",
            "Innen: „/storage/uploads/docs/a&b_1.doc”, a portán.",
            "Lap: /storage/uploads/docs/a&b_1.doc\nHatáridő: péntek",
            "Lap: /storage/uploads/docs/a&b_1.doc\r\nHatáridő: péntek",
            "Lap: /storage/uploads/docs/a&b_1.doc.",
            "Lap: /storage/uploads/docs/a&b_1.doc. Határidő: péntek",
            "(Lap: /storage/uploads/docs/a&b_1.doc.)",
            "Lap: /storage/uploads/docs/a&b_1.doc?v=2 és más",
            "Lap: /storage/uploads/docs/a&b_1.doc#page=3",
        ] {
            assert!(file(text), "{text}");
        }
        for text in [
            "Lap: /storage/uploads/docs/a&b_1.docx",
            "Lap: /storage/uploads/docs/a&b_1.doc.zip",
            "Lap: /storage/uploads/docs/a&b_1.doc-2",
            "Lap: /storage/uploads/docs/a&bX1.doc",
            "Lap: /storage/uploads/a&b_1.doc",
            "Lap: a&b_1.doc",
        ] {
            assert!(!file(text), "{text}");
        }
        let folder = path("uploads/docs");
        let folder = |text: &str| names(Held::Text, &folder, Named::Folder, text);
        assert!(folder("Lap: /storage/uploads/docs/b/c.pdf, péntekig"));
        assert!(!folder("/storage/uploads/docs2/a.pdf"));
        assert!(!folder("Minden itt: /storage/uploads/docs."));
    }

    #[test]
    fn a_stored_path_is_the_entrys_or_below_it() {
        let folder = path("uploads/diaktoll/2021_osz");
        for (stored, named) in [
            ("uploads/diaktoll/2021_osz", true),
            ("uploads/diaktoll/2021_osz/borito.jpg", true),
            ("uploads/diaktoll/2021_osz.pdf", false),
            ("uploads/diaktoll/2021_osz2/borito.jpg", false),
            ("uploads/diaktoll", false),
            ("Uploads/diaktoll/2021_osz", false),
            ("", false),
        ] {
            assert_eq!(names_path(stored, &folder), named, "{stored}");
        }
        assert_eq!(below_pattern(&folder), "uploads/diaktoll/2021\\_osz/%");
    }

    #[test]
    fn a_refusal_names_an_issue_by_its_date_and_a_banner_by_its_place() {
        let day = NaiveDate::from_ymd_opt(2026, 3, 1).expect("a date");
        assert_eq!(
            issue_label(day, "Tavaszi szám"),
            "2026. 03. 01. „Tavaszi szám”"
        );
        assert_eq!(banner_label(Some(2), "Példa Kft."), "2. „Példa Kft.”");
        assert_eq!(banner_label(None, "Példa Kft."), "„Példa Kft.”");
        let records = |total: i64, names: &[&str]| Dependents {
            total,
            names: names.iter().map(|&name| name.to_owned()).collect(),
        };
        assert_eq!(listed_records(&records(1, &["1. „A, B”"])), "1. „A, B”");
        assert_eq!(
            listed_records(&records(3, &["1. „A, B”", "„C”"])),
            "1. „A, B”; „C”; …"
        );
    }

    /// A segment of a name as editors write them: letters with accents,
    /// spaces, brackets and the characters that the encoders disagree on.
    fn segment() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9áéíóöőúüűÁÉŐŰ \\[\\]()!*'&^%+;,=@$~_-]{1,12}"
            .prop_filter("a plain segment", |segment| {
                !segment.starts_with('.') && !segment.trim().is_empty()
            })
    }

    proptest! {
        #[test]
        fn a_sanitised_body_that_links_a_file_in_any_spelling_names_it(
            folders in proptest::collection::vec(segment(), 0..3),
            stem in segment(),
            spelling in proptest::sample::select(Spelling::ALL.to_vec()),
            lower in any::<bool>(),
        ) {
            let text = std::iter::once("uploads".to_owned())
                .chain(folders)
                .chain(std::iter::once(format!("{stem}.pdf")))
                .collect::<Vec<_>>()
                .join("/");
            let Ok(path) = UploadsPath::parse(&text) else { return Ok(()); };
            let case = if lower { HexCase::Lower } else { HexCase::Upper };
            let written = attribute_text(&address(&path, spelling, case));
            let stored = sanitizer()
                .sanitize(&format!("<p><a href=\"{written}\">x</a></p>"))
                .expect("sanitised")
                .html;
            prop_assert!(names(Held::Body, &path, Named::File, stored.as_str()), "{}", stored);
            if let Some(parent) = path.parent().filter(|parent| *parent != UploadsPath::root()) {
                prop_assert!(names(Held::Body, &parent, Named::Folder, stored.as_str()));
            }
            // Never in a file whose name the path's name starts.
            let longer = UploadsPath::parse(&format!("{text}x")).expect("still a path");
            prop_assert!(!names(Held::Body, &longer, Named::File, stored.as_str()));
        }

        #[test]
        fn every_spelling_is_an_address_of_the_library_and_there_once(
            folders in proptest::collection::vec(segment(), 0..3),
            name in segment(),
            held in proptest::sample::select(Held::ALL.to_vec()),
        ) {
            let text = std::iter::once("uploads".to_owned())
                .chain(folders)
                .chain(std::iter::once(name))
                .collect::<Vec<_>>()
                .join("/");
            let Ok(path) = UploadsPath::parse(&text) else { return Ok(()); };
            let spellings = spellings(&path, held);
            prop_assert!(!spellings.is_empty() && spellings.len() <= 7);
            let distinct: BTreeSet<&String> = spellings.iter().collect();
            prop_assert_eq!(distinct.len(), spellings.len());
            // So `library_pattern` keeps no text back that names an entry.
            let library = library_pattern();
            for spelling in &spellings {
                prop_assert!(spelling.starts_with(library.trim_matches('%')), "{}", spelling);
            }
        }

        #[test]
        fn a_question_about_many_entries_is_one_about_each(
            names_asked in proptest::collection::vec((segment(), any::<bool>()), 1..8),
            written in proptest::collection::vec(
                (
                    any::<proptest::sample::Index>(),
                    proptest::sample::select(Spelling::ALL.to_vec()),
                    proptest::sample::select(vec!["", "\"", "?v=1", "/b.pdf", ".", "x", " és "]),
                ),
                0..6,
            ),
            held in proptest::sample::select(Held::ALL.to_vec()),
        ) {
            let entries: Vec<(UploadsPath, Named)> = names_asked
                .iter()
                .filter_map(|(name, folder)| {
                    let named = if *folder { Named::Folder } else { Named::File };
                    Some((UploadsPath::parse(&format!("uploads/{name}")).ok()?, named))
                })
                .collect();
            if entries.is_empty() { return Ok(()); }
            let text = written
                .iter()
                .map(|(which, spelling, end)| {
                    let (path, _) = which.get(&entries);
                    held.written(address(path, *spelling, HexCase::Upper)) + *end
                })
                .collect::<Vec<_>>()
                .concat();
            let one_by_one: BTreeSet<usize> = entries
                .iter()
                .enumerate()
                .filter(|(_, (path, named))| names(held, path, *named, &text))
                .map(|(index, _)| index)
                .collect();
            prop_assert_eq!(EntryFinder::new(held, &entries).named_in(&text), one_by_one);
        }
    }

    proptest! {
        #[test]
        fn a_menu_link_in_any_spelling_names_its_file_and_its_folder(
            folder in segment(),
            stem in segment(),
            spelling in proptest::sample::select(Spelling::ALL.to_vec()),
            lower in any::<bool>(),
            end in proptest::sample::select(vec!["", "?v=1", "#page=2"]),
        ) {
            let text = format!("uploads/{folder}/{stem}.pdf");
            let Ok(path) = UploadsPath::parse(&text) else { return Ok(()); };
            let case = if lower { HexCase::Lower } else { HexCase::Upper };
            let link = format!("{}{end}", address(&path, spelling, case));
            prop_assert!(names(Held::Link, &path, Named::File, &link), "{}", link);
            let parent = path.parent().expect("a folder");
            prop_assert!(names(Held::Link, &parent, Named::Folder, &link), "{}", link);
            let longer = UploadsPath::parse(&format!("{text}x")).expect("still a path");
            prop_assert!(!names(Held::Link, &longer, Named::File, &link), "{}", link);
        }

        #[test]
        fn a_text_with_an_address_in_any_spelling_names_its_file_and_its_folder(
            folder in segment(),
            stem in segment(),
            spelling in proptest::sample::select(Spelling::ALL.to_vec()),
            lower in any::<bool>(),
            before in "[a-zA-Zéő:(„ ]{0,12}",
            stop in proptest::sample::select(vec!["", "."]),
            mark in proptest::option::weighted(
                0.9,
                proptest::sample::select(CLOSING_MARKS.to_vec()),
            ),
            after in "[a-zA-Zéő.,_% ]{0,12}",
        ) {
            let name = format!("uploads/{folder}/{stem}.pdf");
            let Ok(path) = UploadsPath::parse(&name) else { return Ok(()); };
            let case = if lower { HexCase::Lower } else { HexCase::Upper };
            let written = address(&path, spelling, case);
            // Words may follow a mark; without one the text ends there.
            let rest = mark.map_or_else(
                || stop.to_owned(),
                |mark| format!("{stop}{mark}{after}"),
            );
            let text = format!("{before}{written}{rest}");
            prop_assert!(names(Held::Text, &path, Named::File, &text), "{}", text);
            let parent = path.parent().expect("a folder");
            prop_assert!(names(Held::Text, &parent, Named::Folder, &text), "{}", text);
            // A name that goes on is another file's.
            let longer = format!("{before}{written}x{rest}");
            prop_assert!(!names(Held::Text, &path, Named::File, &longer), "{}", longer);
        }

        #[test]
        fn a_path_is_named_by_itself_and_by_every_path_below_it_only(
            folder in segment(),
            name in segment(),
        ) {
            let text = format!("uploads/{folder}/{name}");
            let Ok(path) = UploadsPath::parse(&text) else { return Ok(()); };
            let parent = path.parent().expect("a folder");
            prop_assert!(names_path(&text, &path) && names_path(&text, &parent));
            prop_assert!(!names_path(parent.as_str(), &path));
            let sibling = format!("{text}x");
            prop_assert!(!names_path(&sibling, &path));
            // The SQL pattern beside the equality agrees.
            let below = [below_pattern(&parent)];
            let start = below[0].replace('\\', "");
            let start = start.strip_suffix('%').expect("%");
            prop_assert_eq!(text.replace('\\', "").starts_with(start), true);
        }

        #[test]
        fn every_label_is_listed_whole_and_in_order(
            titles in proptest::collection::vec("[^„”;…]{0,20}", 1..=5),
            place in proptest::option::of(1_i64..100),
            days in 0_u64..36_500,
            more in 0_i64..1000,
        ) {
            let day = NaiveDate::from_ymd_opt(2000, 1, 1)
                .and_then(|day| day.checked_add_days(chrono::Days::new(days)))
                .expect("a date");
            let labels: Vec<String> = titles
                .iter()
                .enumerate()
                .map(|(index, title)| if index % 2 == 0 {
                    issue_label(day, title)
                } else {
                    banner_label(place, title)
                })
                .collect();
            for (label, title) in labels.iter().zip(&titles) {
                let quoted = format!("„{title}”");
                prop_assert!(label.ends_with(&quoted));
            }
            let total = i64::try_from(labels.len()).expect("a few") + more;
            let shown = listed_records(&Dependents { total, names: labels.clone() });
            let parts: Vec<&str> = shown.split("; ").collect();
            prop_assert_eq!(&parts[..labels.len()], &labels[..]);
            prop_assert_eq!(&parts[labels.len()..], if more > 0 { &["…"][..] } else { &[][..] });
        }
    }
}
