//! The addresses of files in the answers, and the markup of the HTML bodies
//! (public-api.md §2.3, §2.4; editor.md §3.6).

use percent_encoding::percent_decode_str;
use scraper::Html;
use serde_json::Value;

use crate::domain::{
    base_url::BaseUrl,
    storage_rules::{STORAGE_PREFIX, parse_request_path},
};

/// The members of an answer that hold the address of a picture or a file, or
/// a list of them. `tests/tasks/smoke_public_api/mod.rs` holds the list to
/// the document.
pub const FILE_MEMBERS: [&str; 5] = ["image", "images", "indexImage", "coverImage", "pdf"];

/// The member of an answer that holds an HTML body, held to the document by
/// the same test.
pub const HTML_MEMBER: &str = "content";

/// The folder below the storage prefix that a picture of a body is in
/// (editor.md §3.6).
const UPLOADS: &str = "/uploads/";

/// Everything in an answer that the checks of the addresses and of the
/// bodies look at.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Contents<'a> {
    /// The addresses of files.
    pub addresses: Vec<&'a str>,
    /// The HTML bodies.
    pub bodies: Vec<&'a str>,
}

/// The addresses and the bodies in `value`, at any depth.
///
/// - `value`: the body of an answer.
#[must_use]
pub fn contents(value: &Value) -> Contents<'_> {
    let mut found = Contents::default();
    collect(value, &mut found);
    found
}

/// The recursion of [`contents`]. `serde_json` refuses a text that is nested
/// deeper than 128 levels, so neither does this go deeper.
fn collect<'a>(value: &'a Value, found: &mut Contents<'a>) {
    match value {
        Value::Object(members) => {
            for (name, member) in members {
                if FILE_MEMBERS.contains(&name.as_str()) {
                    match member {
                        Value::Array(items) => {
                            found
                                .addresses
                                .extend(items.iter().filter_map(Value::as_str));
                        }
                        member => found.addresses.extend(member.as_str()),
                    }
                } else if name == HTML_MEMBER {
                    found.bodies.extend(member.as_str());
                }
                collect(member, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect(item, found)),
        _ => {}
    }
}

/// What is wrong with the address of a file, `None` when nothing is.
///
/// - `base`: what every such address starts with, the media server's base.
/// - `address`: the address.
#[must_use]
pub fn address_problem(base: &BaseUrl, address: &str) -> Option<&'static str> {
    match address
        .strip_prefix(base.as_str())
        .and_then(|rest| rest.strip_prefix('/'))
    {
        None => Some("an address of a file does not start with `media_base_url`"),
        Some(path) => (!names_a_file(path)).then_some("an address names a directory, not a file"),
    }
}

/// Whether `path`, below the media server's base, names a file in a folder:
/// two segments or more, none of them empty or starting with a dot, and a
/// last one with an extension, which every stored file has.
fn names_a_file(path: &str) -> bool {
    if path.contains(['?', '#']) {
        return false;
    }
    let segments: Vec<_> = path
        .split('/')
        .map(|segment| percent_decode_str(segment).decode_utf8_lossy())
        .collect();
    segments.len() >= 2
        && segments.last().is_some_and(|name| has_extension(name))
        && segments
            .iter()
            .all(|segment| !segment.is_empty() && !segment.starts_with('.'))
}

/// Whether the file name `name` has an extension after something.
fn has_extension(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(stem, extension)| !stem.is_empty() && !extension.is_empty())
}

/// Whether `address`, the `src` of a picture in a body, is that of a file
/// below `/storage/uploads/`.
///
/// It is read as both media servers read a request
/// ([`parse_request_path`]), and not as strictly as [`names_a_file`], which
/// holds for the addresses that backend3 builds itself: the sanitiser keeps
/// `/storage/uploads//a.jpg` in a body, and the servers skip the empty segment
/// and send the file, so that picture is not broken.
fn is_uploaded_picture(address: &str) -> bool {
    !address.contains(['?', '#'])
        && !address.ends_with('/')
        && address
            .strip_prefix(STORAGE_PREFIX)
            .filter(|path| path.starts_with(UPLOADS))
            .and_then(|path| parse_request_path(path).ok())
            .is_some_and(|path| {
                let segments = path.segments();
                segments.len() >= 2 && segments.last().is_some_and(|name| has_extension(name))
            })
}

/// What the markup of a body holds that it must not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BodyProblems {
    /// Active content: a `script` element or an event attribute.
    pub markup: Vec<&'static str>,
    /// Pictures whose address the site could not load.
    pub pictures: Vec<&'static str>,
}

/// Looks through one HTML body, parsed as a browser parses it.
///
/// The body's pictures are addressed from the root of the site,
/// `/storage/uploads/...`, and never with the media server's base: the
/// sanitiser writes them so, and every host of the site serves that path.
///
/// - `html`: the body.
#[must_use]
pub fn body_problems(html: &str) -> BodyProblems {
    let mut problems = BodyProblems::default();
    let fragment = Html::parse_fragment(html);
    for element in fragment.tree.values().filter_map(|node| node.as_element()) {
        if element.name() == "script" {
            problems.markup.push("a body has a `script` element");
        }
        // `onclick`, `onerror`, ...: HTML has no other attribute in `on`.
        if element.attrs().any(|(name, _)| name.starts_with("on")) {
            problems.markup.push("a body has an event attribute");
        }
        if element.name() == "img" && !element.attr("src").is_some_and(is_uploaded_picture) {
            problems
                .pictures
                .push("a picture of a body is not a file below `/storage/uploads/`");
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::domain::{
        media_rules::EntityImageFolder,
        public_media,
        rich_text::{policy::SanitizePolicy, url_rules::image_src},
    };

    fn base() -> BaseUrl {
        BaseUrl::parse("https://media.example.org/storage").expect("a base")
    }

    #[test]
    fn the_addresses_and_bodies_are_found_at_any_depth() {
        let answer = json!({ "items": [{
            "indexImage": "a", "images": ["b", "c"], "content": "<p>d</p>",
            "author": { "image": null }, "title": "e",
        }], "pdf": "f" });
        let mut found = contents(&answer);
        found.addresses.sort_unstable();
        assert_eq!(found.addresses, ["a", "b", "c", "f"]);
        assert_eq!(found.bodies, ["<p>d</p>"]);
    }

    #[test]
    fn an_address_starts_with_the_base_and_names_a_file() {
        for good in [
            "/posts_images/index/0123456789abcdef0123456789abcdef.jpg",
            "/authors_images/a.PNG",
            "/uploads/diaktoll/sz%C3%A1m%201%20(2).pdf",
        ] {
            assert_eq!(address_problem(&base(), &format!("{}{good}", base())), None);
        }
        for bad in [
            "",
            "/",
            "/posts_images",
            "/posts_images/",
            "/posts_images/index",
            "/a.jpg",
            "/posts_images//a.jpg",
            "/posts_images/.jpg",
            "/posts_images/../a.jpg",
            "/posts_images/%2E%2E/a.jpg",
            "/posts_images/a.jpg?x",
            "/posts_images/a.",
            "x/posts_images/a.jpg",
        ] {
            assert!(
                address_problem(&base(), &format!("{}{bad}", base())).is_some(),
                "{bad}"
            );
        }
        for foreign in [
            "https://other.example.org/storage/a/b.jpg",
            "/storage/a/b.jpg",
        ] {
            assert!(address_problem(&base(), foreign).is_some(), "{foreign}");
        }
    }

    #[test]
    fn a_body_without_active_content_and_with_stored_pictures_is_good() {
        for good in ["", "<h2>A</h2><p>on <a href=\"/x\">b</a></p>"] {
            assert_eq!(body_problems(good), BodyProblems::default(), "{good}");
        }
        let picture = |src: &str| body_problems(&format!("<p><img src=\"{src}\" alt=\"\"></p>"));
        for src in [
            "/storage/uploads/posts/612/k%C3%A9p.jpg",
            "/storage/uploads/kep (1).JPG",
            "/storage/uploads//posts//a.jpg",
        ] {
            assert_eq!(picture(src), BodyProblems::default(), "{src}");
        }
        for src in [
            "https://media.example.org/storage/uploads/posts/a.jpg",
            "/storage/posts_images/a.jpg",
            "/storage/uploads/",
            "/storage/uploads/posts/",
            "/storage/uploads/a.jpg/",
            "/storage/uploads/a.jpg?x",
            "/storage/uploads/.a.jpg",
            "/storage/uploads/../posts_images/a.jpg",
            "/storage/uploads/a",
            "data:image/png;base64,AAAA",
            "",
        ] {
            assert_eq!(picture(src).pictures.len(), 1, "{src}");
        }
        assert_eq!(body_problems("<img alt=\"\">").pictures.len(), 1);
    }

    #[test]
    fn active_content_is_found_as_a_browser_finds_it() {
        for html in [
            "<script>x()</script>",
            "<p>a<ScRiPt src=x></p>",
            "<svg><script>x()</script></svg>",
            "<p ONCLICK=x()>a</p>",
            "<svg/onload=x()>",
            // A name that no browser knows yet counts too.
            "<p onsomethingnew=x()>a</p>",
            "<img src=\"/storage/uploads/a/b.jpg\" onerror=\"x()\">",
        ] {
            assert_eq!(body_problems(html).markup.len(), 1, "{html}");
        }
        for text in [
            "<p>&lt;script&gt;x()&lt;/script&gt;</p>",
            "<p title=\"onclick=x()\">onclick=x()</p>",
        ] {
            assert_eq!(body_problems(text), BodyProblems::default(), "{text}");
        }
    }

    proptest! {
        #[test]
        fn every_address_that_backend3_makes_for_a_named_file_is_good(
            stem in "[a-zA-Z0-9 áűŐ()\\[\\]%_-]{1,20}",
            extension in "[a-zA-Z]{1,4}",
        ) {
            let name = format!("{stem}.{extension}");
            let entity = public_media::entity_media_url(
                &base(), EntityImageFolder::PostIndexImages, &format!("index/{name}"),
            ).expect("a stored value");
            let library = public_media::media_url(&base(), &format!("uploads/{name}"))
                .expect("a path");
            for address in [entity, library] {
                prop_assert_eq!(address_problem(&base(), &address), None, "{}", address);
            }
        }

        /// The sanitiser decides what a stored body can hold, and the media
        /// servers which of that they send. The suite refuses none of it.
        #[test]
        fn every_picture_that_the_sanitiser_keeps_and_the_servers_send_is_good(
            folders in "(/{1,2}[a-zA-Z0-9 áő()%_.-]{0,8}){0,3}",
            stem in "[a-zA-Z0-9 áő()%_-]{1,8}",
            extension in prop::sample::select(vec!["jpg", "JPEG", "png", "gif", "webp"]),
        ) {
            let typed = format!("/storage/uploads{folders}/{stem}.{extension}");
            if let Some(kept) = image_src(&SanitizePolicy::content_v1(), &typed)
                && parse_request_path(kept.trim_start_matches(STORAGE_PREFIX)).is_ok()
            {
                let problems = body_problems(&format!("<img src=\"{kept}\" alt=\"\">"));
                prop_assert_eq!(problems, BodyProblems::default(), "{}", kept);
            }
        }

        #[test]
        fn any_text_is_read_without_a_panic(html in "\\PC{0,200}", address in "\\PC{0,60}") {
            let _ = body_problems(&html);
            let _ = address_problem(&base(), &address);
        }
    }
}
