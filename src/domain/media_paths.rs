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
//! A new name goes through [`FolderName`] or [`FileName`], which normalise it
//! to NFC. [`same_name`] compares names in either form: an existing NFD name
//! and a new NFC one look the same to an editor, so they are one name to the
//! library, and so are a moved entry's NFD name and an NFC name in the
//! folder it goes into.
//!
//! A rename or a move (ADR 0015 §5, "Rename, move") stays below `uploads/`
//! because both of its paths are [`UploadsPath`]s: [`renamed_path`] and
//! [`moved_path`] give the new path, and refuse `uploads` itself, the
//! folders that backend3 names by their path ([`FIXED_FOLDERS`]) and a folder
//! moved into itself. A renamed file keeps its extension
//! ([`keeps_extension`]). Entity images live outside `uploads/`
//! (`media_rules::EntityImageFolder`), so no path of the library names one,
//! and the row that names an owned file never loses it to a rename or a move.
//!
//! An image that the editor uploads into the body of a post or a page is a
//! file of the library too, in the folder of its record
//! ([`UploadsPath::of_body`]) and under a name whose extension a body may
//! show ([`FileName::parse_image`], editor.md §10.1).

use core::fmt;

use percent_encoding::percent_decode_str;
use unicode_normalization::UnicodeNormalization as _;

use super::{
    diaktoll,
    input::trim,
    library_types::{DocumentExtension, LibraryExtension, LibraryTypeError},
    media_rules::{MAX_SEGMENT_BYTES, PathRuleError, relative_segments},
    rich_text::{integrity::ContentEntity, policy::IMAGE_EXTENSIONS},
};

/// The folder below `media.root` that the media library manages.
pub const UPLOADS: &str = "uploads";

/// The folders of `uploads/` that backend3 itself names by their path, which
/// a rename or a move would take from under what names them: so far
/// [`diaktoll::PDF_FOLDER`], where every Diáktoll issue's PDF must lie (the
/// table's CHECK holds the folder too) and where the admin's PDF picker
/// opens. A rename or a move of one, or of a folder that holds one, is
/// refused ([`RelocationError::FixedFolder`]): no code or row could follow
/// it. The files inside are renamed and moved like any other, as long as no
/// record keeps the file where it is (`models::media_library::references`, ADR
/// 0015 §5).
pub const FIXED_FOLDERS: [&str; 1] = [diaktoll::PDF_FOLDER];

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

    /// The path of a new file in this folder.
    ///
    /// - `name`: the checked name, which keeps the same segment rules.
    #[must_use]
    pub fn join_file(&self, name: &FileName) -> Self {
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

    /// The folder of the images that the editor uploads into the body of one
    /// post or page: `uploads/posts/<id>` or `uploads/pages/<id>` (ADR 0015
    /// §5). The import puts the inline images of a legacy body there too
    /// (ADR 0017), as `inline-<n>.<ext>`.
    ///
    /// - `entity`: the table of the record.
    /// - `id`: the record's id.
    #[must_use]
    pub fn of_body(entity: ContentEntity, id: i64) -> Self {
        // Each part is one plain segment: a table's name and a number.
        Self(format!("{UPLOADS}/{}/{id}", entity.as_str()))
    }

    /// The folder that holds this entry, or `None` for `uploads` itself,
    /// which no folder of the library holds.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        // A prefix of a checked path that ends before a `/` keeps every rule.
        self.0
            .rsplit_once('/')
            .map(|(parent, _)| Self(parent.to_owned()))
    }

    /// Whether this path is `folder` itself or lies below it.
    ///
    /// - `folder`: a folder's path.
    #[must_use]
    pub fn is_within(&self, folder: &Self) -> bool {
        // Compared segment by segment: `uploads/ab` is not within `uploads/a`.
        self.0
            .strip_prefix(folder.0.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

/// Why an entry of the library cannot be renamed, moved or deleted, by its
/// paths alone (ADR 0015 §5, "Rename, move: within `uploads/` only"; a
/// delete keeps the same folders in place, ADR 0111).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RelocationError {
    /// The entry is `uploads` itself, the library's top folder, whose path
    /// every URL of the library starts with.
    #[error("the media library's top folder cannot be renamed, moved or deleted")]
    TopFolder,
    /// The entry is one of the [`FIXED_FOLDERS`], or holds one.
    #[error(
        "a folder that backend3 names by its path, such as uploads/diaktoll of the Diáktoll \
         issues' PDFs, cannot be renamed, moved or deleted"
    )]
    FixedFolder,
    /// The target folder is the entry itself or lies below it.
    #[error("a folder cannot be moved into itself or into a folder below it")]
    IntoItself,
}

/// Refuses to rename or move `entry` when it is `uploads` itself or one of
/// the [`FIXED_FOLDERS`], or holds one, and gives its folder otherwise.
///
/// - `entry`: the file or folder to rename or move.
fn movable_parent(entry: &UploadsPath) -> Result<UploadsPath, RelocationError> {
    let parent = entry.parent().ok_or(RelocationError::TopFolder)?;
    // Compared as paths, so that a folder above a fixed one is refused too,
    // should one ever lie deeper than `uploads/<name>`.
    let holds_fixed = FIXED_FOLDERS
        .iter()
        .any(|fixed| UploadsPath::parse(fixed).is_ok_and(|fixed| fixed.is_within(entry)));
    if holds_fixed {
        return Err(RelocationError::FixedFolder);
    }
    Ok(parent)
}

/// The path that renaming `entry` to `name` gives it: the same folder, the
/// new name.
///
/// - `entry`: the file or folder to rename.
/// - `name`: its new name, checked as every new name is ([`FolderName`]).
///
/// # Errors
///
/// [`RelocationError::TopFolder`] for `uploads` itself, and
/// [`RelocationError::FixedFolder`] for one of the [`FIXED_FOLDERS`].
pub fn renamed_path(
    entry: &UploadsPath,
    name: &FolderName,
) -> Result<UploadsPath, RelocationError> {
    movable_parent(entry).map(|parent| parent.join(name))
}

/// The path that moving `entry` into `folder` gives it: the entry keeps its
/// own name byte for byte, also one that is not in NFC, because its URL ends
/// in that name ("Existing paths").
///
/// - `entry`: the file or folder to move.
/// - `folder`: the folder it goes into.
///
/// # Errors
///
/// [`RelocationError::TopFolder`] for `uploads` itself,
/// [`RelocationError::FixedFolder`] for one of the [`FIXED_FOLDERS`], and
/// [`RelocationError::IntoItself`] when `folder` is `entry` or lies below it.
/// The file system refuses the last as well (`EINVAL`), but only once it is
/// asked; this answers it with its own code first.
pub fn moved_path(
    entry: &UploadsPath,
    folder: &UploadsPath,
) -> Result<UploadsPath, RelocationError> {
    movable_parent(entry)?;
    if folder.is_within(entry) {
        return Err(RelocationError::IntoItself);
    }
    // The entry's name is a segment of a checked path, so the result is one.
    Ok(UploadsPath(format!("{}/{}", folder.0, entry.name())))
}

/// The folder of `entry`, which a delete moves to the media trash: the
/// folders that a rename or a move must leave in place stay too
/// (ADR 0111 §1), because a trashed folder is gone from its path just as a
/// moved one is.
///
/// - `entry`: the file or folder to delete.
///
/// # Errors
///
/// [`RelocationError::TopFolder`] for `uploads` itself, and
/// [`RelocationError::FixedFolder`] for one of the [`FIXED_FOLDERS`] or a
/// folder that holds one.
pub fn trashable_parent(entry: &UploadsPath) -> Result<UploadsPath, RelocationError> {
    movable_parent(entry)
}

/// A file name's extension: what follows its last dot, or `None` when it has
/// no dot.
///
/// - `name`: a file's name.
#[must_use]
pub fn extension_of(name: &str) -> Option<&str> {
    name.rsplit_once('.').map(|(_, extension)| extension)
}

/// Whether a file renamed from `old` to `new` keeps its extension, compared
/// without ASCII case (`.JPG` and `.jpg` are one).
///
/// Why a rename may not change it: ADR 0015 §6 accepts a file only when its
/// content agrees with its extension, and the media server types a file by
/// its extension. A rename reads no content, so a new extension could make a
/// PDF a page that the server sends as HTML, or an image a document; keeping
/// the extension keeps the two in agreement, also for a legacy file whose
/// extension is not on today's allow-list. A folder has no type, and no such
/// rule.
///
/// - `old`: the file's name now.
/// - `new`: its new name.
#[must_use]
pub fn keeps_extension(old: &str, new: &str) -> bool {
    match (extension_of(old), extension_of(new)) {
        (Some(old), Some(new)) => old.eq_ignore_ascii_case(new),
        (None, None) => true,
        _ => false,
    }
}

impl fmt::Display for UploadsPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Why a text cannot be the name of a new folder or file.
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

/// `text` trimmed, in NFC and checked to be one plain path segment.
///
/// - `text`: the name of a new folder or file, as the editor gave it.
fn new_name(text: &str) -> Result<String, FolderNameError> {
    let name: String = trim(text).nfc().collect();
    if name.is_empty() {
        return Err(FolderNameError::Empty);
    }
    match plain_segments(&name) {
        Ok(segments) if segments.len() == 1 => Ok(name),
        Err(UploadsPathError::Rule(PathRuleError::SegmentTooLong)) => Err(FolderNameError::TooLong),
        _ => Err(FolderNameError::Invalid),
    }
}

/// The name of an uploaded file as it was on the editor's computer.
///
/// A browser writes a double quote in the file name of a form as `%22`, a
/// carriage return as `%0D` and a line feed as `%0A`, and leaves `%` itself as
/// it is (the HTML standard, "Multipart form data"). This undoes the three,
/// and [`FileName::parse`] then refuses the line breaks. A name that really
/// holds one of the three texts cannot be told apart.
///
/// - `sent`: the file name of the multipart part.
#[must_use]
pub fn form_file_name(sent: &str) -> String {
    sent.replace("%22", "\"")
        .replace("%0D", "\r")
        .replace("%0A", "\n")
}

/// Whether a name on the volume and a wanted name are the same once both are
/// in NFC. Case counts, as it does in a URL.
///
/// Both sides are normalised, because the wanted name is not always a new
/// one: an upload's or a rename's is in NFC ([`FolderName`], [`FileName`]),
/// but a moved entry keeps its own name byte for byte ([`moved_path`]), so an
/// NFD name moved next to its NFC twin must count as taken too.
///
/// - `existing`: a name as the volume has it.
/// - `wanted`: the name that an entry is to get, in either Unicode form.
#[must_use]
pub fn same_name(existing: &str, wanted: &str) -> bool {
    existing.nfc().eq(wanted.nfc())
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
        new_name(text).map(Self)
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

/// Why a text cannot be the name of an uploaded file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FileNameError {
    /// The name breaks a rule of every new name.
    #[error(transparent)]
    Name(#[from] FolderNameError),
    /// The extension is not on the media library's allow-list.
    #[error(transparent)]
    Type(#[from] LibraryTypeError),
}

/// Why a text cannot be the name of an image that the editor uploads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImageNameError {
    /// The name breaks a rule of every new name.
    #[error(transparent)]
    Name(#[from] FolderNameError),
    /// The extension is none of those that a body may show. The media library
    /// takes more of them, so this is no error of its rules.
    #[error(
        "the editor takes only JPEG, PNG, GIF and WebP images with a .jpg, .jpeg, .png, .gif or \
         .webp name"
    )]
    Extension,
}

/// The name of a file uploaded to the media library: trimmed, in NFC, one
/// plain path segment, with an extension on the allow-list (ADR 0015 §6).
/// The name keeps its case, extension included.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileName {
    /// The whole name.
    name: String,
    /// What its extension says the file is.
    extension: LibraryExtension,
}

impl FileName {
    /// Trims and normalises `text`, then checks it.
    ///
    /// - `text`: the file's name as the client sent it.
    ///
    /// # Errors
    ///
    /// The [`FileNameError`] that the normalised name breaks.
    pub fn parse(text: &str) -> Result<Self, FileNameError> {
        let name = new_name(text)?;
        let extension =
            LibraryExtension::from_file_name(&name).ok_or(LibraryTypeError::ExtensionNotAllowed)?;
        Ok(Self { name, extension })
    }

    /// [`FileName::parse`] for an image that the editor uploads into a body,
    /// which takes fewer extensions than the library: only those that the
    /// sanitiser's image rule keeps ([`IMAGE_EXTENSIONS`], editor.md §3.6 and
    /// §10.1). So a stored image is never one that the body cannot show, such
    /// as a `.jfif`, which the library takes.
    ///
    /// - `text`: the file's name as the client sent it.
    ///
    /// # Errors
    ///
    /// The [`ImageNameError`] that the normalised name breaks.
    pub fn parse_image(text: &str) -> Result<Self, ImageNameError> {
        let name = Self::parse(text).map_err(|error| match error {
            FileNameError::Name(error) => ImageNameError::Name(error),
            FileNameError::Type(_) => ImageNameError::Extension,
        })?;
        match name.extension {
            LibraryExtension::Image(image) if IMAGE_EXTENSIONS.contains(&image.as_str()) => {
                Ok(name)
            }
            _ => Err(ImageNameError::Extension),
        }
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.name
    }

    /// What the name's extension says the file is.
    #[must_use]
    pub const fn extension(&self) -> LibraryExtension {
        self.extension
    }

    /// The name with ` (number)` before its extension, for „Mindkettő
    /// megtartása”: `terv.pdf` becomes `terv (1).pdf`. A name that would grow
    /// past 255 bytes loses characters before the suffix.
    ///
    /// - `number`: the number, 1 for the first copy.
    #[must_use]
    pub fn numbered(&self, number: u32) -> Self {
        // Always found: the extension was read from behind this dot.
        let dot = self.name.rfind('.').unwrap_or(self.name.len());
        let (stem, extension) = self.name.split_at(dot);
        let suffix = format!(" ({number}){extension}");
        let mut end = stem
            .len()
            .min(MAX_SEGMENT_BYTES.saturating_sub(suffix.len()));
        while !stem.is_char_boundary(end) {
            end -= 1;
        }
        Self {
            name: format!("{}{suffix}", &stem[..end]),
            extension: self.extension,
        }
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.name)
    }
}

/// What an upload does when its folder already has the name (ADR 0015 §6,
/// "Name conflicts").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OnConflict {
    /// Store nothing, so that the editor can choose.
    Refuse,
    /// „Csere”: take the place of the file, whose name and URL stay.
    Replace,
    /// „Mindkettő megtartása”: take the first free name with ` (1)`, ` (2)`,
    /// … before the extension ([`FileName::numbered`]).
    KeepBoth,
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
        use DocumentExtension as Document;
        match LibraryExtension::from_file_name(name) {
            Some(LibraryExtension::Image(_)) => Self::Image,
            Some(LibraryExtension::Document(document)) => match document {
                Document::Pdf => Self::Pdf,
                Document::Doc | Document::Docx => Self::Document,
                Document::Xls | Document::Xlsx => Self::Spreadsheet,
                Document::Ppt | Document::Pptx => Self::Presentation,
            },
            None => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::{prelude::*, sample::select};

    use super::*;
    use crate::domain::{
        rich_text::{policy::SanitizePolicy, url_rules::image_src},
        storage_rules::library_file_url,
    };

    /// The checked path `text`.
    fn path(text: &str) -> UploadsPath {
        UploadsPath::parse(text).expect(text)
    }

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
    fn a_file_name_is_normalised_and_keeps_its_case() {
        let name = FileName::parse("  O\u{301}rarend 2026.PDF ").expect("valid");
        assert_eq!(name.as_str(), "Órarend 2026.PDF");
        assert_eq!(name.to_string(), "Órarend 2026.PDF");
        assert_eq!(
            name.extension(),
            LibraryExtension::Document(DocumentExtension::Pdf)
        );
        assert_eq!(
            UploadsPath::root().join_file(&name).as_str(),
            "uploads/Órarend 2026.PDF"
        );
        let long = format!("{}.pdf", "a".repeat(252));
        for (text, error) in [
            (" ", FolderNameError::Empty),
            (".pdf", FolderNameError::Invalid),
            ("..", FolderNameError::Invalid),
            ("a/b.pdf", FolderNameError::Invalid),
            ("C:\\a.pdf", FolderNameError::Invalid),
            ("a\0.pdf", FolderNameError::Invalid),
            ("a%2Fb.pdf", FolderNameError::Invalid),
            (long.as_str(), FolderNameError::TooLong),
        ] {
            assert_eq!(
                FileName::parse(text),
                Err(FileNameError::Name(error)),
                "{text:?}"
            );
        }
        for text in ["pdf", "a.svg", "a.pdf.exe", "a."] {
            assert_eq!(
                FileName::parse(text),
                Err(FileNameError::Type(LibraryTypeError::ExtensionNotAllowed)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn an_image_for_a_body_has_an_extension_that_a_body_may_show() {
        for (text, name) in [
            ("  Bála\u{301}k 2026.JPG ", "Bálák 2026.JPG"),
            ("a.jpeg", "a.jpeg"),
            ("rajz.v2.PnG", "rajz.v2.PnG"),
            ("a.gif", "a.gif"),
            ("a.webp", "a.webp"),
            // The name of a file that the import wrote is no other name.
            ("inline-1.png", "inline-1.png"),
        ] {
            let parsed = FileName::parse_image(text).expect(text);
            assert_eq!(parsed.as_str(), name);
            assert_eq!(FileName::parse(text), Ok(parsed));
        }
        for (text, error) in [
            ("", FolderNameError::Empty),
            ("...", FolderNameError::Invalid),
            (".png", FolderNameError::Invalid),
            ("a/b.png", FolderNameError::Invalid),
            ("..\\a.png", FolderNameError::Invalid),
            ("a\u{7}.png", FolderNameError::Invalid),
        ] {
            assert_eq!(FileName::parse_image(text), Err(error.into()), "{text:?}");
        }
        // The library takes the first two, a body shows neither.
        for text in [
            "a.jfif", "a.pdf", "a.svg", "a.html", "a.xml", "a.heic", "png", "a.",
        ] {
            assert_eq!(
                FileName::parse_image(text),
                Err(ImageNameError::Extension),
                "{text:?}"
            );
        }
        // The refusal names exactly the extensions that a body shows.
        let message = ImageNameError::Extension.to_string();
        for extension in IMAGE_EXTENSIONS {
            assert!(message.contains(&format!(".{extension}")), "{extension}");
        }
        assert_eq!(message.matches(" .").count(), IMAGE_EXTENSIONS.len());
    }

    #[test]
    fn the_images_of_a_body_have_their_record_s_folder() {
        for (entity, id, folder) in [
            (ContentEntity::Posts, 612, "uploads/posts/612"),
            (ContentEntity::Pages, 1, "uploads/pages/1"),
        ] {
            let path = UploadsPath::of_body(entity, id);
            assert_eq!(path.as_str(), folder);
            assert_eq!(UploadsPath::parse(folder), Ok(path));
        }
    }

    #[test]
    fn a_file_name_comes_back_from_its_form_encoding() {
        for (sent, name) in [
            ("terv.pdf", "terv.pdf"),
            ("Terv %22végleges%22.pdf", "Terv \"végleges\".pdf"),
            // The browser encodes nothing else.
            ("100%25 %2F %0a.pdf", "100%25 %2F %0a.pdf"),
        ] {
            assert_eq!(form_file_name(sent), name);
        }
        for sent in ["a%0Ab.pdf", "a%0D%0Ab.pdf"] {
            assert_eq!(
                FileName::parse(&form_file_name(sent)),
                Err(FileNameError::Name(FolderNameError::Invalid)),
                "{sent}"
            );
        }
    }

    #[test]
    fn a_copy_gets_its_number_before_the_extension() {
        for (text, number, numbered) in [
            ("terv.pdf", 1, "terv (1).pdf"),
            ("terv.v2.pdf", 12, "terv.v2 (12).pdf"),
            ("terv (1).pdf", 1, "terv (1) (1).pdf"),
        ] {
            let name = FileName::parse(text).expect(text);
            assert_eq!(name.numbered(number).as_str(), numbered);
            assert_eq!(FileName::parse(numbered), Ok(name.numbered(number)));
        }
        // 251 bytes of two-byte letters and one more: the cut never splits one.
        let long = FileName::parse(&format!("a{}.pdf", "é".repeat(125))).expect("255 bytes");
        assert_eq!(long.as_str().len(), 255);
        assert_eq!(
            long.numbered(1).as_str(),
            format!("a{} (1).pdf", "é".repeat(123))
        );
    }

    #[test]
    fn an_existing_name_is_compared_in_nfc() {
        assert!(same_name("ke\u{301}p.jpg", "kép.jpg"));
        assert!(same_name("kép.jpg", "kép.jpg"));
        assert!(!same_name("Kép.jpg", "kép.jpg"));
        assert!(!same_name("kep.jpg", "kép.jpg"));
        // A moved entry's NFD name next to its NFC twin, and two NFD names.
        assert!(same_name("kép.jpg", "ke\u{301}p.jpg"));
        assert!(same_name("ke\u{301}p.jpg", "ke\u{301}p.jpg"));
        assert!(!same_name("Ke\u{301}p.jpg", "ke\u{301}p.jpg"));
    }

    #[test]
    fn a_path_has_a_parent_below_uploads_and_contains_its_own_paths() {
        assert_eq!(UploadsPath::root().parent(), None);
        assert_eq!(
            path("uploads/a b/ke\u{301}p.jpg").parent(),
            Some(path("uploads/a b"))
        );
        assert_eq!(path("uploads/a").parent(), Some(UploadsPath::root()));
        for (inner, outer, within) in [
            ("uploads", "uploads", true),
            ("uploads/a", "uploads", true),
            ("uploads/a/b", "uploads/a", true),
            ("uploads/ab", "uploads/a", false),
            ("uploads/a", "uploads/a/b", false),
            ("uploads/a.b", "uploads/a", false),
        ] {
            assert_eq!(
                path(inner).is_within(&path(outer)),
                within,
                "{inner} in {outer}"
            );
        }
    }

    #[test]
    fn a_rename_keeps_the_folder_and_a_move_keeps_the_name() {
        let entry = path("uploads/posts/ke\u{301}p.jpg");
        let name = FolderName::parse(" új  kép.jpg ").expect("valid");
        assert_eq!(
            renamed_path(&entry, &name),
            Ok(path("uploads/posts/új  kép.jpg"))
        );
        // The name stays as the volume has it, NFD included.
        assert_eq!(
            moved_path(&entry, &path("uploads/docs")),
            Ok(path("uploads/docs/ke\u{301}p.jpg"))
        );
        assert_eq!(
            moved_path(&entry, &UploadsPath::root()),
            Ok(path("uploads/ke\u{301}p.jpg"))
        );
        // Into the folder it is in already: the path is its own, which the
        // volume then answers as taken.
        assert_eq!(
            moved_path(&entry, &path("uploads/posts")),
            Ok(entry.clone())
        );
        let top = UploadsPath::root();
        assert_eq!(renamed_path(&top, &name), Err(RelocationError::TopFolder));
        assert_eq!(
            moved_path(&top, &path("uploads/a")),
            Err(RelocationError::TopFolder)
        );
        let folder = path("uploads/a");
        for into in ["uploads/a", "uploads/a/b", "uploads/a/b/c"] {
            assert_eq!(
                moved_path(&folder, &path(into)),
                Err(RelocationError::IntoItself),
                "{into}"
            );
        }
        assert_eq!(
            moved_path(&folder, &path("uploads/ab")),
            Ok(path("uploads/ab/a"))
        );
    }

    #[test]
    fn a_fixed_folder_stays_where_it_is_and_its_files_do_not() {
        for fixed in FIXED_FOLDERS {
            // A typo here would let the folder go.
            assert!(UploadsPath::parse(fixed).is_ok(), "{fixed}");
        }
        let pdfs = path(diaktoll::PDF_FOLDER);
        let name = FolderName::parse("diáktoll régi").expect("valid");
        assert_eq!(
            renamed_path(&pdfs, &name),
            Err(RelocationError::FixedFolder)
        );
        assert_eq!(
            moved_path(&pdfs, &path("uploads/docs")),
            Err(RelocationError::FixedFolder)
        );
        // `uploads` holds it, and stays refused as the top folder.
        assert_eq!(
            renamed_path(&UploadsPath::root(), &name),
            Err(RelocationError::TopFolder)
        );
        // A delete keeps both in place too (ADR 0111 §1).
        assert_eq!(trashable_parent(&pdfs), Err(RelocationError::FixedFolder));
        assert_eq!(
            trashable_parent(&UploadsPath::root()),
            Err(RelocationError::TopFolder)
        );
        assert_eq!(
            trashable_parent(&path("uploads/diaktoll/2021 ősz.pdf")),
            Ok(pdfs.clone())
        );
        // Its files and folders, and folders of a similar name, are free.
        let pdf = path("uploads/diaktoll/2021 ősz.pdf");
        assert_eq!(
            moved_path(&pdf, &path("uploads/docs")),
            Ok(path("uploads/docs/2021 ősz.pdf"))
        );
        assert_eq!(
            renamed_path(&pdf, &FolderName::parse("2021 tavasz.pdf").expect("valid")),
            Ok(path("uploads/diaktoll/2021 tavasz.pdf"))
        );
        for free in [
            "uploads/diaktoll/régi",
            "uploads/diaktoll2",
            "uploads/Diaktoll",
        ] {
            assert_eq!(
                renamed_path(&path(free), &name).map(|_| ()),
                Ok(()),
                "{free}"
            );
            assert!(
                moved_path(&path(free), &path("uploads/docs")).is_ok(),
                "{free}"
            );
        }
        // Something may still be moved into it.
        assert_eq!(
            moved_path(&path("uploads/a.pdf"), &pdfs),
            Ok(path("uploads/diaktoll/a.pdf"))
        );
    }

    #[test]
    fn a_renamed_file_keeps_its_extension_in_any_case() {
        for (old, new, kept) in [
            ("Meghívó.pdf", "Meghívó 2026.pdf", true),
            ("kép.JPG", "kép.jpg", true),
            ("a.b.docx", "c.DOCX", true),
            ("README", "OLVASS", true),
            ("a.pdf", "a.html", false),
            ("a.jpg", "a.jpeg", false),
            ("a.pdf", "a", false),
            ("a", "a.pdf", false),
            ("a.pdf", "a.pdf.exe", false),
        ] {
            assert_eq!(keeps_extension(old, new), kept, "{old} -> {new}");
        }
        assert_eq!(extension_of("a.b.PDF"), Some("PDF"));
        assert_eq!(extension_of("a."), Some(""));
        assert_eq!(extension_of("a"), None);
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
        fn a_file_name_and_its_copies_are_children_that_parse_back(
            stem in prop_oneof![hostile_path(), "\\PC{1,20}", "[é%2a]{100,130}"],
            number in any::<u32>(),
        ) {
            if let Ok(name) = FileName::parse(&format!("{stem}.pdf")) {
                let copy = name.numbered(number);
                prop_assert!(!same_name(copy.as_str(), name.as_str()));
                for name in [name, copy] {
                    prop_assert_eq!(FileName::parse(name.as_str()), Ok(name.clone()));
                    prop_assert!(same_name(&name.as_str().nfd().collect::<String>(), name.as_str()));
                    prop_assert_eq!(
                        UploadsPath::root().child(name.as_str()),
                        Ok(UploadsPath::root().join_file(&name))
                    );
                }
            }
        }

        #[test]
        fn a_body_keeps_the_address_of_every_image_that_the_editor_may_upload(
            stem in prop_oneof![hostile_path(), "\\PC{1,20}", "[é%2a?#&\"'<> ()]{1,130}"],
            extension in "(jpg|JPG|jpeg|Jpeg|png|gif|webp|WEBP)",
            entity in select(ContentEntity::ALL.to_vec()),
            id in 1..i64::MAX,
            number in any::<u32>(),
        ) {
            // editor.md §10.1: `src` passes the sanitiser's image rule as it
            // is, and names this file and no other.
            if let Ok(name) = FileName::parse_image(&format!("{stem}.{extension}")) {
                let folder = UploadsPath::of_body(entity, id);
                for name in [name.numbered(number), name] {
                    let path = folder.join_file(&name);
                    let src = library_file_url(&path);
                    prop_assert_eq!(
                        image_src(&SanitizePolicy::content_v1(), &src),
                        Some(src.clone())
                    );
                    let decoded = percent_decode_str(&src).decode_utf8().expect("UTF-8");
                    prop_assert_eq!(decoded, format!("/storage/{path}"));
                }
            }
        }

        #[test]
        fn a_name_without_a_percent_sign_survives_the_form_encoding(name in "[^%]{0,20}") {
            let sent = name
                .replace('"', "%22")
                .replace('\r', "%0D")
                .replace('\n', "%0A");
            prop_assert_eq!(form_file_name(&sent), name);
        }

        #[test]
        fn the_kind_ignores_case(name in "[a-z]{1,4}\\.(jpg|pdf|docx|xls|pptx|txt)") {
            prop_assert_eq!(FileKind::from_name(&name.to_uppercase()), FileKind::from_name(&name));
        }

        #[test]
        fn a_rename_or_a_move_stays_below_uploads(
            entry in prop_oneof![
                hostile_path().prop_map(|path| format!("uploads/{path}")),
                // The fixed folder, what lies in it, and its look-alikes.
                "uploads/diaktoll(/[a-zé]{1,4})?",
                "uploads/[dD]iaktoll[a-z2]{1,2}",
            ],
            other in prop_oneof![hostile_path(), hostile_path().prop_map(|path| format!("uploads/{path}"))],
        ) {
            let (Ok(entry), Ok(folder)) = (UploadsPath::parse(&entry), UploadsPath::parse(&other)) else {
                return Ok(());
            };
            let parent = entry.parent().expect("below uploads");
            prop_assert!(entry.is_within(&parent) && entry.is_within(&UploadsPath::root()));
            let fixed = FIXED_FOLDERS
                .iter()
                .any(|fixed| path(fixed).is_within(&entry));
            // A delete keeps the same folders in place (ADR 0111 §1).
            if fixed {
                prop_assert_eq!(trashable_parent(&entry), Err(RelocationError::FixedFolder));
            } else {
                prop_assert_eq!(trashable_parent(&entry), Ok(parent.clone()));
            }
            if let Ok(name) = FolderName::parse(entry.name()) {
                match renamed_path(&entry, &name) {
                    Ok(renamed) => {
                        prop_assert!(!fixed);
                        prop_assert_eq!(UploadsPath::parse(renamed.as_str()), Ok(renamed.clone()));
                        prop_assert_eq!(renamed.parent(), Some(parent.clone()));
                    }
                    Err(error) => {
                        prop_assert_eq!(error, RelocationError::FixedFolder);
                        prop_assert!(fixed);
                    }
                }
            }
            match moved_path(&entry, &folder) {
                Ok(moved) => {
                    // A checked path, in the target folder, under the old name.
                    prop_assert!(!fixed);
                    prop_assert_eq!(UploadsPath::parse(moved.as_str()), Ok(moved.clone()));
                    prop_assert_eq!(moved.parent(), Some(folder.clone()));
                    prop_assert_eq!(moved.name(), entry.name());
                    prop_assert!(!folder.is_within(&entry));
                }
                Err(RelocationError::FixedFolder) => prop_assert!(fixed),
                Err(error) => {
                    prop_assert_eq!(error, RelocationError::IntoItself);
                    prop_assert!(!fixed && folder.is_within(&entry));
                }
            }
        }

        #[test]
        fn a_kept_extension_is_one_that_ignores_case(
            stem in "[a-zé ]{1,8}",
            old in "[a-zA-Z]{0,5}",
            new in "[a-zA-Z]{0,5}",
        ) {
            let old_name = format!("{stem}.{old}");
            let shouted = format!("x{stem}.{}", old.to_uppercase());
            prop_assert!(keeps_extension(&old_name, &shouted));
            prop_assert_eq!(
                keeps_extension(&old_name, &format!("{stem}.{new}")),
                old.eq_ignore_ascii_case(&new)
            );
            prop_assert!(!keeps_extension(&old_name, &stem));
        }

        #[test]
        fn a_name_is_the_same_in_either_form_and_either_order(
            name in prop_oneof!["\\PC{0,12}", "[aeiouAEIOU\u{301}\u{308}\u{30B}]{0,8}"],
            other in prop_oneof!["\\PC{0,12}", "[aeiouAEIOU\u{301}\u{308}\u{30B}]{0,8}"],
        ) {
            let nfc: String = name.nfc().collect();
            let nfd: String = name.nfd().collect();
            for (existing, wanted) in [(&nfd, &nfc), (&nfc, &nfd), (&nfd, &nfd), (&name, &nfd)] {
                prop_assert!(same_name(existing, wanted), "{:?} {:?}", existing, wanted);
            }
            prop_assert_eq!(same_name(&name, &other), same_name(&other, &name));
            prop_assert_eq!(
                same_name(&nfd, &other),
                nfc == other.nfc().collect::<String>()
            );
        }
    }
}
