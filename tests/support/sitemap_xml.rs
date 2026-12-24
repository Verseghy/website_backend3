//! A strict reader of a sitemap file, for the tests of ADR 0019 §4: "A test
//! checks the XML against the sitemap protocol's required elements".
//!
//! No XML parser is among backend3's dependencies, and one file format of
//! three elements does not need one. This reader accepts less than XML does,
//! and nothing that XML or the sitemap protocol
//! (<https://www.sitemaps.org/protocol.html>) refuses, so a file that it
//! reads is a valid sitemap:
//!
//! - UTF-8 without a byte order mark, with the declaration first;
//! - one `urlset` in the protocol's namespace, with no other attribute;
//! - in it only `url` elements, each with one `loc` and then at most one
//!   `lastmod`, without attributes; ADR 0019 §4 leaves `changefreq` and
//!   `priority` out, so they are refused like any other element;
//! - between elements only white space, and no comment, processing
//!   instruction, `CDATA` section or document type anywhere;
//! - in a value no raw `<`, `>`, `"` or `'`, no `&` that does not start one
//!   of the five entities, and no character that XML cannot hold;
//! - a `loc` that is an absolute `http` or `https` address in canonical
//!   form, shorter than 2,048 characters and in the file once;
//! - a `lastmod` as public-api.md §2.2 writes instants,
//!   `YYYY-MM-DDTHH:MM:SSZ`;
//! - at most 50,000 addresses and 52,428,800 bytes.

use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDateTime, Utc};
use url::Url;

/// The one start of the document that the reader takes.
const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
/// The one root element.
const ROOT: &str = "<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">";

/// One `url` element of a sitemap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The address, unescaped.
    pub loc: String,
    /// The last change, if the element has one.
    pub lastmod: Option<DateTime<Utc>>,
}

/// What is left to read of the document.
struct Reader<'a>(&'a str);

impl<'a> Reader<'a> {
    /// Skips the white space that XML allows between elements.
    fn skip_space(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    /// Takes `expected` if the rest starts with it; whether it did.
    fn take(&mut self, expected: &str) -> bool {
        self.0
            .strip_prefix(expected)
            .map(|rest| self.0 = rest)
            .is_some()
    }

    /// Takes `expected`, which must come next.
    fn need(&mut self, expected: &str) -> Result<(), String> {
        if self.take(expected) {
            return Ok(());
        }
        let found: String = self.0.chars().take(40).collect();
        Err(format!("expected {expected:?}, found {found:?}"))
    }

    /// Takes the value of the element `name`, whose start tag was read, and
    /// its end tag.
    fn value(&mut self, name: &str) -> Result<String, String> {
        let end = self.0.find('<').ok_or("a value that never ends")?;
        let raw: &'a str = &self.0[..end];
        self.0 = &self.0[end..];
        self.need(&format!("</{name}>"))?;
        unescape(raw)
    }
}

/// The text that `raw` stands for.
fn unescape(raw: &str) -> Result<String, String> {
    let mut text = String::new();
    let mut rest = raw;
    while let Some(character) = rest.chars().next() {
        if character == '&' {
            let (entity, meant) = [
                ("&amp;", '&'),
                ("&lt;", '<'),
                ("&gt;", '>'),
                ("&quot;", '"'),
                ("&apos;", '\''),
            ]
            .into_iter()
            .find(|(entity, _)| rest.starts_with(entity))
            .ok_or_else(|| format!("an & that starts no entity in {raw:?}"))?;
            text.push(meant);
            rest = &rest[entity.len()..];
            continue;
        }
        // The characters of XML 1.0 §2.2 without the line breaks and the tab,
        // which no address and no instant holds.
        let allowed = matches!(
            character,
            '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}'
        );
        if !allowed || matches!(character, '>' | '"' | '\'') {
            return Err(format!("the character {character:?} in {raw:?}"));
        }
        text.push(character);
        rest = &rest[character.len_utf8()..];
    }
    Ok(text)
}

/// Reads a sitemap file whole.
///
/// - `bytes`: the file.
///
/// # Errors
///
/// The first thing that breaks a rule of the module documentation.
pub fn read(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    if bytes.len() > 52_428_800 {
        return Err(format!("{} bytes", bytes.len()));
    }
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    let mut reader = Reader(text);
    reader.need(DECLARATION)?;
    reader.skip_space();
    reader.need(ROOT)?;
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    loop {
        reader.skip_space();
        if reader.take("</urlset>") {
            break;
        }
        reader.need("<url>")?;
        reader.skip_space();
        reader.need("<loc>")?;
        let loc = reader.value("loc")?;
        check_address(&loc)?;
        if !seen.insert(loc.clone()) {
            return Err(format!("{loc} is listed twice"));
        }
        reader.skip_space();
        let lastmod = if reader.take("<lastmod>") {
            let value = reader.value("lastmod")?;
            reader.skip_space();
            Some(instant(&value)?)
        } else {
            None
        };
        reader.need("</url>")?;
        entries.push(Entry { loc, lastmod });
    }
    reader.skip_space();
    if !reader.0.is_empty() {
        return Err("something after the root element".to_owned());
    }
    if entries.is_empty() || entries.len() > 50_000 {
        return Err(format!("{} addresses", entries.len()));
    }
    Ok(entries)
}

/// Refuses an address that is not absolute, not canonical or too long.
fn check_address(loc: &str) -> Result<(), String> {
    let url = Url::parse(loc).map_err(|error| format!("{loc:?}: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") || url.as_str() != loc {
        return Err(format!("{loc:?} is not written as {url}"));
    }
    if loc.chars().count() >= 2_048 {
        return Err(format!("an address of {} characters", loc.chars().count()));
    }
    Ok(())
}

/// The instant that `value` names, to the second and in UTC.
fn instant(value: &str) -> Result<DateTime<Utc>, String> {
    const FORMAT: &str = "%Y-%m-%dT%H:%M:%SZ";
    let instant = NaiveDateTime::parse_from_str(value, FORMAT)
        .map_err(|error| format!("{value:?}: {error}"))?
        .and_utc();
    // chrono reads `2026-1-2` too, so the spelling is compared.
    if instant.format(FORMAT).to_string() != value {
        return Err(format!("{value:?} is not written as {FORMAT}"));
    }
    Ok(instant)
}
