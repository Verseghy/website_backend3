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
//! [`like_patterns`] gives the SQL `LIKE` patterns of all of these, which
//! the model (`models::media_library::references`) looks for in every post
//! and page, live and trashed.
//!
//! **A link** of a menu item, a home-page notice or a partner banner
//! (`menu_items.link`, `notices.link`, `banners.link`) may point at a
//! library file too, a downloadable form for example, in the same spellings
//! ([`link_patterns`]). The column holds the bare address, not HTML, so
//! nothing is escaped in it and a file's name also ends where the link ends.
//! It is listed and never refuses anything, as a post is (research: DECISIONS
//! R68 (D314) for the menu items, R81 (D366) for the others).
//!
//! **An event's description** (`events.description`) is plain text, in which
//! an address stands bare among words, in the same spellings
//! ([`text_patterns`]; R81 (D366)). Nothing closes it there as the `"` of an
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

use std::{
    borrow::Cow,
    fmt::{Display, Write as _},
};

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

/// The distinct texts of the address of `path` in every [`Spelling`], in the
/// order of [`Spelling::ALL`], upper-case before lower-case.
///
/// - `path`: a path of the library.
/// - `held`: how the column holds an address: [`attribute_text`] in HTML,
///   and as it is in a link or a plain text.
fn distinct_addresses(path: &UploadsPath, held: fn(&str) -> String) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for spelling in Spelling::ALL {
        for case in [HexCase::Upper, HexCase::Lower] {
            let text = held(&address(path, spelling, case));
            if !found.contains(&text) {
                found.push(text);
            }
        }
    }
    found
}

/// Every distinct spelling of the address of `path` that a stored body may
/// hold, as it stands in the body's HTML (the module documentation lists
/// them), in the order of [`Spelling::ALL`], upper-case before lower-case.
///
/// - `path`: a path of the library.
#[must_use]
pub fn spellings(path: &UploadsPath) -> Vec<String> {
    distinct_addresses(path, attribute_text)
}

/// What the looked-for path is, which decides where its name may end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Named {
    /// A file: its address ends with the link, at `"`, `?` or `#`.
    File,
    /// A folder: its address is followed by `/` and a file's name.
    Folder,
}

impl Named {
    /// The characters that may follow the address in a body that names it.
    const fn ends(self) -> &'static [char] {
        match self {
            Self::File => &['"', '?', '#'],
            Self::Folder => &['/'],
        }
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

/// The SQL `LIKE` patterns, with `\` as their escape character, of which a
/// body matches one exactly when it names `path` in a spelling of
/// [`spellings`] that ends as `named` says.
///
/// - `path`: a path of the library below `uploads/`.
/// - `named`: whether `path` is a file or a folder.
#[must_use]
pub fn like_patterns(path: &UploadsPath, named: Named) -> Vec<String> {
    spellings(path)
        .iter()
        .flat_map(|spelling| {
            named
                .ends()
                .iter()
                .map(move |end| format!("%{}%", like_literal(&format!("{spelling}{end}"))))
        })
        .collect()
}

/// What follows a file's address in a link, as the ends of `LIKE` patterns:
/// the end of the link, or the start of a query or a fragment.
const LINK_ENDS: [&str; 3] = ["", "?%", "#%"];

/// What closes a file's address in a plain text: a space, a line break, a tab
/// or a no-break space, the start of a query or a fragment, and the marks that
/// end a clause, a quotation or a bracket. The quotation marks are those that
/// close „…”, „…“, »…«, «…», ‘…’ and ‚…‘, and the straight ones. A full stop is
/// not one of them, since a file's name may hold one ([`text_ends`]), and none
/// is a wildcard of `LIKE`.
const TEXT_MARKS: [char; 25] = [
    ' ', '\n', '\r', '\t', '\u{a0}', '?', '#', ',', ';', ':', '!', '…', '"', '”', '“', '»', '«',
    '\'', '’', '‘', ')', ']', '}', '<', '>',
];

/// What follows a file's address in a plain text, as the ends of `LIKE`
/// patterns: the end of the text or one of [`TEXT_MARKS`], with or without
/// the full stop of a sentence before it, or two full stops, with which an
/// ellipsis typed as full stops starts and no file extension does.
fn text_ends() -> Vec<String> {
    ["", "."]
        .into_iter()
        .flat_map(|stop| {
            let marks = TEXT_MARKS.iter().map(move |mark| format!("{stop}{mark}%"));
            std::iter::once(stop.to_owned()).chain(marks)
        })
        .chain(std::iter::once("..%".to_owned()))
        .collect()
}

/// The SQL `LIKE` pattern of every text that holds an address of the library,
/// which each text that matches a pattern of [`like_patterns`],
/// [`link_patterns`] or [`text_patterns`] matches too: `uploads` has one
/// spelling. The model asks for it first, because a path has a hundred
/// patterns and more in a plain text, and few texts hold any such address.
#[must_use]
pub fn library_pattern() -> String {
    format!("%{STORAGE_PREFIX}/{}/%", UploadsPath::root())
}

/// The SQL `LIKE` patterns, with `\` as their escape character, that find the
/// address of `path` in a column without HTML, in every spelling of
/// [`address`]: root-relative or on any host, as [`like_patterns`] finds it
/// in a body.
///
/// - `path`: a path of the library below `uploads/`.
/// - `named`: whether `path` is a file or a folder, whose address `/` and a
///   file's name follow.
/// - `file_ends`: what may follow a file's address, as the ends of patterns.
fn address_patterns<E: Display>(
    path: &UploadsPath,
    named: Named,
    file_ends: impl IntoIterator<Item = E>,
) -> Vec<String> {
    let ends: Vec<String> = match named {
        Named::File => file_ends.into_iter().map(|end| end.to_string()).collect(),
        Named::Folder => vec!["/%".to_owned()],
    };
    distinct_addresses(path, str::to_owned)
        .iter()
        .map(|address| like_literal(address))
        .flat_map(|literal| ends.iter().map(move |end| format!("%{literal}{end}")))
        .collect()
}

/// The SQL `LIKE` patterns, with `\` as their escape character, of which the
/// link of a menu item, a notice or a partner banner matches one when it
/// points at `path`, or at a file below it, in one of the spellings of
/// [`address`].
///
/// - `path`: a path of the library below `uploads/`.
/// - `named`: whether `path` is a file or a folder.
#[must_use]
pub fn link_patterns(path: &UploadsPath, named: Named) -> Vec<String> {
    address_patterns(path, named, LINK_ENDS)
}

/// The SQL `LIKE` patterns, with `\` as their escape character, of which a
/// plain text, an event's description, matches one when it holds the address
/// of `path`, or of a file below it, in one of the spellings of [`address`].
/// [`TEXT_MARKS`] says where a file's name ends in it.
///
/// - `path`: a path of the library below `uploads/`.
/// - `named`: whether `path` is a file or a folder.
#[must_use]
pub fn text_patterns(path: &UploadsPath, named: Named) -> Vec<String> {
    address_patterns(path, named, text_ends())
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

    /// The literal that a pattern of [`like_patterns`] looks for: every
    /// pattern is `%`, an escaped literal and `%`.
    fn literal(pattern: &str) -> String {
        let inner = pattern
            .strip_prefix('%')
            .and_then(|rest| rest.strip_suffix('%'))
            .expect("%…%");
        let mut out = String::new();
        let mut escaped = false;
        for character in inner.chars() {
            if !escaped && character == '\\' {
                escaped = true;
                continue;
            }
            assert!(escaped || !matches!(character, '%' | '_'), "{pattern}");
            escaped = false;
            out.push(character);
        }
        out
    }

    /// Whether `body` matches one of `patterns`, as PostgreSQL's `LIKE`
    /// decides it for patterns of this shape.
    fn matches(body: &str, patterns: &[String]) -> bool {
        patterns
            .iter()
            .any(|pattern| body.contains(&literal(pattern)))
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
            spellings(&path),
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
    }

    #[test]
    fn a_plain_name_has_one_spelling() {
        let path = path("uploads/docs/terv-2026_v2.pdf");
        assert_eq!(spellings(&path), ["/storage/uploads/docs/terv-2026_v2.pdf"]);
        assert_eq!(
            like_patterns(&path, Named::File),
            [
                "%/storage/uploads/docs/terv-2026\\_v2.pdf\"%",
                "%/storage/uploads/docs/terv-2026\\_v2.pdf?%",
                "%/storage/uploads/docs/terv-2026\\_v2.pdf#%",
            ]
        );
        assert_eq!(
            like_patterns(&path, Named::Folder),
            ["%/storage/uploads/docs/terv-2026\\_v2.pdf/%"]
        );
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
        let file = like_patterns(&path("uploads/a.doc"), Named::File);
        assert!(matches(r#"<a href="/storage/uploads/a.doc">x</a>"#, &file));
        assert!(matches(
            r#"<a href="/storage/uploads/a.doc#page=2">x</a>"#,
            &file
        ));
        assert!(matches(
            r#"<a href="/storage/uploads/a.doc?v=1">x</a>"#,
            &file
        ));
        // The same path with the page's scheme in front of it.
        assert!(matches(
            r#"<a href="https:/storage/uploads/a.doc">x</a>"#,
            &file
        ));
        assert!(!matches(
            r#"<a href="/storage/uploads/a.docx">x</a>"#,
            &file
        ));
        assert!(!matches(
            r#"<a href="/storage/uploads/b/a.doc">x</a>"#,
            &file
        ));
        let folder = like_patterns(&path("uploads/a"), Named::Folder);
        assert!(matches(
            r#"<img src="/storage/uploads/a/b.jpg" alt="">"#,
            &folder
        ));
        assert!(matches(
            r#"<a href="https://verseghy-gimnazium.net/storage/uploads/a/c/d.pdf">x</a>"#,
            &folder
        ));
        assert!(!matches(
            r#"<a href="/storage/uploads/ab/c.pdf">x</a>"#,
            &folder
        ));
        assert!(!matches(r#"<a href="/storage/uploads/a">x</a>"#, &folder));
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
        let patterns = like_patterns(&path, Named::File);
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
                assert!(
                    matches(stored.as_str(), &patterns),
                    "{spelling:?} {case:?}: {stored}"
                );
                // A link on the own host too.
                let absolute = format!("https://verseghy-gimnazium.net{written}");
                let stored = sanitizer
                    .sanitize(&format!(
                        "<p><a href=\"{}\">Meghívó</a></p>",
                        attribute_text(&absolute)
                    ))
                    .expect("sanitised")
                    .html;
                assert!(
                    matches(stored.as_str(), &patterns),
                    "{spelling:?}: {stored}"
                );
            }
        }
        // The folder of the same file, in every spelling.
        let folder = like_patterns(&path.parent().expect("a folder"), Named::Folder);
        for spelling in Spelling::ALL {
            let stored = sanitizer
                .sanitize(&body(&attribute_text(&address(
                    &path,
                    spelling,
                    HexCase::Upper,
                ))))
                .expect("sanitised")
                .html;
            assert!(matches(stored.as_str(), &folder), "{spelling:?}: {stored}");
        }
    }

    /// Whether `text` matches one of `patterns`, as PostgreSQL's `LIKE`
    /// decides it for the two shapes of [`link_patterns`] and
    /// [`text_patterns`]: a literal at the end of the text, or anywhere in it.
    fn text_matches(text: &str, patterns: &[String]) -> bool {
        patterns.iter().any(|pattern| {
            let mut literals = vec![String::new()];
            let mut characters = pattern.chars();
            while let Some(character) = characters.next() {
                match character {
                    '%' => literals.push(String::new()),
                    '\\' => literals
                        .last_mut()
                        .expect("one literal")
                        .push(characters.next().expect("an escaped character")),
                    '_' => panic!("an unescaped wildcard: {pattern}"),
                    character => literals.last_mut().expect("one literal").push(character),
                }
            }
            match literals.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["", end] => text.ends_with(end),
                ["", inside, ""] => text.contains(inside),
                _ => panic!("another shape: {pattern}"),
            }
        })
    }

    #[test]
    fn a_menu_link_names_a_file_to_its_end_and_a_folder_before_a_slash() {
        let file = link_patterns(&path("uploads/docs/a&b_1.doc"), Named::File);
        for link in [
            "/storage/uploads/docs/a&b_1.doc",
            "/storage/uploads/docs/a%26b_1.doc",
            "/storage/uploads/docs/a&b_1.doc?v=2",
            "/storage/uploads/docs/a%26b_1.doc#page=3",
            "https://verseghy-gimnazium.net/storage/uploads/docs/a&b_1.doc",
        ] {
            assert!(text_matches(link, &file), "{link}");
        }
        for link in [
            "/storage/uploads/docs/a&b_1.docx",
            "/storage/uploads/docs/a&bX1.doc",
            "/storage/uploads/docs/a&amp;b_1.doc",
            "/storage/uploads/a&b_1.doc",
            "/docs/a&b_1.doc",
            "/",
        ] {
            assert!(!text_matches(link, &file), "{link}");
        }
        let folder = link_patterns(&path("uploads/docs"), Named::Folder);
        assert_eq!(folder, ["%/storage/uploads/docs/%"]);
        assert!(text_matches("/storage/uploads/docs/b/c.pdf", &folder));
        for link in ["/storage/uploads/docs", "/storage/uploads/docs2/a.pdf"] {
            assert!(!text_matches(link, &folder), "{link}");
        }
    }

    #[test]
    fn a_link_has_each_spelling_once_with_each_end() {
        let plain = path("uploads/a_b.pdf");
        assert_eq!(
            link_patterns(&plain, Named::File),
            [
                "%/storage/uploads/a\\_b.pdf",
                "%/storage/uploads/a\\_b.pdf?%",
                "%/storage/uploads/a\\_b.pdf#%",
            ]
        );
        let accented = path("uploads/kép.pdf");
        assert_eq!(
            link_patterns(&accented, Named::Folder),
            [
                "%/storage/uploads/kép.pdf/%",
                "%/storage/uploads/k\\%C3\\%A9p.pdf/%",
                "%/storage/uploads/k\\%c3\\%a9p.pdf/%",
            ]
        );
    }

    /// Every mark after which a plain text may go on, written out here and not
    /// read from [`TEXT_MARKS`], so that a mark lost there fails the tests.
    const CLOSING_MARKS: [&str; 25] = [
        " ", "\n", "\r", "\t", "\u{a0}", "?", "#", ",", ";", ":", "!", "…", "\"", "”", "“", "»",
        "«", "'", "’", "‘", ")", "]", "}", "<", ">",
    ];

    #[test]
    fn a_text_may_go_on_after_a_mark_or_the_full_stop_of_a_sentence() {
        let file = text_patterns(&path("uploads/a.pdf"), Named::File);
        for mark in CLOSING_MARKS {
            for stop in ["", "."] {
                for after in ["", "és más"] {
                    let text = format!("Lap: /storage/uploads/a.pdf{stop}{mark}{after}");
                    assert!(text_matches(&text, &file), "{text:?}");
                }
            }
        }
        for rest in ["", ".", "..", "...", "... és más", "...)"] {
            let text = format!("Lap: /storage/uploads/a.pdf{rest}");
            assert!(text_matches(&text, &file), "{text:?}");
        }
        // Nothing else is an end, and the only wildcard is a pattern's last
        // character.
        assert_eq!(text_ends().len(), 2 * (CLOSING_MARKS.len() + 1) + 1);
        assert!(!text_ends().iter().any(|end| end == ".%"));
        assert!(
            !TEXT_MARKS
                .iter()
                .any(|mark| matches!(mark, '%' | '_' | '\\' | '.'))
        );
        assert_eq!(library_pattern(), "%/storage/uploads/%");
    }

    #[test]
    fn a_text_names_a_file_among_words_and_a_folder_before_a_slash() {
        let file = text_patterns(&path("uploads/docs/a&b_1.doc"), Named::File);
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
            assert!(text_matches(text, &file), "{text}");
        }
        for text in [
            "Lap: /storage/uploads/docs/a&b_1.docx",
            "Lap: /storage/uploads/docs/a&b_1.doc.zip",
            "Lap: /storage/uploads/docs/a&b_1.doc-2",
            "Lap: /storage/uploads/docs/a&bX1.doc",
            "Lap: /storage/uploads/a&b_1.doc",
            "Lap: a&b_1.doc",
        ] {
            assert!(!text_matches(text, &file), "{text}");
        }
        let folder = text_patterns(&path("uploads/docs"), Named::Folder);
        assert_eq!(folder, ["%/storage/uploads/docs/%"]);
        assert!(text_matches(
            "Lap: /storage/uploads/docs/b/c.pdf, péntekig",
            &folder
        ));
        assert!(!text_matches("/storage/uploads/docs2/a.pdf", &folder));
        assert!(!text_matches("Minden itt: /storage/uploads/docs.", &folder));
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
            prop_assert!(matches(stored.as_str(), &like_patterns(&path, Named::File)), "{}", stored);
            if let Some(parent) = path.parent().filter(|parent| *parent != UploadsPath::root()) {
                prop_assert!(matches(stored.as_str(), &like_patterns(&parent, Named::Folder)));
            }
            // Never in a file whose name the path's name starts.
            let longer = UploadsPath::parse(&format!("{text}x")).expect("still a path");
            prop_assert!(!matches(stored.as_str(), &like_patterns(&longer, Named::File)));
        }

        #[test]
        fn every_pattern_is_one_escaped_literal(
            folders in proptest::collection::vec(segment(), 0..3),
            name in segment(),
            folder in any::<bool>(),
        ) {
            let text = std::iter::once("uploads".to_owned())
                .chain(folders)
                .chain(std::iter::once(name))
                .collect::<Vec<_>>()
                .join("/");
            let Ok(path) = UploadsPath::parse(&text) else { return Ok(()); };
            let named = if folder { Named::Folder } else { Named::File };
            let patterns = like_patterns(&path, named);
            let spellings = spellings(&path);
            prop_assert_eq!(patterns.len(), spellings.len() * named.ends().len());
            prop_assert!(!spellings.is_empty() && spellings.len() <= 7);
            for (pattern, spelling) in patterns.iter().zip(
                spellings.iter().flat_map(|spelling| std::iter::repeat_n(spelling, named.ends().len())),
            ) {
                // `literal` refuses an unescaped wildcard.
                let literal = literal(pattern);
                prop_assert!(literal.starts_with(spelling.as_str()));
                prop_assert!(literal.starts_with("/storage/uploads/"));
            }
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
            prop_assert!(text_matches(&link, &link_patterns(&path, Named::File)), "{}", link);
            let parent = path.parent().expect("a folder");
            prop_assert!(text_matches(&link, &link_patterns(&parent, Named::Folder)), "{}", link);
            let longer = UploadsPath::parse(&format!("{text}x")).expect("still a path");
            prop_assert!(!text_matches(&link, &link_patterns(&longer, Named::File)), "{}", link);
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
            prop_assert!(text_matches(&text, &text_patterns(&path, Named::File)), "{}", text);
            let parent = path.parent().expect("a folder");
            prop_assert!(text_matches(&text, &text_patterns(&parent, Named::Folder)), "{}", text);
            // A name that goes on is another file's.
            let longer = format!("{before}{written}x{rest}");
            prop_assert!(!text_matches(&longer, &text_patterns(&path, Named::File)), "{}", longer);
        }

        #[test]
        fn no_pattern_finds_a_text_that_the_librarys_does_not(
            folder in segment(),
            name in segment(),
            named in proptest::sample::select(vec![Named::File, Named::Folder]),
        ) {
            let Ok(path) = UploadsPath::parse(&format!("uploads/{folder}/{name}")) else {
                return Ok(());
            };
            let library = library_pattern();
            let library = library.trim_matches('%');
            for pattern in like_patterns(&path, named)
                .into_iter()
                .chain(link_patterns(&path, named))
                .chain(text_patterns(&path, named))
            {
                prop_assert!(pattern[1..].starts_with(library), "{}", pattern);
            }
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
