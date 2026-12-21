//! The admin's mirror of the shared admin list contract,
//! `admin/src/data-provider/list-contract.ts`, against the server's side,
//! `domain::list_query` (parity SHR-02, SHR-03, SHR-04; ADR 0005).
//!
//! Why this test exists: the admin writes every list request itself (the
//! generic handlers of `admin/src/data-provider/list-handlers.ts`), so its
//! parameter names, its page sizes and its id cap must be the server's. A
//! page size the server does not offer, or a parameter it spells another
//! way, would make a list screen answer `422` for every editor. The admin
//! module keeps each constant on one line, in the form below, and this test
//! reads those lines; the admin's own tests (`list-contract.test.ts`) pin
//! what the screens build on them.

use backend3::domain::{
    authors, banners, canteen, colleagues, diaktoll, dishes, events, labels,
    list_query::{
        DEFAULT_PER_PAGE, FilterKey, ListSpec, MAX_FILTER_IDS, ORDER_PARAM, PAGE_PARAM, PAGE_SIZES,
        PER_PAGE_PARAM, SEARCH_PARAM, SORT_PARAM, TRASH_PARAM,
    },
    menu, notices, pages, posts, users,
};

use crate::support::repository_root;

/// The admin module that mirrors the contract.
const MIRROR: &str = "admin/src/data-provider/list-contract.ts";

/// The id filter that the admin's `getMany` sends, as the mirror names it.
const ID_FILTER_PARAM: &str = "id";

/// Every resource the admin lists: its name, its list spec and the columns its
/// search box covers (ADR 0020 §3 and the resource's parity row), none when
/// the list has no search box. A slice that adds a resource's list adds its
/// entry here. The fixed lists (the roles, the permissions) take no query, so
/// they have no spec and no entry. The global trash (`domain::trash::LIST`) and
/// the activity log (`domain::history::LOG`) have no entry either: an id alone
/// names no record of the first, and nothing refers to an entry of the second,
/// so `getMany` never asks for them.
const LIST_SPECS: &[(&str, &ListSpec, &[&str])] = &[
    ("labels", &labels::LIST, &["name"]),
    ("authors", &authors::LIST, &["name", "description"]),
    ("users", &users::LIST, &["name", "email"]),
    ("posts", &posts::LIST, &["title", "authors.name"]),
    ("pages", &pages::LIST, &["title", "internal_note", "slug"]),
    (
        "menu_items",
        &menu::LIST,
        &["name", "link", "pages.title", "parents.name"],
    ),
    ("colleagues", &colleagues::LIST, &["name", "jobs"]),
    ("events", &events::LIST, &["title", "description"]),
    ("dishes", &dishes::LIST, &["name"]),
    ("notices", &notices::LIST, &["message", "link"]),
    // No search: a canteen day has no text column (recipe 11 step 1).
    ("canteen_days", &canteen::LIST, &[]),
    ("diaktoll_issues", &diaktoll::LIST, &["title"]),
    ("banners", &banners::LIST, &["alt", "link", "image"]),
];

#[test]
fn the_admin_mirrors_the_list_contract() {
    let path = repository_root().join(MIRROR);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let sizes = PAGE_SIZES.map(|size| size.to_string()).join(", ");
    for line in [
        format!("export const PAGE_PARAM = {PAGE_PARAM:?}"),
        format!("export const PER_PAGE_PARAM = {PER_PAGE_PARAM:?}"),
        format!("export const SORT_PARAM = {SORT_PARAM:?}"),
        format!("export const ORDER_PARAM = {ORDER_PARAM:?}"),
        format!("export const ID_FILTER_PARAM = {ID_FILTER_PARAM:?}"),
        format!("export const SEARCH_PARAM = {SEARCH_PARAM:?}"),
        format!("export const TRASH_PARAM = {TRASH_PARAM:?}"),
        format!("export const PAGE_SIZES = [{sizes}] as const"),
        format!("export const DEFAULT_PER_PAGE = {DEFAULT_PER_PAGE}"),
        format!("export const MAX_FILTER_IDS = {MAX_FILTER_IDS}"),
    ] {
        assert!(
            source.lines().any(|candidate| candidate == line),
            "{} must contain the line `{line}`, the value of domain::list_query",
            path.display()
        );
    }
}

#[test]
fn every_resource_list_searches_the_columns_stated_for_it() {
    // SHR-04. Stating the columns beside the spec makes a list without a
    // search box a choice, not an oversight: not every list has one (the
    // activity log has only the filters of ADR 0011 §8).
    for (resource, spec, searched) in LIST_SPECS {
        let filter = spec.filter(SEARCH_PARAM);
        assert_eq!(
            filter.as_ref().map_or(&[][..], |key| key.kind.columns()),
            *searched,
            "{resource}: the columns of its FilterKey::search and those LIST_SPECS states differ"
        );
    }
}

#[test]
fn every_resource_list_takes_the_id_filter_that_get_many_sends() {
    // ra-core's getMany reads records through the list's `id` filter (recipe
    // 11 step 1 of the project skill, the list contract).
    for (resource, spec, _) in LIST_SPECS {
        assert_eq!(
            spec.filter(ID_FILTER_PARAM),
            Some(FilterKey::ids(ID_FILTER_PARAM, "id")),
            "{resource}: its ListSpec needs the `{ID_FILTER_PARAM}` filter of kind Ids"
        );
    }
    // getMany asks for its ids on one page of the largest size, so every
    // record they name is in the answer.
    assert_eq!(
        PAGE_SIZES.into_iter().map(usize::from).max(),
        Some(MAX_FILTER_IDS)
    );
}
