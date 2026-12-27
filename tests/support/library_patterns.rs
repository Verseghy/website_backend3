//! The rule of `crate::domain::media_references` written a second time, as
//! SQL `LIKE` patterns: for each entry of the media library one pattern for
//! every spelling of its address with everything that may follow it.
//!
//! It is how the model found the texts before one read answered for several
//! entries, and it is kept here, and nowhere in `src/`, as what
//! `EntryFinder` is held to: `tests/domain/media_references.rs` compares the
//! two over generated texts, and
//! `tests/models/media_library_references_each.rs` compares the model's lists
//! with what PostgreSQL's own `LIKE` finds. The ends are written out here and
//! not read from the module, so that a mark lost there fails the tests.

use backend3::domain::{
    media_paths::UploadsPath,
    media_references::{Held, HexCase, Named, Spelling, address, attribute_text, like_literal},
};

/// What may follow a file's address in a body: the end of the attribute, or
/// the start of a query or a fragment.
const BODY_ENDS: [&str; 3] = ["\"%", "?%", "#%"];

/// What may follow it in a link: the end of the link too.
const LINK_ENDS: [&str; 3] = ["", "?%", "#%"];

/// What closes it in a plain text, with or without a full stop before it.
const TEXT_MARKS: [&str; 25] = [
    " ", "\n", "\r", "\t", "\u{a0}", "?", "#", ",", ";", ":", "!", "…", "\"", "”", "“", "»", "«",
    "'", "’", "‘", ")", "]", "}", "<", ">",
];

/// What may follow a file's address in a plain text.
fn text_ends() -> Vec<String> {
    let mut ends = vec![String::new(), ".".to_owned(), "..%".to_owned()];
    for mark in TEXT_MARKS {
        ends.push(format!("{mark}%"));
        ends.push(format!(".{mark}%"));
    }
    ends
}

/// The `LIKE` patterns, with `\` as their escape character, of which a value
/// of the column matches one exactly when it names `path`.
///
/// - `held`: how the column holds an address.
/// - `path`: a path of the library below `uploads/`.
/// - `named`: whether `path` is a file or a folder.
pub fn patterns(held: Held, path: &UploadsPath, named: Named) -> Vec<String> {
    let ends: Vec<String> = match (named, held) {
        (Named::Folder, _) => vec!["/%".to_owned()],
        (Named::File, Held::Body) => BODY_ENDS.map(str::to_owned).to_vec(),
        (Named::File, Held::Link) => LINK_ENDS.map(str::to_owned).to_vec(),
        (Named::File, Held::Text) => text_ends(),
    };
    let mut found = Vec::new();
    for spelling in Spelling::ALL {
        for case in [HexCase::Upper, HexCase::Lower] {
            let address = written(held, &address(path, spelling, case));
            let literal = like_literal(&address);
            found.extend(ends.iter().map(|end| format!("%{literal}{end}")));
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// An address as a column holds it: escaped in HTML, bare elsewhere.
///
/// - `held`: how the column holds an address.
/// - `address`: the address.
pub fn written(held: Held, address: &str) -> String {
    match held {
        Held::Body => attribute_text(address),
        Held::Link | Held::Text => address.to_owned(),
    }
}

/// Whether `text` matches `pattern`, as PostgreSQL's `LIKE` decides it for
/// the two shapes of [`patterns`]: a literal at the end of the text, or
/// anywhere in it.
///
/// - `text`: a value of a column.
/// - `pattern`: one of [`patterns`].
pub fn like(text: &str, pattern: &str) -> bool {
    let mut literals = vec![String::new()];
    let mut characters = pattern.chars();
    while let Some(character) = characters.next() {
        let literal = literals.last_mut().expect("one literal");
        match character {
            '%' => literals.push(String::new()),
            '\\' => literal.push(characters.next().expect("an escaped character")),
            '_' => panic!("an unescaped wildcard: {pattern}"),
            character => literal.push(character),
        }
    }
    match literals.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["", end] => text.ends_with(end),
        ["", inside, ""] => text.contains(inside),
        _ => panic!("another shape: {pattern}"),
    }
}

/// Entries whose names are easily taken for one another: a name that starts
/// another's, one that is another's encoded, the wildcards of `LIKE`, every
/// kind of character that the encoders disagree on, and a folder whose path
/// starts as an address of the library does.
pub const ENTRIES: [(&str, Named); 18] = [
    ("uploads/a.pdf", Named::File),
    ("uploads/a.pdfx", Named::File),
    ("uploads/a.pdf.zip", Named::File),
    ("uploads/a.pdf (1).pdf", Named::File),
    ("uploads/a", Named::Folder),
    ("uploads/a/a.pdf", Named::File),
    ("uploads/ab", Named::Folder),
    ("uploads/a b.pdf", Named::File),
    ("uploads/a%20b.pdf", Named::File),
    ("uploads/a%2520b.pdf", Named::File),
    ("uploads/100%_x.png", Named::File),
    ("uploads/100%zx.png", Named::File),
    ("uploads/Képek [PR] (1)", Named::Folder),
    ("uploads/Képek [PR] (1)/Kép & 'más' ^`{}.jpg", Named::File),
    ("uploads/\"idézet\" <b>\u{a0}?#.doc", Named::File),
    ("uploads/kérdés?v=1", Named::File),
    ("uploads/kérdés", Named::File),
    ("uploads/storage/uploads", Named::Folder),
];

/// The entries of [`ENTRIES`], with their paths checked.
pub fn entries() -> Vec<(UploadsPath, Named)> {
    ENTRIES
        .iter()
        .map(|(path, named)| (UploadsPath::parse(path).expect(path), *named))
        .collect()
}

/// What follows an address in the texts of [`texts`]: every end of a file's
/// name in some column, and what is none.
const AFTER: [&str; 17] = [
    "",
    "\"",
    "\" alt=\"Kép\">",
    "?v=2",
    "#page=3",
    "/",
    "/b.jpg",
    ".",
    "..",
    ". Más",
    ".zip\"",
    "x\"",
    " (1).pdf",
    ")",
    "\u{a0}és",
    "&",
    "\n/storage/uploads/a.pdf",
];

/// A text for every entry of [`ENTRIES`] in every spelling with everything
/// of [`AFTER`] behind it, root-relative, on the site's own host and right
/// behind an address that stops short, and a few without an address.
///
/// - `held`: how the column holds an address.
pub fn texts(held: Held) -> Vec<String> {
    const BEFORE: [&str; 3] = [
        "",
        "https://verseghy-gimnazium.net",
        "<a href=\"/storage/uploads",
    ];
    let mut texts: Vec<String> = ["", "/storage/uploads", "/storage/uploads/", "uploads/a.pdf"]
        .map(str::to_owned)
        .to_vec();
    for (path, _) in entries() {
        for spelling in Spelling::ALL {
            for case in [HexCase::Upper, HexCase::Lower] {
                let address = written(held, &address(&path, spelling, case));
                for (index, after) in AFTER.iter().enumerate() {
                    let before = BEFORE[index % BEFORE.len()];
                    texts.push(format!("{before}{address}{after}"));
                }
            }
        }
    }
    texts.sort_unstable();
    texts.dedup();
    texts
}
