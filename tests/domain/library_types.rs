//! The admin's copy of the media library's allow-list
//! (`admin/src/resources/media/upload-rules.ts`) against the server's,
//! `domain::library_types` (ADR 0015 §6). An extension that only the server
//! has could not be uploaded, and one that only the admin has would be sent
//! and refused.

use std::collections::BTreeSet;

use backend3::domain::{library_types::DocumentExtension, media_rules::ImageExtension};

use crate::support::repository_root;

/// The admin module with the copy.
const MIRROR: &str = "admin/src/resources/media/upload-rules.ts";

#[test]
fn the_admin_offers_the_extensions_that_the_server_takes() {
    let path = repository_root().join(MIRROR);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let list = source
        .split_once("export const UPLOAD_EXTENSIONS = [")
        .and_then(|(_, rest)| rest.split_once("] as const"))
        .unwrap_or_else(|| panic!("{MIRROR} must declare UPLOAD_EXTENSIONS"))
        .0;
    // Every second piece is inside the quotes.
    let offered: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    let taken: BTreeSet<&str> = ImageExtension::ALL
        .map(ImageExtension::as_str)
        .into_iter()
        .chain(DocumentExtension::ALL.map(DocumentExtension::as_str))
        .collect();
    assert_eq!(offered.len(), taken.len(), "{offered:?}");
    assert_eq!(BTreeSet::from_iter(offered), taken);
}
