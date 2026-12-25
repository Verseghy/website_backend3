//! The issues of the student paper Diáktoll as the public read API lists them
//! (public-api.md §6.14, §7.17; ADR 0019 §5; parity NEW-04).
//!
//! `models::diaktoll_issues::Model::live_public_issues` reads the issues to
//! list, and is the one place that says which those are and in which order:
//! published and not in the trash (§3), the newest first, and at most
//! [`MAX_ISSUES`]. [`public_issues`] keeps that order and turns the two stored
//! paths of each issue into what the answer sends:
//!
//! - **Both files are absolute URLs** (`super::public_media::media_url`,
//!   §2.3), made of the stored path of the media-library file, `uploads/`
//!   included. Whether the file is on the volume is not asked, as for every
//!   other media address.
//! - **A path must be one that a save would have stored**, judged by the
//!   checks of the save itself (`super::library_refs::library_pdf` with
//!   [`PDF_FOLDER`], and `super::library_refs::library_image`), so the two
//!   cannot drift. The CHECKs of the table hold only the folder, so SQL by
//!   hand could store `uploads/diaktoll/`, a folder, or a file that is no PDF
//!   by its name. Such a **PDF** leaves the issue out, as the public menu
//!   leaves out an item whose link has the wrong form (`super::public_menu`):
//!   `pdf` is never `null`, and an issue without its PDF is nothing to show.
//!   Such a **cover** is no cover: `null`, the answer of every optional media
//!   field (§2.3, DEC-5d), and the issue stays.
//! - **The title and the date** go out as they are stored. The wire form of
//!   the date is `dtos::shared::CalendarDate`'s, which refuses an
//!   instant that is no calendar day.
//!
//! What is wrong with a stored path is in [`PublicIssues::faults`], for the
//! caller to log. A row that a CHECK of the table refuses, a file outside its
//! folder, is a [`BrokenIssue`]: the table is not the one that the migrations
//! made, so the caller answers an error instead of a guess, as the menu does.

use chrono::{DateTime, Utc};

use super::{
    base_url::BaseUrl,
    diaktoll::{COVER_IMAGE_FIELD, PDF_FIELD, PDF_FOLDER},
    library_refs::{library_image, library_pdf},
    media_paths::UPLOADS,
    public_media::media_url,
};

/// The most issues that the public API lists, the newest ones (public-api.md
/// §7.17, §10; ADR 0023 §4). The list is not paged, and every other unpaged
/// list is bounded by its data, so this is the one cap of its kind. The read
/// applies it, so an issue that is left out for its PDF takes one of the
/// places.
pub const MAX_ISSUES: u64 = 100;

/// A published issue as the table holds it, without the flag and the audit
/// columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredIssue {
    /// `diaktoll_issues.id`.
    pub id: i64,
    /// `diaktoll_issues.title`.
    pub title: String,
    /// `diaktoll_issues.date`: the Budapest midnight of the issue's calendar
    /// day (ADR 0010 point 2).
    pub date: DateTime<Utc>,
    /// `diaktoll_issues.pdf`: the PDF's path in the media library.
    pub pdf: String,
    /// `diaktoll_issues.cover_image`: the cover's path in the media library;
    /// `None` for no cover.
    pub cover_image: Option<String>,
}

/// An issue that the public API lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicIssue {
    /// The issue's id.
    pub id: i64,
    /// The title, as stored.
    pub title: String,
    /// The Budapest midnight of the issue's calendar day, as stored.
    pub date: DateTime<Utc>,
    /// The absolute URL of the cover; `None` for no cover.
    pub cover_image: Option<String>,
    /// The absolute URL of the PDF.
    pub pdf: String,
}

/// What is wrong with a stored path of a published issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FaultReason {
    /// The PDF's path is none that a save accepts: the issue is left out.
    UnusablePdf,
    /// The cover's path is none that a save accepts: the issue is listed
    /// without a cover.
    UnusableCover,
}

impl FaultReason {
    /// The reason's fixed name, for the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnusablePdf => "unusable_pdf",
            Self::UnusableCover => "unusable_cover",
        }
    }
}

/// A published issue with a stored path that the answer cannot send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault {
    /// The issue's id.
    pub id: i64,
    /// What is wrong with it.
    pub reason: FaultReason,
}

/// The public issues ([`public_issues`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublicIssues {
    /// The issues to list, in the order of the read.
    pub issues: Vec<PublicIssue>,
    /// The stored paths that the answer cannot send, at most one an issue, in
    /// the same order.
    pub faults: Vec<Fault>,
}

/// A stored issue that the CHECKs of the `diaktoll_issues` table refuse. The
/// messages name the row, never its title or its paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BrokenIssue {
    /// The PDF is not below [`PDF_FOLDER`].
    #[error(
        "Diáktoll issue {id} has a PDF outside {folder}/, which the diaktoll_issues_pdf_in_folder \
         CHECK refuses",
        folder = PDF_FOLDER
    )]
    PdfOutsideFolder {
        /// The issue's id.
        id: i64,
    },
    /// The cover is not below [`UPLOADS`].
    #[error(
        "Diáktoll issue {id} has a cover outside {folder}/, which the \
         diaktoll_issues_cover_image_in_uploads CHECK refuses",
        folder = UPLOADS
    )]
    CoverOutsideUploads {
        /// The issue's id.
        id: i64,
    },
}

/// The issues that the public API lists (the module documentation has the
/// rules).
///
/// - `base`: `media.public_base_url`, which both addresses start with.
/// - `stored`: the issues to list, in the order of the answer.
///
/// # Errors
///
/// The [`BrokenIssue`] of the first issue that the table's CHECKs refuse.
pub fn public_issues(
    base: &BaseUrl,
    stored: Vec<StoredIssue>,
) -> Result<PublicIssues, BrokenIssue> {
    let mut public = PublicIssues::default();
    for issue in stored {
        let StoredIssue {
            id,
            title,
            date,
            pdf,
            cover_image,
        } = issue;
        if !is_below(&pdf, PDF_FOLDER) {
            return Err(BrokenIssue::PdfOutsideFolder { id });
        }
        if cover_image
            .as_deref()
            .is_some_and(|cover| !is_below(cover, UPLOADS))
        {
            return Err(BrokenIssue::CoverOutsideUploads { id });
        }
        let Some(pdf) = pdf_url(base, &pdf) else {
            public.faults.push(Fault {
                id,
                reason: FaultReason::UnusablePdf,
            });
            continue;
        };
        let cover_image = cover_image.and_then(|cover| {
            let url = cover_url(base, &cover);
            if url.is_none() {
                public.faults.push(Fault {
                    id,
                    reason: FaultReason::UnusableCover,
                });
            }
            url
        });
        public.issues.push(PublicIssue {
            id,
            title,
            date,
            cover_image,
            pdf,
        });
    }
    Ok(public)
}

/// Whether `path` starts with `folder` and a `/`: what the CHECKs of the
/// table ask of a path (`starts_with(pdf, 'uploads/diaktoll/')`).
///
/// - `path`: the stored path.
/// - `folder`: the folder, without a trailing `/`.
fn is_below(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The absolute URL of a stored PDF, or `None` for a path that no save
/// accepts.
///
/// - `base`: `media.public_base_url`.
/// - `stored`: the stored path.
fn pdf_url(base: &BaseUrl, stored: &str) -> Option<String> {
    let path = library_pdf(PDF_FIELD, stored, PDF_FOLDER).ok()?;
    media_url(base, path.as_str()).ok()
}

/// The absolute URL of a stored cover, or `None` for a path that no save
/// accepts.
///
/// - `base`: `media.public_base_url`.
/// - `stored`: the stored path.
fn cover_url(base: &BaseUrl, stored: &str) -> Option<String> {
    let path = library_image(COVER_IMAGE_FIELD, stored).ok()?;
    media_url(base, &path).ok()
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use proptest::prelude::*;

    use super::{super::diaktoll::DiaktollInput, *};

    /// The base that the tests' addresses start with.
    fn base() -> BaseUrl {
        BaseUrl::parse("https://media.example.org/storage").expect("a base")
    }

    /// The issue `id` with the PDF at `pdf` and without a cover.
    fn stored(id: i64, pdf: &str) -> StoredIssue {
        StoredIssue {
            id,
            title: format!("Szám {id}"),
            date: "2026-04-16T22:00:00Z".parse().expect("an instant"),
            pdf: pdf.to_owned(),
            cover_image: None,
        }
    }

    /// The answer for `rows`, none of which is broken.
    fn public(rows: Vec<StoredIssue>) -> PublicIssues {
        public_issues(&base(), rows).expect("no broken issue")
    }

    #[test]
    fn an_issue_is_listed_as_stored_with_the_two_addresses() {
        let row = StoredIssue {
            title: " <b>Tavasz</b> & nyár ".to_owned(),
            cover_image: Some("uploads/borítók/tavasz 1.JPG".to_owned()),
            ..stored(7, "uploads/diaktoll/2026/tavaszi szám (végleges).PDF")
        };
        assert_eq!(
            public(vec![row.clone()]),
            PublicIssues {
                issues: vec![PublicIssue {
                    id: 7,
                    title: row.title,
                    date: row.date,
                    cover_image: Some(
                        "https://media.example.org/storage/uploads/bor%C3%ADt%C3%B3k/\
                         tavasz%201.JPG"
                            .to_owned()
                    ),
                    pdf: "https://media.example.org/storage/uploads/diaktoll/2026/\
                          tavaszi%20sz%C3%A1m%20%28v%C3%A9gleges%29.PDF"
                        .to_owned(),
                }],
                faults: vec![],
            }
        );
        assert_eq!(public(vec![]), PublicIssues::default());
    }

    #[test]
    fn the_order_of_the_read_is_kept() {
        let rows = [5, 9, 2, 7].map(|id| stored(id, "uploads/diaktoll/a.pdf"));
        let listed: Vec<i64> = public(rows.to_vec())
            .issues
            .iter()
            .map(|issue| issue.id)
            .collect();
        assert_eq!(listed, [5, 9, 2, 7]);
    }

    #[test]
    fn a_pdf_that_no_save_accepts_leaves_the_issue_out_and_the_others_in() {
        for pdf in [
            "uploads/diaktoll/",
            "uploads/diaktoll//a.pdf",
            "uploads/diaktoll/../titkos.pdf",
            "uploads/diaktoll/.rejtett.pdf",
            "uploads/diaktoll/.pdf",
            "uploads/diaktoll/a%2Fb.pdf",
            "uploads/diaktoll/a\\b.pdf",
            "uploads/diaktoll/a.pdf/",
            "uploads/diaktoll/szam.docx",
            "uploads/diaktoll/szam",
        ] {
            // Its cover is wrong too: nothing of an issue that is left out is
            // looked at any further.
            let wrong = StoredIssue {
                cover_image: Some("uploads/a.txt".to_owned()),
                ..stored(2, pdf)
            };
            let answer = public(vec![
                stored(1, "uploads/diaktoll/a.pdf"),
                wrong,
                stored(3, "uploads/diaktoll/b.pdf"),
            ]);
            let listed: Vec<i64> = answer.issues.iter().map(|issue| issue.id).collect();
            assert_eq!(listed, [1, 3], "{pdf}");
            assert_eq!(
                answer.faults,
                [Fault {
                    id: 2,
                    reason: FaultReason::UnusablePdf,
                }],
                "{pdf}"
            );
        }
        assert_eq!(FaultReason::UnusablePdf.as_str(), "unusable_pdf");
    }

    #[test]
    fn a_cover_that_no_save_accepts_is_none_and_the_issue_stays() {
        for cover in [
            "uploads/",
            "uploads//a.png",
            "uploads/../a.png",
            "uploads/.a.png",
            "uploads/a.pdf",
            "uploads/borito",
        ] {
            let answer = public(vec![StoredIssue {
                cover_image: Some(cover.to_owned()),
                ..stored(4, "uploads/diaktoll/a.pdf")
            }]);
            assert_eq!(answer.issues.len(), 1, "{cover}");
            assert_eq!(answer.issues[0].cover_image, None, "{cover}");
            assert_eq!(
                answer.faults,
                [Fault {
                    id: 4,
                    reason: FaultReason::UnusableCover,
                }],
                "{cover}"
            );
        }
        // No cover is no fault.
        assert_eq!(public(vec![stored(4, "uploads/diaktoll/a.pdf")]).faults, []);
        assert_eq!(FaultReason::UnusableCover.as_str(), "unusable_cover");
    }

    #[test]
    fn a_row_that_the_checks_refuse_is_an_error_that_names_the_row_and_no_path() {
        for pdf in [
            "",
            "uploads/diaktoll",
            "uploads/diaktoll2/titkos.pdf",
            "uploads/titkos.pdf",
            "/uploads/diaktoll/titkos.pdf",
            "https://example.org/titkos.pdf",
        ] {
            let rows = vec![stored(1, "uploads/diaktoll/a.pdf"), stored(6, pdf)];
            let error = public_issues(&base(), rows).expect_err(pdf);
            assert_eq!(error, BrokenIssue::PdfOutsideFolder { id: 6 }, "{pdf}");
            assert_eq!(
                error.to_string(),
                "Diáktoll issue 6 has a PDF outside uploads/diaktoll/, which the \
                 diaktoll_issues_pdf_in_folder CHECK refuses"
            );
        }
        for cover in ["", "uploads", "uploads2/titkos.png", "titkos.png"] {
            let row = StoredIssue {
                cover_image: Some(cover.to_owned()),
                ..stored(6, "uploads/diaktoll/a.pdf")
            };
            let error = public_issues(&base(), vec![row]).expect_err(cover);
            assert_eq!(error, BrokenIssue::CoverOutsideUploads { id: 6 }, "{cover}");
            assert_eq!(
                error.to_string(),
                "Diáktoll issue 6 has a cover outside uploads/, which the \
                 diaktoll_issues_cover_image_in_uploads CHECK refuses"
            );
        }
    }

    /// A path below `folder`, most of them ones that a save accepts.
    fn path_below(folder: &'static str, extensions: &'static str) -> impl Strategy<Value = String> {
        (
            proptest::collection::vec("[a-zőű .%()\\\\]{0,6}", 0..2),
            "[a-zA-ZőŰ0-9 ()\\[\\]+%#?&]{1,8}",
            extensions,
        )
            .prop_map(move |(folders, name, extension)| {
                let mut path = folder.to_owned();
                for segment in folders.iter().chain([&format!("{name}{extension}")]) {
                    path.push('/');
                    path.push_str(segment);
                }
                path
            })
    }

    proptest! {
        /// Whatever a save accepts is listed whole and without a fault, and
        /// whatever it refuses reaches no answer.
        #[test]
        fn an_address_is_sent_exactly_for_a_path_that_a_save_accepts(
            pdf in path_below(PDF_FOLDER, "\\.(pdf|PDF|docx)"),
            cover in proptest::option::of(path_below(UPLOADS, "\\.(jpg|PNG|pdf)")),
        ) {
            let day = NaiveDate::from_ymd_opt(2026, 4, 17);
            let accepted = |pdf: &str, cover: Option<&str>| {
                DiaktollInput::check("Próba", day, pdf, cover, true).is_ok()
            };
            let pdf_accepted = accepted(&pdf, None);
            let cover_accepted = accepted("uploads/diaktoll/a.pdf", cover.as_deref());

            let answer = public(vec![StoredIssue {
                cover_image: cover.clone(),
                ..stored(8, &pdf)
            }]);
            let base = base();
            let sent = |path: &str| media_url(&base, path).expect("an address");
            if pdf_accepted {
                prop_assert_eq!(answer.issues.len(), 1);
                prop_assert_eq!(&answer.issues[0].pdf, &sent(&pdf));
                let expected = cover.as_deref().filter(|_| cover_accepted).map(sent);
                prop_assert_eq!(&answer.issues[0].cover_image, &expected);
                prop_assert_eq!(answer.faults.is_empty(), cover_accepted);
            } else {
                prop_assert_eq!(answer.issues, []);
                prop_assert_eq!(
                    answer.faults,
                    [Fault { id: 8, reason: FaultReason::UnusablePdf }]
                );
            }
        }
    }
}
