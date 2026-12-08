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

/// The extensions that the array `name` of [`MIRROR`] lists.
fn offered(name: &str) -> Vec<String> {
    let path = repository_root().join(MIRROR);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let list = source
        .split_once(&format!("export const {name} = ["))
        .and_then(|(_, rest)| rest.split_once("] as const"))
        .unwrap_or_else(|| panic!("{MIRROR} must declare {name}"))
        .0;
    // Every second piece is inside the quotes.
    list.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_admin_offers_the_extensions_that_the_server_takes() {
    let images = ImageExtension::ALL.map(ImageExtension::as_str);
    let library = images
        .into_iter()
        .chain(DocumentExtension::ALL.map(DocumentExtension::as_str));
    for (name, taken) in [
        ("IMAGE_EXTENSIONS", BTreeSet::from(images)),
        ("UPLOAD_EXTENSIONS", library.collect()),
    ] {
        let offered = offered(name);
        assert_eq!(offered.len(), taken.len(), "{name}: {offered:?}");
        let offered: BTreeSet<&str> = offered.iter().map(String::as_str).collect();
        assert_eq!(offered, taken, "{name}");
    }
}
