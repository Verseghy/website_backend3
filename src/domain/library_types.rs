//! Which files the media library accepts, and whether a file's content is
//! what its extension says (ADR 0015 §6, "Media library allow-list" and
//! "Type check").
//!
//! [`LibraryExtension`] is the allow-list: the entity images' extensions and
//! the [`DocumentExtension`]s. An image's content is checked by the image
//! rules (`super::media_rules`). A document's is checked twice:
//!
//! 1. **Its first bytes** ([`DocumentExtension::starts`]): `%PDF-`, the OLE2
//!    signature of `.doc`, `.xls` and `.ppt`, or a ZIP entry for `.docx`,
//!    `.xlsx` and `.pptx`. This runs before anything is written.
//! 2. **What the container holds**, for the Office types, once the file has
//!    arrived. Both containers hold other things too: any archive starts as a
//!    `.docx` does, and a Windows installer package as a `.doc`, and ADR 0015
//!    §6 never accepts archives or executables. So an OOXML file must list
//!    `[Content_Types].xml` and its application's folder in its ZIP
//!    directory ([`zip_directory`], [`office_of_zip`]), and an OLE2 file must
//!    have its application's stream ([`holds_ole_stream`]).
//!
//! The check tells an honest mistake or a renamed file from a document. It is
//! no malware scan: what keeps an uploaded file harmless in a browser are the
//! headers it is served with (ADR 0013 §7). A password-protected OOXML
//! file is an OLE2 container of another kind, and is refused.
//!
//! The functions take bytes, not files: the model
//! (`src/models/media_library/upload.rs`) reads the parts they ask for.

use core::{fmt, ops::Range};

use super::media_rules::ImageExtension;

/// The applications whose documents the library accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Office {
    /// Word.
    Word,
    /// Excel.
    Excel,
    /// `PowerPoint`.
    PowerPoint,
}

impl Office {
    /// The top folder of the application's parts in an OOXML file.
    const fn zip_folder(self) -> &'static str {
        match self {
            Self::Word => "word",
            Self::Excel => "xl",
            Self::PowerPoint => "ppt",
        }
    }

    /// The names of the stream that holds the document in an OLE2 file;
    /// Excel 5 and 95 wrote `Book`.
    const fn ole_streams(self) -> &'static [&'static str] {
        match self {
            Self::Word => &["WordDocument"],
            Self::Excel => &["Workbook", "Book"],
            Self::PowerPoint => &["PowerPoint Document"],
        }
    }
}

/// How a document type stores its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Container {
    /// A PDF, judged by its first bytes alone.
    Pdf,
    /// An OLE2 compound file with the application's stream.
    Ole2(Office),
    /// A ZIP file with the application's OOXML parts.
    Zip(Office),
}

/// A document extension that the media library accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentExtension {
    /// `.pdf`.
    Pdf,
    /// `.doc`.
    Doc,
    /// `.docx`.
    Docx,
    /// `.xls`.
    Xls,
    /// `.xlsx`.
    Xlsx,
    /// `.ppt`.
    Ppt,
    /// `.pptx`.
    Pptx,
}

/// How many leading bytes [`DocumentExtension::starts`] needs: the OLE2
/// signature, the longest.
pub const DOCUMENT_SIGNATURE_BYTES: usize = 8;

impl DocumentExtension {
    /// Every document extension.
    pub const ALL: [Self; 7] = [
        Self::Pdf,
        Self::Doc,
        Self::Docx,
        Self::Xls,
        Self::Xlsx,
        Self::Ppt,
        Self::Pptx,
    ];

    /// The extension in lower case, without the dot.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Doc => "doc",
            Self::Docx => "docx",
            Self::Xls => "xls",
            Self::Xlsx => "xlsx",
            Self::Ppt => "ppt",
            Self::Pptx => "pptx",
        }
    }

    /// The container that a file with this extension must be.
    #[must_use]
    pub const fn container(self) -> Container {
        match self {
            Self::Pdf => Container::Pdf,
            Self::Doc => Container::Ole2(Office::Word),
            Self::Xls => Container::Ole2(Office::Excel),
            Self::Ppt => Container::Ole2(Office::PowerPoint),
            Self::Docx => Container::Zip(Office::Word),
            Self::Xlsx => Container::Zip(Office::Excel),
            Self::Pptx => Container::Zip(Office::PowerPoint),
        }
    }

    /// Whether `head` starts as a file with this extension does.
    ///
    /// - `head`: the first [`DOCUMENT_SIGNATURE_BYTES`] of the file or more,
    ///   or all of a shorter one.
    #[must_use]
    pub fn starts(self, head: &[u8]) -> bool {
        head.starts_with(match self.container() {
            Container::Pdf => b"%PDF-",
            Container::Ole2(_) => &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1],
            Container::Zip(_) => b"PK\x03\x04",
        })
    }
}

/// An extension that the media library accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LibraryExtension {
    /// An image, which is optimised before it is stored.
    Image(ImageExtension),
    /// A document, which is stored as it came.
    Document(DocumentExtension),
}

impl LibraryExtension {
    /// The accepted extension of `file_name`, in any case, or `None`.
    ///
    /// - `file_name`: the file's name; only the part after its last `.` is
    ///   read.
    #[must_use]
    pub fn from_file_name(file_name: &str) -> Option<Self> {
        if let Ok(image) = ImageExtension::from_file_name(file_name) {
            return Some(Self::Image(image));
        }
        let (_, extension) = file_name.rsplit_once('.')?;
        DocumentExtension::ALL
            .into_iter()
            .find(|allowed| allowed.as_str().eq_ignore_ascii_case(extension))
            .map(Self::Document)
    }

    /// The extension in lower case, without the dot.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image(extension) => extension.as_str(),
            Self::Document(extension) => extension.as_str(),
        }
    }
}

impl fmt::Display for LibraryExtension {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why the media library does not accept a file's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LibraryTypeError {
    /// The name has no extension, or one that is not on the allow-list.
    #[error(
        "only images (jpg, jpeg, jfif, png, gif, webp), PDF files and Office documents (doc, docx, xls, xlsx, ppt, pptx) are accepted"
    )]
    ExtensionNotAllowed,
    /// The content is not what the extension says.
    #[error("the file is named .{0} but its content is something else")]
    ContentMismatch(LibraryExtension),
}

/// The size of a ZIP end-of-directory record without its comment.
const ZIP_END_BYTES: usize = 22;

/// How much of the end of a ZIP file [`zip_directory`] needs: the
/// end-of-directory record with the longest comment it can have.
pub const ZIP_TAIL_BYTES: usize = ZIP_END_BYTES + 0xFFFF;

/// The little-endian `u16` at `at`, if `bytes` reach that far.
fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    let field = bytes.get(at..)?.first_chunk()?;
    Some(usize::from(u16::from_le_bytes(*field)))
}

/// The little-endian `u32` at `at`, if `bytes` reach that far.
fn u32_at(bytes: &[u8], at: usize) -> Option<u64> {
    let field = bytes.get(at..)?.first_chunk()?;
    Some(u64::from(u32::from_le_bytes(*field)))
}

/// Where the directory of a ZIP file is, as a byte range of the file, or
/// `None` when the file has no readable one.
///
/// - `tail`: the last [`ZIP_TAIL_BYTES`] of the file, or all of a shorter
///   one.
/// - `file_len`: the size of the whole file.
///
/// A ZIP64 directory is not read: a file within the upload limit needs none.
#[must_use]
pub fn zip_directory(tail: &[u8], file_len: u64) -> Option<Range<u64>> {
    let last = tail.len().checked_sub(ZIP_END_BYTES)?;
    // From the back: the record is the last thing in the file, and only its
    // comment, whose length it holds, follows it.
    let at = (0..=last).rev().find(|&at| {
        tail[at..].starts_with(b"PK\x05\x06")
            && u16_at(tail, at + 20) == Some(tail.len() - at - ZIP_END_BYTES)
    })?;
    let end_record = file_len.checked_sub(u64::try_from(tail.len() - at).ok()?)?;
    let start = u32_at(tail, at + 16)?;
    let end = start + u32_at(tail, at + 12)?;
    (end <= end_record).then_some(start..end)
}

/// The application whose OOXML document a ZIP file is, from the names in its
/// directory, or `None` for any other archive.
///
/// - `directory`: the bytes that [`zip_directory`] points at.
///
/// Names are compared without regard to ASCII case and with either slash,
/// because some programs write them that way and Office opens the result.
#[must_use]
pub fn office_of_zip(directory: &[u8]) -> Option<Office> {
    let mut rest = directory;
    let mut content_types = false;
    let mut office = None;
    while rest.starts_with(b"PK\x01\x02") {
        let name_len = u16_at(rest, 28)?;
        let skipped = u16_at(rest, 30)? + u16_at(rest, 32)?;
        let name = rest.get(46..46 + name_len)?;
        rest = rest.get(46 + name_len + skipped..)?;

        let name = name.strip_prefix(b"/").unwrap_or(name);
        content_types |= name.eq_ignore_ascii_case(b"[Content_Types].xml");
        let mut parts = name.splitn(2, |byte| matches!(byte, b'/' | b'\\'));
        if let (Some(folder), Some(_)) = (parts.next(), parts.next()) {
            office = office.or_else(|| {
                [Office::Word, Office::Excel, Office::PowerPoint]
                    .into_iter()
                    .find(|office| folder.eq_ignore_ascii_case(office.zip_folder().as_bytes()))
            });
        }
    }
    office.filter(|_| content_types)
}

/// The size of an entry in the directory of an OLE2 file. Sectors are 512 or
/// 4,096 bytes and so is the header, so every entry starts at a multiple of
/// this from the start of the file.
pub const OLE_ENTRY_BYTES: usize = 128;

/// Whether `block` has the directory entry of the stream that an OLE2
/// document of `office` keeps its content in.
///
/// - `office`: the application that the file's extension names.
/// - `block`: a part of the file that starts at a multiple of
///   [`OLE_ENTRY_BYTES`]; an incomplete entry at its end is not read.
///
/// The directory's sectors may be anywhere in the file, so the model passes
/// every block of it. Following the sector chain would find the same entries
/// and need the allocation table, which large files chain as well.
#[must_use]
pub fn holds_ole_stream(office: Office, block: &[u8]) -> bool {
    let (entries, _) = block.as_chunks::<OLE_ENTRY_BYTES>();
    entries.iter().any(|entry| {
        // Byte 66 is the entry's type, 2 for a stream; bytes 64 and 65 are
        // the length of the UTF-16LE name in bytes, its final NUL included.
        entry[66] == 2
            && office.ole_streams().iter().any(|stream| {
                u16_at(entry, 64) == Some(2 * stream.len() + 2)
                    && stream.bytes().chain([0]).eq(entry[..2 * stream.len() + 2]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|[low, high]| if *high == 0 { *low } else { 0xFF }))
            })
    })
}

#[cfg(test)]
mod tests {
    use proptest::{collection::vec, prelude::*, sample::select};

    use super::*;

    /// A ZIP file of empty entries with these names, and its directory's
    /// range.
    fn zip(names: &[&str], comment: &[u8]) -> (Vec<u8>, Range<u64>) {
        let len = |bytes: usize| u16::try_from(bytes).expect("short").to_le_bytes();
        let mut file = Vec::new();
        let mut directory = Vec::new();
        for name in names {
            file.extend(b"PK\x03\x04");
            file.extend([0; 22]);
            file.extend(len(name.len()));
            file.extend(len(0));
            file.extend(name.bytes());
            directory.extend(b"PK\x01\x02");
            directory.extend([0; 24]);
            directory.extend(len(name.len()));
            // An extra field and a comment, which the reader skips.
            directory.extend(len(3));
            directory.extend(len(2));
            directory.extend([0; 12]);
            directory.extend(name.bytes());
            directory.extend(b"PK\x01ab");
        }
        let start = file.len();
        file.extend(&directory);
        let end = file.len();
        file.extend(b"PK\x05\x06");
        file.extend([0; 8]);
        for field in [end - start, start] {
            file.extend(u32::try_from(field).expect("small").to_le_bytes());
        }
        file.extend(len(comment.len()));
        file.extend(comment);
        let range = u64::try_from(start).expect("small")..u64::try_from(end).expect("small");
        (file, range)
    }

    /// The application of the ZIP file with these names.
    fn office(names: &[&str]) -> Option<Office> {
        let (file, _) = zip(names, b"");
        let range = zip_directory(&file, file.len() as u64).expect("a directory");
        let [start, end] = [range.start, range.end].map(|at| usize::try_from(at).expect("small"));
        office_of_zip(&file[start..end])
    }

    /// A directory entry of an OLE2 file.
    fn ole_entry(name: &str, kind: u8) -> [u8; OLE_ENTRY_BYTES] {
        let mut entry = [0; OLE_ENTRY_BYTES];
        for (index, unit) in name.encode_utf16().enumerate() {
            entry[2 * index..2 * index + 2].copy_from_slice(&unit.to_le_bytes());
        }
        entry[64] = u8::try_from(2 * name.encode_utf16().count() + 2).expect("short");
        entry[66] = kind;
        entry
    }

    #[test]
    fn the_allow_list_is_adr_0015s() {
        let accepted = [
            "jpg", "jpeg", "jfif", "png", "gif", "webp", "pdf", "doc", "docx", "xls", "xlsx",
            "ppt", "pptx",
        ];
        assert_eq!(
            ImageExtension::ALL.len() + DocumentExtension::ALL.len(),
            accepted.len()
        );
        for extension in accepted {
            for name in [
                format!("a.{extension}"),
                format!("a.exe.{}", extension.to_uppercase()),
            ] {
                let found = LibraryExtension::from_file_name(&name).expect(&name);
                assert_eq!(found.as_str(), extension);
                assert_eq!(found.to_string(), extension);
            }
        }
        for name in [
            "a.svg", "a.html", "a.js", "a.php", "a.zip", "a.rar", "a.exe", "a.msi", "a.docm",
            "a.xlsb", "a.rtf", "a.odt", "a.mp4", "a.pdf ", "a.pdf.", "pdf", "",
        ] {
            assert_eq!(LibraryExtension::from_file_name(name), None, "{name:?}");
        }
    }

    #[test]
    fn each_document_starts_with_its_containers_signature() {
        let ole = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1\0\0".as_slice();
        for extension in DocumentExtension::ALL {
            let expected = match extension.container() {
                Container::Pdf => b"%PDF-1.7".as_slice(),
                Container::Ole2(_) => ole,
                Container::Zip(_) => b"PK\x03\x04\x14\0",
            };
            for head in [
                b"%PDF-1.7".as_slice(),
                ole,
                b"PK\x03\x04\x14\0",
                b"%PDF",
                b"MZ\x90\0",
                b"<html>",
                b"{\\rtf1",
                b"",
            ] {
                assert_eq!(
                    extension.starts(head),
                    head == expected,
                    "{extension:?} {head:?}"
                );
            }
        }
    }

    #[test]
    fn a_zip_directory_is_found_behind_any_comment() {
        let longest = vec![b'x'; 0xFFFF];
        for comment in [b"".as_slice(), b"a comment", &longest] {
            let (file, range) = zip(&["a.txt"], comment);
            let tail = &file[file.len().saturating_sub(ZIP_TAIL_BYTES)..];
            assert_eq!(zip_directory(tail, file.len() as u64), Some(range));
        }
        // An end record inside the comment does not fit the comment's end.
        let (file, range) = zip(&["a.txt"], b"PK\x05\x06 and more than twenty-two bytes");
        assert_eq!(zip_directory(&file, file.len() as u64), Some(range));

        let (file, _) = zip(&["a.txt"], b"");
        for broken in [&file[..file.len() - 1], &file[..10], b"".as_slice()] {
            assert_eq!(zip_directory(broken, broken.len() as u64), None);
        }
        // A directory that would overlap its own end record.
        let mut overlapping = file.clone();
        let size = file.len() - 10;
        overlapping[size] = 0xFF;
        assert_eq!(zip_directory(&overlapping, overlapping.len() as u64), None);
    }

    #[test]
    fn an_ooxml_file_names_its_application() {
        let types = "[Content_Types].xml";
        for (names, expected) in [
            (
                vec![types, "_rels/.rels", "word/document.xml"],
                Some(Office::Word),
            ),
            (vec!["xl/workbook.xml", types], Some(Office::Excel)),
            (
                vec![types, "ppt/presentation.xml"],
                Some(Office::PowerPoint),
            ),
            // A workbook inside a document is below the document's folder.
            (vec![types, "word/embeddings/xl/a.xlsx"], Some(Office::Word)),
            (
                vec!["/[content_types].XML", "/XL\\workbook.xml"],
                Some(Office::Excel),
            ),
            // Other archives: no content types, no known folder, a file
            // where the folder belongs, nothing at all.
            (vec!["word/document.xml"], None),
            (vec![types, "AndroidManifest.xml"], None),
            (vec![types, "word", "words/a.xml", "a/word/b"], None),
            (vec![], None),
        ] {
            assert_eq!(office(&names), expected, "{names:?}");
        }
        // A directory cut inside an entry.
        let (file, range) = zip(&[types, "word/document.xml"], b"");
        let start = usize::try_from(range.start).expect("small");
        let end = usize::try_from(range.end).expect("small");
        assert_eq!(office_of_zip(&file[start..end - 10]), None);
    }

    #[test]
    fn an_ole_document_has_its_applications_stream() {
        let root = ole_entry("Root Entry", 5);
        for (stream, expected) in [
            ("WordDocument", Some(Office::Word)),
            ("Workbook", Some(Office::Excel)),
            ("Book", Some(Office::Excel)),
            ("PowerPoint Document", Some(Office::PowerPoint)),
            // An encrypted OOXML file, a part of a name, a longer name.
            ("EncryptedPackage", None),
            ("Word", None),
            ("WordDocument2", None),
            ("Ŵorkbook", None),
        ] {
            for office in [Office::Word, Office::Excel, Office::PowerPoint] {
                let block = [root, ole_entry(stream, 2)].concat();
                assert_eq!(
                    holds_ole_stream(office, &block),
                    expected == Some(office),
                    "{office:?} {stream}"
                );
            }
        }
        // A storage of the name is no stream, and a cut entry is not read.
        assert!(!holds_ole_stream(
            Office::Word,
            &ole_entry("WordDocument", 1)
        ));
        assert!(!holds_ole_stream(
            Office::Word,
            &ole_entry("WordDocument", 2)[..127]
        ));
    }

    #[test]
    fn a_refusal_names_what_is_accepted_or_the_extension() {
        assert!(
            LibraryTypeError::ExtensionNotAllowed
                .to_string()
                .contains("pptx")
        );
        assert_eq!(
            LibraryTypeError::ContentMismatch(LibraryExtension::Document(DocumentExtension::Docx))
                .to_string(),
            "the file is named .docx but its content is something else"
        );
    }

    proptest! {
        #[test]
        fn no_content_makes_the_readers_fail(
            pieces in vec(
                prop_oneof![
                    Just(b"PK\x01\x02".to_vec()),
                    Just(b"PK\x05\x06".to_vec()),
                    Just(b"[Content_Types].xml".to_vec()),
                    Just(b"word/".to_vec()),
                    Just(ole_entry("Workbook", 2).to_vec()),
                    vec(any::<u8>(), 0..60),
                ],
                0..12,
            ),
            missing in 0..100u64,
        ) {
            let bytes = pieces.concat();
            let file_len = bytes.len() as u64 + missing;
            if let Some(range) = zip_directory(&bytes, file_len) {
                prop_assert!(range.start <= range.end && range.end <= file_len);
            }
            let _ = office_of_zip(&bytes);
            let _ = holds_ole_stream(Office::Excel, &bytes);
            for extension in DocumentExtension::ALL {
                let _ = extension.starts(&bytes);
            }
        }

        #[test]
        fn only_the_last_extension_counts(
            stem in "\\PC{0,12}",
            extension in select(vec!["jpg", "PDF", "Docx", "xls", "svg", "zip"]),
        ) {
            prop_assert_eq!(
                LibraryExtension::from_file_name(&format!("{stem}.{extension}")),
                LibraryExtension::from_file_name(&format!("a.{extension}"))
            );
        }
    }
}
