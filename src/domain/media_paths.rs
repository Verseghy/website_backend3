//! The path rules of the media library, which manages `uploads/` and nothing
//! else on the media volume (ADR 0015 §5 and §6).
//!
//! The library names every file and folder by its path below `media.root`,
//! such as `uploads/posts/2026`: the admin API's `path` and `parent`, the
//! entry ids, and, behind `/storage/`, the public URL. [`UploadsPath`] is
//! such a path once checked, so code that holds one needs no check of its
//! own:
//!
//! - Its first segment is `uploads`, so it never names an entity image folder
//!   or anything else on the volume.
//! - Every segment is plain ([`relative_segments`]): not empty, no leading
//!   dot (so no `.` or `..`), no `\`, NUL or other control character, at most
//!   255 bytes.
//! - No segment hides a separator behind one more percent-encoding: `%2F`,
//!   `%5C`, `%00` and a leading `%2E` are refused too. The admin API has
//!   already decoded its request, so such a name is either an attempt to
//!   climb out or a file whose URL another server could decode once too
//!   often. A `%` in any other place is an ordinary character (`100%.pdf`).
//!
//! Only this one spelling of a path is accepted (no trailing or repeated
//! `/`), so one folder has one id. Symbolic links are beyond a text rule: the
//! model (`src/models/media_library.rs`) opens every segment without
//! following one.
//!
//! A name that is already on the volume is kept byte for byte, also when it
//! is not in NFC, because its URL must stay as it is ("Existing paths").
//! A new name goes through [`FolderName`], which normalises it to NFC.

use core::fmt;

use percent_encoding::percent_decode_str;
use unicode_normalization::UnicodeNormalization as _;

use super::{
    input::trim,
    media_rules::{ImageExtension, PathRuleError, relative_segments},
};

/// The folder below `media.root` that the media library manages.
pub const UPLOADS: &str = "uploads";

/// Why a text is not a path of the media library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UploadsPathError {
    /// The path breaks a rule that every path below the media root keeps.
    #[error(transparent)]
    Rule(#[from] PathRuleError),
    /// A segment holds a percent-encoded separator, NUL or leading dot.
    #[error("a path segment holds a percent-encoded slash, backslash, NUL or leading dot")]
    EncodedSeparator,
    /// The path is not `uploads` or below it.
    #[error("the path is not below uploads")]
    OutsideUploads,
}

/// The segments of `path`, checked by the rules of the module documentation
/// except the one about `uploads`.
///
/// - `path`: a `/`-separated relative path, or one name.
fn plain_segments(path: &str) -> Result<Vec<&str>, UploadsPathError> {
    let segments = relative_segments(path)?;
    if segments.iter().any(|segment| hides_separator(segment)) {
        return Err(UploadsPathError::EncodedSeparator);
    }
    Ok(segments)
}

/// Whether `segment`, percent-decoded once more, holds a `/`, `\` or NUL, or
/// starts with a dot.
///
/// - `segment`: one path segment.
fn hides_separator(segment: &str) -> bool {
    percent_decode_str(segment)
        .enumerate()
        .any(|(index, byte)| matches!(byte, b'/' | b'\\' | 0) || (index == 0 && byte == b'.'))
}

/// A checked path of the media library, relative to `media.root`: `uploads`
/// or something below it (the module documentation has the rules).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UploadsPath(String);

impl UploadsPath {
    /// The library's top folder, `uploads`.
    #[must_use]
    pub fn root() -> Self {
        Self(UPLOADS.to_owned())
    }

    /// Checks `path` and keeps it as written.
    ///
    /// - `path`: the path below `media.root`, decoded, such as
    ///   `uploads/posts`.
    ///
    /// # Errors
    ///
    /// The first [`UploadsPathError`] the path breaks, in the order of its
    /// variants.
    pub fn parse(path: &str) -> Result<Self, UploadsPathError> {
        if plain_segments(path)?.first() == Some(&UPLOADS) {
            Ok(Self(path.to_owned()))
        } else {
            Err(UploadsPathError::OutsideUploads)
        }
    }

    /// The path of the entry `name` in this folder.
    ///
    /// - `name`: the entry's name as the volume has it, kept byte for byte.
    ///
    /// # Errors
    ///
    /// [`UploadsPathError`] when the name breaks the segment rules, so the
    /// library cannot address the entry.
    pub fn child(&self, name: &str) -> Result<Self, UploadsPathError> {
        plain_segments(name)?;
        // A file name holds no `/`; refused all the same, so that this
        // function alone keeps the type's promise.
        if name.contains('/') {
            return Err(PathRuleError::ForbiddenCharacter.into());
        }
        Ok(Self(format!("{}/{name}", self.0)))
    }

    /// The path of a new folder in this one.
    ///
    /// - `name`: the checked name, which keeps the same segment rules.
    #[must_use]
    pub fn join(&self, name: &FolderName) -> Self {
        Self(format!("{}/{name}", self.0))
    }

    /// The path, with `/` between its segments.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The path's segments, outermost first; the first is `uploads`.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// The last segment: the entry's own name.
    #[must_use]
    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }
}

impl fmt::Display for UploadsPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Why a text cannot be the name of a new folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FolderNameError {
    /// Nothing is left once the name is trimmed.
    #[error("the name is empty")]
    Empty,
    /// The name holds a `/`, `\` or control character or starts with a dot,
    /// or hides a `/`, `\`, NUL or leading dot behind a percent-encoding.
    #[error("the name holds a slash, a backslash or a control character, or starts with a dot")]
    Invalid,
    /// The name is longer than 255 bytes of UTF-8.
    #[error("the name is longer than 255 bytes")]
    TooLong,
}

/// The name of a new folder: trimmed, in NFC, and one plain path segment
/// (ADR 0015 §6, "Names in `uploads/`").
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FolderName(String);

impl FolderName {
    /// Trims and normalises `text`, then checks it.
    ///
    /// - `text`: the name as the editor typed it.
    ///
    /// # Errors
    ///
    /// The [`FolderNameError`] that the normalised name breaks.
    pub fn parse(text: &str) -> Result<Self, FolderNameError> {
        let name: String = trim(text).nfc().collect();
        if name.is_empty() {
            return Err(FolderNameError::Empty);
        }
        match plain_segments(&name) {
            Ok(segments) if segments.len() == 1 => Ok(Self(name)),
            Err(UploadsPathError::Rule(PathRuleError::SegmentTooLong)) => {
                Err(FolderNameError::TooLong)
            }
            _ => Err(FolderNameError::Invalid),
        }
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FolderName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// What a file is, by its extension: the groups of the media library's
/// allow-list (ADR 0015 §6), and [`FileKind::Other`] for the legacy files
/// outside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// JPEG, PNG, GIF or WebP.
    Image,
    /// `.pdf`.
    Pdf,
    /// `.doc` or `.docx`.
    Document,
    /// `.xls` or `.xlsx`.
    Spreadsheet,
    /// `.ppt` or `.pptx`.
    Presentation,
    /// Anything else, or no extension.
    Other,
}

impl FileKind {
    /// The kind of the file called `name`.
    ///
    /// - `name`: the file name; only its extension is read, in any case. The
    ///   content is not looked at: the kind is a label in a list.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        if ImageExtension::from_file_name(name).is_ok() {
            return Self::Image;
        }
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        match extension.unwrap_or_default().to_ascii_lowercase().as_str() {
            "pdf" => Self::Pdf,
            "doc" | "docx" => Self::Document,
            "xls" | "xlsx" => Self::Spreadsheet,
            "ppt" | "pptx" => Self::Presentation,
            _ => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_path_at_or_below_uploads_is_kept_as_written() {
        for path in [
            "uploads",
            "uploads/posts",
            "uploads/Felvételi 2026/100%.pdf",
            // NFD, as an existing name may be.
            "uploads/ke\u{301}pek",
            "uploads/a..b/c.d",
        ] {
            let parsed = UploadsPath::parse(path).expect(path);
            assert_eq!(parsed.as_str(), path);
            assert_eq!(parsed.to_string(), path);
            assert_eq!(parsed.segments().collect::<Vec<_>>().join("/"), path);
        }
        assert_eq!(UploadsPath::parse("uploads"), Ok(UploadsPath::root()));
        assert_eq!(UploadsPath::root().name(), "uploads");
        assert_eq!(
            UploadsPath::parse("uploads/a/b c").map(|path| path.name().to_owned()),
            Ok("b c".to_owned())
        );
    }

    #[test]
    fn each_escape_is_refused() {
        use PathRuleError::{
            Absolute, DotSegment, Empty, EmptySegment, ForbiddenCharacter, SegmentTooLong,
        };
        let long = format!("uploads/{}", "a".repeat(256));
        for (path, rule) in [
            ("", Empty),
            ("/uploads", Absolute),
            ("uploads/", EmptySegment),
            ("uploads//a", EmptySegment),
            ("..", DotSegment),
            ("uploads/..", DotSegment),
            ("uploads/../posts_images", DotSegment),
            ("uploads/./a", DotSegment),
            ("uploads/.htaccess", DotSegment),
            ("uploads/a\0b", ForbiddenCharacter),
            ("uploads/a\\..\\b", ForbiddenCharacter),
            ("uploads/a\nb", ForbiddenCharacter),
            (long.as_str(), SegmentTooLong),
        ] {
            assert_eq!(
                UploadsPath::parse(path),
                Err(UploadsPathError::Rule(rule)),
                "{path:?}"
            );
        }
        for path in [
            "uploads/a%2Fb",
            "uploads%2fa",
            "uploads/a%5Cb",
            "uploads/a%00",
            "uploads/%2e%2e",
            "uploads/%2Ehidden",
        ] {
            assert_eq!(
                UploadsPath::parse(path),
                Err(UploadsPathError::EncodedSeparator),
                "{path:?}"
            );
        }
        for path in ["posts_images", "Uploads", "uploads2/a", "a/uploads"] {
            assert_eq!(
                UploadsPath::parse(path),
                Err(UploadsPathError::OutsideUploads),
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_child_is_one_segment_below_its_folder() {
        let folder = UploadsPath::parse("uploads/posts").expect("valid");
        assert_eq!(
            folder.child("ke\u{301}p.jpg").map(|path| path.to_string()),
            Ok("uploads/posts/ke\u{301}p.jpg".to_owned())
        );
        for name in ["", "..", ".hidden", "a/b", "a%2Fb", "a\\b"] {
            assert!(folder.child(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_new_name_is_trimmed_and_normalised() {
        let name = FolderName::parse("  ke\u{301}pek 2026 ").expect("valid");
        assert_eq!(name.as_str(), "képek 2026");
        assert_eq!(
            UploadsPath::root().join(&name).as_str(),
            "uploads/képek 2026"
        );
        // 255 bytes are the limit, counted after NFC: 127 times 2, plus 1.
        let longest = format!("{}a", "e\u{301}".repeat(127));
        assert!(FolderName::parse(&longest).is_ok());
        assert_eq!(
            FolderName::parse(&format!("{longest}a")),
            Err(FolderNameError::TooLong)
        );
        for name in ["", " \t\u{a0}"] {
            assert_eq!(
                FolderName::parse(name),
                Err(FolderNameError::Empty),
                "{name:?}"
            );
        }
        for name in [
            ".", "..", ".git", "a/b", "/a", "a/", "a\\b", "a\0b", "a%2fb",
        ] {
            assert_eq!(
                FolderName::parse(name),
                Err(FolderNameError::Invalid),
                "{name:?}"
            );
        }
    }

    #[test]
    fn the_extension_gives_the_kind() {
        for (name, kind) in [
            ("a.jpg", FileKind::Image),
            ("a.JFIF", FileKind::Image),
            ("a.b.webp", FileKind::Image),
            ("Órarend.PDF", FileKind::Pdf),
            ("a.doc", FileKind::Document),
            ("a.docx", FileKind::Document),
            ("a.xls", FileKind::Spreadsheet),
            ("a.xlsx", FileKind::Spreadsheet),
            ("a.ppt", FileKind::Presentation),
            ("a.pptx", FileKind::Presentation),
            ("a.svg", FileKind::Other),
            ("a.", FileKind::Other),
            ("pdf", FileKind::Other),
        ] {
            assert_eq!(FileKind::from_name(name), kind, "{name}");
        }
    }

    /// Path-like text: the characters and encodings the rules are about.
    fn hostile_path() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                Just("uploads".to_owned()),
                Just("/".to_owned()),
                Just("..".to_owned()),
                Just("%2F".to_owned()),
                Just("%2e".to_owned()),
                Just("%00".to_owned()),
                Just("\\".to_owned()),
                Just("\0".to_owned()),
                "\\PC{0,3}",
            ],
            0..8,
        )
        .prop_map(|parts| parts.concat())
    }

    proptest! {
        #[test]
        fn an_accepted_path_stays_below_uploads(
            path in prop_oneof![hostile_path(), hostile_path().prop_map(|path| format!("uploads/{path}"))],
        ) {
            if let Ok(parsed) = UploadsPath::parse(&path) {
                prop_assert_eq!(parsed.as_str(), path.as_str());
                prop_assert_eq!(parsed.segments().next(), Some(UPLOADS));
                // Also when a server decodes the path once more.
                let decoded = percent_decode_str(&path).decode_utf8_lossy().into_owned();
                for text in [path, decoded] {
                    prop_assert!(!text.contains(['\\', '\0']), "{:?}", text);
                    prop_assert!(
                        text.split('/').all(|segment| !segment.is_empty() && !segment.starts_with('.')),
                        "{:?}", text
                    );
                }
            }
        }

        #[test]
        fn a_new_name_is_a_child_that_parses_back(text in prop_oneof![hostile_path(), "\\PC{0,20}"]) {
            if let Ok(name) = FolderName::parse(&text) {
                // Normalising again changes nothing.
                prop_assert_eq!(FolderName::parse(name.as_str()), Ok(name.clone()));
                let path = UploadsPath::root().join(&name);
                prop_assert_eq!(UploadsPath::parse(path.as_str()), Ok(path.clone()));
                prop_assert_eq!(UploadsPath::root().child(name.as_str()), Ok(path.clone()));
                prop_assert_eq!(path.name(), name.as_str());
            }
        }

        #[test]
        fn the_kind_ignores_case(name in "[a-z]{1,4}\\.(jpg|pdf|docx|xls|pptx|txt)") {
            prop_assert_eq!(FileKind::from_name(&name.to_uppercase()), FileKind::from_name(&name));
        }
    }
}
