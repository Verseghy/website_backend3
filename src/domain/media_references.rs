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
//! (`storage/uploads/…`, which resolves against the page and so does not
//! reach the file anyway), and a path in a body's text outside a link or an
//! image. The warning is for the editor; the activity log keeps the old and
//! new path of every rename and move (ADR 0011 §5), from which a link can be
//! mended later.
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

use std::{borrow::Cow, fmt::Write as _};

use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};

use super::{
    media_paths::UploadsPath,
    storage_rules::{SEGMENT, STORAGE_PREFIX},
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

/// Every distinct spelling of the address of `path` that a stored body may
/// hold, as it stands in the body's HTML (the module documentation lists
/// them), in the order of [`Spelling::ALL`], upper-case before lower-case.
///
/// - `path`: a path of the library.
#[must_use]
pub fn spellings(path: &UploadsPath) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for spelling in Spelling::ALL {
        for case in [HexCase::Upper, HexCase::Lower] {
            let text = attribute_text(&address(path, spelling, case));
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
}
