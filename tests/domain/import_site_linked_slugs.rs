//! The pages that the website's own templates link to, which the import never
//! offers for hiding and never hides (docs/design/data-migration.md §8.1,
//! D10; `domain::import_mysql::pages::SITE_LINKED_SLUGS`), are the ones that
//! docs/design/public-api.md §3 says must stay published. The source holds
//! none of these links, so a slug that is missing or misspelt in the constant
//! would put its page on the editors' sign-off sheet without a word; this test
//! keeps the list and the specification equal instead.

use backend3::domain::import_mysql::pages::SITE_LINKED_SLUGS;

use crate::support::repository_root;

/// The slugs in backticks after `The slugs the Angular templates hard-code
/// must stay published: ` in public-api.md, in their order.
fn slugs_that_must_stay_published() -> Vec<String> {
    let document = std::fs::read_to_string(repository_root().join("docs/design/public-api.md"))
        .expect("docs/design/public-api.md");
    let list = document
        .split_once("The slugs the Angular templates hard-code must stay published: ")
        .expect("the sentence of section 3")
        .1
        .split_once(" (research: ")
        .expect("the end of the list")
        .0;
    // Every second part stands between two backticks.
    list.split('`')
        .skip(1)
        .step_by(2)
        .map(ToOwned::to_owned)
        .collect()
}

#[test]
fn the_import_keeps_the_pages_published_that_the_public_api_names() {
    assert_eq!(slugs_that_must_stay_published(), SITE_LINKED_SLUGS);
}
