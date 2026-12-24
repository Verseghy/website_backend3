//! The normaliser against the bodies that the admin's editor stored, the
//! golden files of `tests/fixtures/e1/` (editor.md §13.6).
//!
//! The admin's tests write those files (`admin/src/test/golden-e1.ts`), so
//! they are the editor's own bytes for `YouTube`'s real embed codes
//! (`admin/test/fixtures/youtube/`) and for its own fixtures: text, marks,
//! lists, tables, media and pastes.
//! Two things follow for the import and for the `content_normalize` task:
//!
//! - normalising an embed code gives the bytes that the editor stores for
//!   it, but for the title that D135 replaces on import and that the editor
//!   replaces only when its user inserts the video;
//! - normalising any body that the editor stored changes nothing and counts
//!   nothing, whatever title an embed has, so `content_normalize` writes no
//!   revision for it (editor.md §8.3), and N5b's table and structure rules
//!   ask for no other shape than the editor's.
//!
//! `tests/domain/embed_cases.rs` holds the invented cases, the refused ones
//! among them.

use std::{fs, path::Path};

use backend3::domain::normalise::normalise;

use super::sanitizer;
use crate::support::repository_root;

/// The `.html` files of the directory `dir` below the repository root whose
/// names start with `prefix`, as `(name, contents)` in name order.
fn html_files(dir: &str, prefix: &str) -> Vec<(String, String)> {
    let dir = repository_root().join(dir);
    let mut files: Vec<(String, String)> = fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "html")
        })
        .filter_map(|path| {
            let name = path.file_stem()?.to_str()?.to_owned();
            name.starts_with(prefix)
                .then(|| (name, read(path.as_path())))
        })
        .collect();
    files.sort();
    assert!(
        !files.is_empty(),
        "no {prefix}*.html in {}: the test would check nothing",
        dir.display()
    );
    files
}

/// The contents of the file `path`.
fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The golden body `stored` with the title that the import gives it: „Videó”
/// for one without a title or with the title of `YouTube`'s embed code
/// (D135).
fn retitled(stored: &str) -> String {
    const VIDEO: &str = r#" title="Videó""#;
    if stored.contains(" title=") {
        stored.replace(r#" title="YouTube video player""#, VIDEO)
    } else {
        stored.replace(r#" height="360""#, &format!(r#" height="360"{VIDEO}"#))
    }
}

#[test]
fn youtubes_own_embed_codes_become_what_the_editor_stores() {
    let sanitizer = sanitizer();
    for (name, code) in html_files("admin/test/fixtures/youtube", "youtube-") {
        let stored = read(
            &repository_root()
                .join("tests/fixtures/e1")
                .join(format!("embed-{name}.html")),
        );
        let out = normalise(&code, &sanitizer)
            .unwrap_or_else(|error| panic!("{name}: the embed code was refused: {error}"));
        assert_eq!(out.html, retitled(&stored), "{name}");
        // The sample of the player API's guide also names its iframe for a
        // script. No rule plans for these attributes, so an editor looks.
        let reviewed: &[&str] = if name == "youtube-dev-sample-autoplay-origin" {
            &[
                "attribute_not_allowed iframe[id]",
                "attribute_not_allowed iframe[type]",
            ]
        } else {
            &[]
        };
        let unplanned: Vec<String> = out
            .report
            .unplanned_removals()
            .map(|(removal, _)| removal.to_string())
            .collect();
        assert_eq!(unplanned, reviewed, "{name}");
    }
}

#[test]
fn what_the_editor_stored_is_left_alone() {
    let sanitizer = sanitizer();
    for (name, stored) in html_files("tests/fixtures/e1", "") {
        let out = normalise(&stored, &sanitizer)
            .unwrap_or_else(|error| panic!("{name}: the body was refused: {error}"));
        assert_eq!(out.html, stored, "{name}");
        assert!(!out.report.has_hits(), "{name}: {:?}", out.report);
        assert!(!out.report.has_unplanned_removals(), "{name}");
    }
}
