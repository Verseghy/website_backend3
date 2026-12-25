//! The rules of a field that names a file of the media library by its path
//! (ADR 0015 §5, ADR 0019 §5): an image, such as a Diáktoll issue's cover or a
//! partner banner's image, or a PDF of one folder, such as a Diáktoll issue's
//! PDF.
//!
//! Such a field stores the file's path below `media.root`, the `id` of the
//! media library's entry (`uploads/diaktoll/2021osz.pdf`), which the admin's
//! picker hands over, never an address: the admin API answers the address
//! that the admin shows beside it with [`file_src`], over
//! `super::storage_rules::library_file_url`, and the public API builds its
//! own with `media.public_base_url` (public-api.md §2.3), each only for a
//! path that names a file ([`stored_file`]). The file is a
//! media-library file, not an owned file, so no purge removes it (ADR 0011
//! §6).
//!
//! **The path is kept byte for byte**, never trimmed or normalised, because
//! it names a file whose name the library keeps as the volume has it
//! (`super::media_paths`, "Existing paths"). A path that is empty or only
//! white space is no path: required, or none for an optional field.
//! Otherwise it is checked as sent, so a path with white space at an end,
//! which names no file the picker offers, is refused.
//!
//! The rules, in the order in which a field is refused:
//!
//! 1. no U+0000 ([`FieldRule::InvalidCharacter`]) and at most
//!    [`PATH_MAX_CHARS`] characters ([`FieldRule::TooLong`]): the columns are
//!    `text`, so the domain sets the limit (SHR-13);
//! 2. a path that the media library can hold, below `uploads` and not
//!    `uploads` itself (`super::media_paths::UploadsPath`), whose file name
//!    has the kind's extension: an image's
//!    (`super::media_rules::ImageExtension`), [`FieldRule::InvalidLibraryImage`],
//!    or `.pdf` in any case, [`FieldRule::InvalidLibraryPdf`];
//! 3. for a field that takes its files from one folder, a path below that
//!    folder ([`FieldRule::OutsideLibraryFolder`]).
//!
//! What the file holds is beyond a text rule: the model reads its first bytes
//! (`models::media_library::file_head`), and [`pdf_content`] judges them, so
//! a missing file ([`FieldRule::MissingLibraryFile`]) and a file whose
//! content is no PDF ([`FieldRule::NotPdf`]) are field errors too.
//!
//! **An image is not read at all**, on purpose: neither whether its file
//! exists nor whether it holds an image. Its content needs no check, because
//! the library checked and optimised every image it took (ADR 0015 §6). Its
//! existence is the library's to keep: a rename, a move or a delete of a file
//! that a stored record names is refused (`models::media_library::references`;
//! ADR 0015 §5), as it is for the PDF that an earlier save checked
//! (`super::diaktoll` says why an edit that keeps the PDF does not read it
//! again). So the path of an image that the library
//! does not hold, which no pick in the admin sends but a script may, is
//! stored as sent, and its address leads to no file until the record gets
//! another image.

use super::{
    input::{self, FieldError, FieldRule, NUL},
    library_types::{DOCUMENT_SIGNATURE_BYTES, DocumentExtension},
    media_paths::UploadsPath,
    media_rules::ImageExtension,
    storage_rules::library_file_url,
};

/// The most characters of a stored path: Linux's `PATH_MAX`, 4096 bytes,
/// which no path that the volume holds exceeds, and so no character count
/// either.
pub const PATH_MAX_CHARS: usize = 4096;

/// How many leading bytes of a file [`pdf_content`] needs: the media
/// library's document signature length, which covers `%PDF-`.
pub const PDF_HEAD_BYTES: usize = DOCUMENT_SIGNATURE_BYTES;

/// The checks that every path gets, rules 1 and 2 of the module
/// documentation but the extension: the checked path, or the refusal.
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the path as the request sent it, not empty once trimmed.
/// - `kind`: the refusal of a path that the library cannot hold.
fn library_path(
    field: &'static str,
    raw: &str,
    kind: FieldRule,
) -> Result<UploadsPath, FieldError> {
    if raw.contains(NUL) {
        return Err(FieldError::new(field, FieldRule::InvalidCharacter));
    }
    if input::char_count(raw) > PATH_MAX_CHARS {
        return Err(FieldError::new(
            field,
            FieldRule::TooLong {
                max: PATH_MAX_CHARS,
            },
        ));
    }
    match UploadsPath::parse(raw) {
        // `uploads` alone is the library's folder, not a file in it.
        Ok(path) if path.segments().count() >= 2 => Ok(path),
        _ => Err(FieldError::new(field, kind)),
    }
}

/// Checks a required field that names an image of the media library, and
/// returns the path to store, as sent.
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the path as the request sent it, such as
///   `uploads/partnerek/logo.png`.
///
/// # Errors
///
/// The [`FieldError`] on `field` of the first rule that the path breaks:
/// [`FieldRule::Required`] for an empty one, then the module documentation's
/// rules 1 and 2, [`FieldRule::InvalidLibraryImage`] for a path that the
/// library cannot hold or whose name has no image's extension.
pub fn library_image(field: &'static str, raw: &str) -> Result<String, FieldError> {
    if input::trim(raw).is_empty() {
        return Err(FieldError::new(field, FieldRule::Required));
    }
    let path = library_path(field, raw, FieldRule::InvalidLibraryImage)?;
    if ImageExtension::from_file_name(path.name()).is_err() {
        return Err(FieldError::new(field, FieldRule::InvalidLibraryImage));
    }
    Ok(raw.to_owned())
}

/// Checks an optional field that names an image of the media library, such
/// as a Diáktoll issue's cover, and returns the path to store, or `None`.
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the path as the request sent it, or `None` for `null`.
///
/// `null`, an empty path and one of white space only are no image, stored
/// as NULL (SHR-09: "no value" has one form).
///
/// # Errors
///
/// The [`FieldError`] of [`library_image`] for any other path that it
/// refuses.
pub fn optional_library_image(
    field: &'static str,
    raw: Option<&str>,
) -> Result<Option<String>, FieldError> {
    match raw {
        Some(raw) if !input::trim(raw).is_empty() => library_image(field, raw).map(Some),
        _ => Ok(None),
    }
}

/// Checks a required field that names a PDF file of the media library in
/// `folder`, such as a Diáktoll issue's PDF in `uploads/diaktoll`, and
/// returns the checked path.
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `raw`: the path as the request sent it, such as
///   `uploads/diaktoll/2021osz.pdf`.
/// - `folder`: the folder whose files the field takes, a path of the
///   library without a trailing `/`: its files and those of its subfolders.
///
/// The file itself is not looked at here; [`pdf_content`] judges its first
/// bytes.
///
/// # Errors
///
/// The [`FieldError`] on `field` of the first rule that the path breaks:
/// [`FieldRule::Required`] for an empty one, then the module documentation's
/// rules 1 and 2 ([`FieldRule::InvalidLibraryPdf`] for a path that the
/// library cannot hold or whose name does not end in `.pdf`), then
/// [`FieldRule::OutsideLibraryFolder`] with `folder` for a PDF elsewhere.
pub fn library_pdf(
    field: &'static str,
    raw: &str,
    folder: &'static str,
) -> Result<UploadsPath, FieldError> {
    if input::trim(raw).is_empty() {
        return Err(FieldError::new(field, FieldRule::Required));
    }
    let path = library_path(field, raw, FieldRule::InvalidLibraryPdf)?;
    let is_pdf = path
        .name()
        .rsplit_once('.')
        .is_some_and(|(stem, extension)| {
            !stem.is_empty() && extension.eq_ignore_ascii_case(DocumentExtension::Pdf.as_str())
        });
    if !is_pdf {
        return Err(FieldError::new(field, FieldRule::InvalidLibraryPdf));
    }
    // A path below `folder`: the folder's own segments, then at least the
    // file's name. Compared segment by segment, so `uploads/diaktoll2/a.pdf`
    // is not in `uploads/diaktoll`.
    let in_folder = {
        let mut segments = path.segments();
        folder
            .split('/')
            .all(|expected| segments.next() == Some(expected))
            && segments.next().is_some()
    };
    if !in_folder {
        return Err(FieldError::new(
            field,
            FieldRule::OutsideLibraryFolder { folder },
        ));
    }
    Ok(path)
}

/// Judges the first bytes of the file that a PDF field names.
///
/// - `field`: the field's name, as the request DTO spells it.
/// - `head`: the file's first [`PDF_HEAD_BYTES`] bytes or more, all of a
///   shorter file, or `None` when the library has no regular file at the
///   path (the model's `file_head`).
///
/// # Errors
///
/// [`FieldRule::MissingLibraryFile`] on `field` for `None`, and
/// [`FieldRule::NotPdf`] for content that does not start with `%PDF-`, the
/// check that the media library's upload makes of a PDF too
/// (`super::library_types`).
pub fn pdf_content(field: &'static str, head: Option<&[u8]>) -> Result<(), FieldError> {
    match head {
        None => Err(FieldError::new(field, FieldRule::MissingLibraryFile)),
        Some(head) if DocumentExtension::Pdf.starts(head) => Ok(()),
        Some(_) => Err(FieldError::new(field, FieldRule::NotPdf)),
    }
}

/// The root-relative address of a stored file of the media library,
/// `/storage/uploads/...`, which the admin shows and opens (ADR 0015 §3,
/// "Media URLs in the admin API"): each segment of the stored path
/// percent-encoded (`super::storage_rules::library_file_url`).
///
/// - `stored`: the stored path, such as `uploads/diaktoll/2021osz.pdf` or
///   `uploads/partnerek/logo.png`.
///
/// `None` for a stored value that is no file's path of the media library,
/// `uploads` itself included, which no save writes; the admin then shows the
/// file as missing rather than an address that leads nowhere.
#[must_use]
pub fn file_src(stored: &str) -> Option<String> {
    stored_file(stored).map(|path| library_file_url(&path))
}

/// The path of a stored file of the media library, or `None` for a stored
/// value that is no file's path of the library, `uploads` itself included,
/// which no save writes.
///
/// - `stored`: the stored path, such as `uploads/partnerek/logo.png`.
///
/// Both APIs ask it before they send an address: the admin's ([`file_src`])
/// and the public API's (`super::public_banners`), so a file that the admin
/// shows as missing is none that the public site gets an address of. Whether
/// the file is on the volume is not asked.
#[must_use]
pub fn stored_file(stored: &str) -> Option<UploadsPath> {
    UploadsPath::parse(stored)
        .ok()
        .filter(|path| path.segments().count() >= 2)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const FIELD: &str = "pdf";
    const FOLDER: &str = "uploads/diaktoll";

    /// The refusal of [`FIELD`] for `rule`.
    fn refused<T>(rule: FieldRule) -> Result<T, FieldError> {
        Err(FieldError::new(FIELD, rule))
    }

    #[test]
    fn an_image_of_any_folder_of_the_library_is_kept_as_sent() {
        for path in [
            "uploads/kep.jpg",
            "uploads/Pictures/2021/Borító.PNG",
            "uploads/diaktoll/címlap (1).webp",
            "uploads/régi/kép.jfif",
            // An existing name may be in NFD; it is kept byte for byte.
            "uploads/re\u{301}gi/a.gif",
            "uploads/100%.jpeg",
            "uploads/x/y/z.JPEG",
        ] {
            assert_eq!(library_image(FIELD, path), Ok(path.to_owned()), "{path}");
            assert_eq!(
                optional_library_image(FIELD, Some(path)),
                Ok(Some(path.to_owned())),
                "{path}"
            );
        }
    }

    #[test]
    fn an_image_path_that_the_library_cannot_hold_is_refused() {
        for path in [
            "uploads",
            "uploads/",
            "uploads/docs/level.pdf",
            "uploads/kep",
            "uploads/png",
            "uploads/kep.svg",
            "uploads/kep.png/",
            "uploads/.rejtett.png",
            "uploads/../kep.png",
            "/uploads/kep.png",
            "authors_images/kep.png",
            "posts_images/index/kep.png",
            "https://example.org/storage/uploads/kep.png",
            "/storage/uploads/kep.png",
            " uploads/kep.png",
            "uploads/kep.png ",
            "uploads//kep.png",
            "uploads/a%2Fb.png",
            "uploads\\kep.png",
        ] {
            assert_eq!(
                library_image(FIELD, path),
                refused(FieldRule::InvalidLibraryImage),
                "{path:?}"
            );
        }
    }

    #[test]
    fn an_empty_image_is_required_or_none() {
        for empty in ["", "  ", "\u{feff}", "\n"] {
            assert_eq!(library_image(FIELD, empty), refused(FieldRule::Required));
            assert_eq!(optional_library_image(FIELD, Some(empty)), Ok(None));
        }
        assert_eq!(optional_library_image(FIELD, None), Ok(None));
    }

    #[test]
    fn a_path_with_nul_or_above_the_limit_is_refused_first() {
        assert_eq!(
            library_image(FIELD, "uploads/a\0.png"),
            refused(FieldRule::InvalidCharacter)
        );
        assert_eq!(
            library_pdf(FIELD, "uploads/diaktoll/a\0.pdf", FOLDER),
            refused(FieldRule::InvalidCharacter)
        );
        let folder = "a".repeat(200);
        let mut longest = "uploads".to_owned();
        while input::char_count(&longest) + 1 + 200 + 4 <= PATH_MAX_CHARS {
            longest.push('/');
            longest.push_str(&folder);
        }
        let file = "b".repeat(PATH_MAX_CHARS - input::char_count(&longest) - 1 - 4);
        let longest = format!("{longest}/{file}.png");
        assert_eq!(input::char_count(&longest), PATH_MAX_CHARS);
        assert_eq!(library_image(FIELD, &longest), Ok(longest.clone()));
        let longer = format!("{longest}x");
        assert_eq!(
            library_image(FIELD, &longer),
            refused(FieldRule::TooLong {
                max: PATH_MAX_CHARS
            })
        );
        // The limit counts characters, not bytes: 4,096 characters of
        // two-byte „é” segments, each at most 255 bytes as a name on the
        // volume may be, are nearly twice as many bytes and still accepted.
        let segment = "é".repeat(100);
        let mut accented = "uploads".to_owned();
        while input::char_count(&accented) + 1 + 100 + 4 <= PATH_MAX_CHARS {
            accented.push('/');
            accented.push_str(&segment);
        }
        let filler = PATH_MAX_CHARS - input::char_count(&accented) - 1 - 4;
        let accented_file = |extra: usize| format!("{accented}/{}.png", "a".repeat(filler + extra));
        let longest_accented = accented_file(0);
        assert_eq!(input::char_count(&longest_accented), PATH_MAX_CHARS);
        assert!(
            longest_accented.len() > PATH_MAX_CHARS,
            "{} bytes",
            longest_accented.len()
        );
        assert_eq!(
            library_image(FIELD, &longest_accented),
            Ok(longest_accented.clone())
        );
        assert_eq!(
            library_image(FIELD, &accented_file(1)),
            refused(FieldRule::TooLong {
                max: PATH_MAX_CHARS
            })
        );
    }

    #[test]
    fn a_pdf_of_the_folder_or_one_below_it_is_accepted() {
        for path in [
            "uploads/diaktoll/ujsag_final_2021osz.pdf",
            "uploads/diaktoll/2026 tavasz.PDF",
            "uploads/diaktoll/régi/szám.Pdf",
        ] {
            assert_eq!(
                library_pdf(FIELD, path, FOLDER).map(|path| path.as_str().to_owned()),
                Ok(path.to_owned()),
                "{path}"
            );
        }
    }

    #[test]
    fn a_path_that_is_no_pdf_of_the_library_is_refused_before_its_folder() {
        for path in [
            "uploads",
            "uploads/diaktoll",
            "uploads/diaktoll/",
            "uploads/diaktoll/szam.docx",
            "uploads/diaktoll/szam",
            "uploads/diaktoll/.pdf",
            "uploads/diaktoll/szam.pdf ",
            "uploads/diaktoll/../docs/a.pdf",
            "diaktoll/szam.pdf",
            "/storage/uploads/diaktoll/szam.pdf",
            "uploads/docs/level.jpg",
        ] {
            assert_eq!(
                library_pdf(FIELD, path, FOLDER),
                refused(FieldRule::InvalidLibraryPdf),
                "{path:?}"
            );
        }
        for empty in ["", " ", "\u{a0}"] {
            assert_eq!(
                library_pdf(FIELD, empty, FOLDER),
                refused(FieldRule::Required)
            );
        }
    }

    #[test]
    fn a_pdf_outside_the_folder_names_the_folder() {
        for path in [
            "uploads/szam.pdf",
            "uploads/docs/szam.pdf",
            "uploads/diaktoll2/szam.pdf",
            "uploads/Diaktoll/szam.pdf",
            "uploads/docs/diaktoll/szam.pdf",
        ] {
            assert_eq!(
                library_pdf(FIELD, path, FOLDER),
                refused(FieldRule::OutsideLibraryFolder { folder: FOLDER }),
                "{path}"
            );
        }
    }

    #[test]
    fn a_pdf_starts_with_its_signature_and_a_missing_file_is_named() {
        assert_eq!(pdf_content(FIELD, Some(b"%PDF-1.7\n%")), Ok(()));
        assert_eq!(pdf_content(FIELD, Some(b"%PDF-")), Ok(()));
        for head in [
            &b""[..],
            b"%PDF",
            b"%pdf-1.4",
            b" %PDF-1.4",
            b"PK\x03\x04",
            b"\xff\xd8\xff\xe0",
        ] {
            assert_eq!(
                pdf_content(FIELD, Some(head)),
                refused(FieldRule::NotPdf),
                "{head:?}"
            );
        }
        assert_eq!(
            pdf_content(FIELD, None),
            refused(FieldRule::MissingLibraryFile)
        );
        assert!(PDF_HEAD_BYTES >= b"%PDF-".len());
    }

    #[test]
    fn a_stored_file_is_shown_at_its_storage_address() {
        assert_eq!(
            file_src("uploads/diaktoll/ujsag_final_2021osz.pdf").as_deref(),
            Some("/storage/uploads/diaktoll/ujsag_final_2021osz.pdf")
        );
        assert_eq!(
            file_src("uploads/diaktoll/2021 ősz.pdf").as_deref(),
            Some("/storage/uploads/diaktoll/2021%20%C5%91sz.pdf")
        );
        assert_eq!(
            file_src("uploads/régi képek/Logó (új).PNG").as_deref(),
            Some("/storage/uploads/r%C3%A9gi%20k%C3%A9pek/Log%C3%B3%20%28%C3%BAj%29.PNG")
        );
        assert_eq!(
            file_src("uploads/a#b?c%.png").as_deref(),
            Some("/storage/uploads/a%23b%3Fc%25.png")
        );
        // A stored value that no save writes shows as a missing file.
        for stored in [
            "",
            "uploads",
            "uploads/",
            "diaktoll/a.pdf",
            "posts_images/a.png",
            "uploads/../a.pdf",
            "/uploads/a.png",
            "uploads/.rejtett.png",
        ] {
            assert_eq!(file_src(stored), None, "{stored}");
            assert_eq!(stored_file(stored), None, "{stored}");
        }
    }

    #[test]
    fn a_stored_file_is_its_path_byte_for_byte_whatever_its_folder_and_type() {
        for stored in ["uploads/a.png", "uploads/régi képek/Terv (1).docx"] {
            let file = stored_file(stored).expect(stored);
            assert_eq!(file.as_str(), stored);
        }
    }

    proptest! {
        #[test]
        fn an_accepted_image_is_kept_byte_for_byte_and_holds_every_column_rule(
            raw in any::<String>(),
        ) {
            if let Ok(stored) = library_image(FIELD, &raw) {
                prop_assert_eq!(&stored, &raw);
                prop_assert!(stored.starts_with("uploads/"));
                prop_assert!(!stored.contains(NUL));
                prop_assert!(input::char_count(&stored) <= PATH_MAX_CHARS);
                prop_assert!(UploadsPath::parse(&stored).is_ok());
                prop_assert_eq!(optional_library_image(FIELD, Some(raw.as_str())), Ok(Some(stored)));
            }
        }

        #[test]
        fn a_generated_image_path_is_accepted(
            folders in proptest::collection::vec("[a-zA-Z0-9áéőű ()_-]{1,20}", 0..4),
            name in "[a-zA-Z0-9áéőű_-]{1,30}",
            extension in proptest::sample::select(vec!["jpg", "JPEG", "png", "gif", "webp", "jfif"]),
        ) {
            let mut path = "uploads".to_owned();
            for folder in folders {
                path.push('/');
                path.push_str(&folder);
            }
            let path = format!("{path}/{name}.{extension}");
            prop_assert_eq!(library_image(FIELD, &path), Ok(path.clone()));
        }

        #[test]
        fn an_accepted_pdf_is_below_its_folder_and_ends_in_pdf(raw in any::<String>()) {
            if let Ok(path) = library_pdf(FIELD, &raw, FOLDER) {
                prop_assert_eq!(path.as_str(), raw.as_str());
                prop_assert!(raw.starts_with("uploads/diaktoll/"));
                prop_assert!(raw.to_ascii_lowercase().ends_with(".pdf"));
                prop_assert!(!raw.contains(NUL));
                prop_assert!(input::char_count(&raw) <= PATH_MAX_CHARS);
            }
        }

        #[test]
        fn a_generated_pdf_path_is_judged_by_its_folder(
            folder in proptest::sample::select(vec![
                "uploads/diaktoll", "uploads/diaktoll/régi", "uploads", "uploads/docs",
                "uploads/diaktoll2",
            ]),
            name in "[a-zA-Z0-9áéőű _-]{1,30}",
        ) {
            let path = format!("{folder}/{name}.pdf");
            let checked = library_pdf(FIELD, &path, FOLDER).map(|path| path.as_str().to_owned());
            if folder == FOLDER || folder.starts_with("uploads/diaktoll/") {
                prop_assert_eq!(checked, Ok(path));
            } else {
                prop_assert_eq!(checked, refused(FieldRule::OutsideLibraryFolder { folder: FOLDER }));
            }
        }

        #[test]
        fn content_is_a_pdf_exactly_when_it_starts_with_the_signature(
            head in proptest::collection::vec(any::<u8>(), 0..32),
        ) {
            let judged = pdf_content(FIELD, Some(&head));
            if head.starts_with(b"%PDF-") {
                prop_assert_eq!(judged, Ok(()));
            } else {
                prop_assert_eq!(judged, refused(FieldRule::NotPdf));
            }
        }

        #[test]
        fn a_stored_file_is_shown_under_storage_or_not_at_all(stored in any::<String>()) {
            if let Some(src) = file_src(&stored) {
                prop_assert!(src.starts_with("/storage/uploads/"));
                prop_assert!(!src.contains(' '));
            }
        }

        #[test]
        fn the_address_of_a_file_decodes_to_its_stored_path(
            stored in prop_oneof![
                any::<String>(),
                (
                    proptest::collection::vec("[a-zA-Z0-9áéőű ()#?%_-]{1,20}", 0..4),
                    "[a-zA-Z0-9áéőű _-]{1,30}",
                )
                    .prop_map(|(folders, name)| {
                        let mut path = "uploads".to_owned();
                        for folder in folders {
                            path.push('/');
                            path.push_str(&folder);
                        }
                        format!("{path}/{name}.png")
                    }),
            ],
        ) {
            let file = UploadsPath::parse(&stored)
                .ok()
                .filter(|path| path.segments().count() >= 2);
            prop_assert_eq!(&stored_file(&stored), &file);
            match file_src(&stored) {
                Some(src) => {
                    prop_assert!(file.is_some());
                    let rest = src.strip_prefix("/storage/").expect("root-relative");
                    let decoded = rest
                        .split('/')
                        .map(|segment| {
                            percent_encoding::percent_decode_str(segment)
                                .decode_utf8()
                                .expect("UTF-8")
                                .into_owned()
                        })
                        .collect::<Vec<_>>()
                        .join("/");
                    prop_assert_eq!(decoded, stored);
                }
                None => prop_assert!(file.is_none()),
            }
        }
    }
}
