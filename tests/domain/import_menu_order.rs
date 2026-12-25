//! The served order of the Információk menü that data-migration.md §6.11
//! pins: the two documents that print it agree, and the rule of the import
//! (`domain::import_mysql::menu_items::Menu`) gives it back from rows that are
//! stored as §6.11 describes them.
//!
//! No check of the import names an id of production, because rehearsals, tests
//! and local runs import other menus: V9 compares the stored menu with the
//! signed entries and the source's rows. That the rule leads from such rows to
//! production's order is what this test shows. It takes the ids from the
//! documents, invents every other value, and prints no name.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use backend3::domain::import_mysql::{
    defects::{DefectDetector, DefectsPart},
    menu_items::{LegacyMenuItem, Menu, Unpositioned},
    options::Mode,
    resolutions::{self, ResolutionFile},
};

use crate::support::repository_root;

/// A parent with its children in the served order, each with whether the
/// document marks it as an item without `lft`.
type ServedLevel = (u32, Vec<(u32, bool)>);

/// The text of `docs/design/<name>`.
fn design(name: &str) -> String {
    std::fs::read_to_string(repository_root().join("docs/design").join(name)).expect(name)
}

/// The number at the start of `text`, after the `**` of a bold one.
fn leading_id(text: &str) -> u32 {
    let digits: String = text
        .trim_start_matches('*')
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().expect("a cell that starts with an id")
}

/// The rows of the table under `head` in `document`, whose children stand
/// between `separator`s, in the order of the table.
fn table(document: &str, head: &str, separator: &str) -> Vec<ServedLevel> {
    let (_, table) = document.split_once(head).expect(head);
    table
        .lines()
        .skip(2)
        .take_while(|line| line.starts_with("| "))
        .map(|line| {
            let mut cells = line.trim_matches(['|', ' ']).split(" | ");
            let parent = leading_id(cells.next().expect("a parent"));
            let children = cells.next().expect("the children").split(separator);
            let children = children
                .map(|child| (leading_id(child), child.starts_with("**")))
                .collect();
            (parent, children)
        })
        .collect()
}

/// §6.11's captured tree.
fn captured() -> Vec<ServedLevel> {
    table(
        &design("data-migration.md"),
        "\n| Parent | Children in served order (id, name) |",
        ", ",
    )
}

/// An invented internal link with the id `id` under `parent` at `lft`.
fn item(id: u32, parent: Option<u32>, lft: Option<u32>) -> LegacyMenuItem {
    LegacyMenuItem {
        id: NonZeroU32::new(id).expect("a row id"),
        name: format!("Próbapont {id}"),
        kind: Some("internal_link".to_owned()),
        link: Some(format!("/proba/{id}")),
        page_id: None,
        parent_id: parent.map(i64::from),
        lft,
        created_at: None,
        updated_at: None,
        deleted_at: None,
    }
}

/// The legacy rows that §6.11 describes: the numbered items stored by id, as
/// they were created, with the nested set's places, and the later ones, which
/// have none, stored in the order in which the live site serves them.
fn stored(tree: &[ServedLevel]) -> Vec<LegacyMenuItem> {
    let mut next = 0;
    let mut place = || {
        next += 1;
        Some(next)
    };
    let mut numbered = Vec::new();
    let mut later = Vec::new();
    for (parent, children) in tree {
        numbered.push(item(*parent, None, place()));
        for (id, without_place) in children {
            if *without_place {
                later.push(item(*id, Some(*parent), None));
            } else {
                numbered.push(item(*id, Some(*parent), place()));
            }
        }
    }
    numbered.sort_by_key(|row| row.id);
    numbered.extend(later);
    numbered
}

/// The children of each parent in the order of the positions that the import
/// gives them, the top level under `None`.
fn imported(menu: &Menu) -> BTreeMap<Option<u32>, Vec<u32>> {
    let mut levels: BTreeMap<Option<u32>, Vec<(i32, u32)>> = BTreeMap::new();
    for (_, place) in menu.placed(&BTreeSet::new()) {
        levels
            .entry(place.parent.map(NonZeroU32::get))
            .or_default()
            .push((place.position, place.id.get()));
    }
    levels
        .into_iter()
        .map(|(parent, mut children)| {
            children.sort_unstable();
            (parent, children.into_iter().map(|(_, id)| id).collect())
        })
        .collect()
}

#[test]
fn the_two_documents_pin_one_order() {
    let ids = |tree: Vec<ServedLevel>| -> Vec<(u32, Vec<u32>)> {
        tree.into_iter()
            .map(|(parent, children)| (parent, children.into_iter().map(|(id, _)| id).collect()))
            .collect()
    };
    let decided = table(
        &design("adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md"),
        "\n| Parent (position) | Children in position order (id, name) |",
        " · ",
    );
    assert_eq!(ids(captured()), ids(decided));
}

#[test]
fn the_rule_gives_the_order_that_the_document_pins() {
    let tree = captured();
    let without_place: usize = tree
        .iter()
        .flat_map(|(_, children)| children)
        .filter(|(_, without_place)| *without_place)
        .count();
    let items = tree
        .iter()
        .map(|(_, children)| 1 + children.len())
        .sum::<usize>();
    assert_eq!(
        (tree.len(), items, without_place),
        (2, 23, 5),
        "§6.11 counts 2 roots, 23 rows and 5 items without `lft`"
    );

    let rows = stored(&tree);
    let menu = Menu::new(&rows, &BTreeSet::new(), Mode::Apply).expect("a sound menu");
    let mut expected: BTreeMap<Option<u32>, Vec<u32>> = tree
        .iter()
        .map(|(parent, children)| {
            let children = children.iter().map(|(id, _)| *id).collect();
            (Some(*parent), children)
        })
        .collect();
    expected.insert(None, tree.iter().map(|(parent, _)| *parent).collect());
    assert_eq!(imported(&menu), expected);
}

#[test]
fn the_documents_example_entry_signs_the_order_of_its_level() {
    // The one entry of §8.2's example that is about the menu.
    let document = design("data-migration.md");
    let (_, example) = document
        .split_once("\n[[menu_unpositioned]] ")
        .expect("the example of §8.2");
    let entry: Vec<&str> = example
        .lines()
        .skip(1)
        .take_while(|line| !line.is_empty() && !line.starts_with(['[', '`']))
        .collect();
    let entry = entry.join("\n");
    let file: ResolutionFile =
        resolutions::parse(&format!("version = 1\n[[menu_unpositioned]]\n{entry}"))
            .expect("a valid entry");
    let signed = file.menu_unpositioned.first().expect("one entry");

    let tree = captured();
    let parent = signed.parent_id.expect("a parent").get();
    let without_place: Vec<u32> = tree
        .iter()
        .find(|(id, _)| *id == parent)
        .expect("the parent of the example")
        .1
        .iter()
        .filter(|(_, without_place)| *without_place)
        .map(|(id, _)| *id)
        .collect();
    let order: Vec<u32> = signed.served_order.iter().map(|id| id.get()).collect();
    assert_eq!(order, without_place);

    // And D9 takes it: of the menu's levels, only the other is unsigned.
    let menu = Menu::new(&stored(&tree), &BTreeSet::new(), Mode::DryRun).expect("a sound menu");
    let mut part = DefectsPart::default();
    DefectDetector::new(Mode::DryRun, &file)
        .run(
            &Unpositioned::default(),
            &menu.levels(&BTreeMap::new(), &BTreeSet::new()),
            &mut part,
        )
        .expect("a dry run goes on");
    let unsigned = part.conclude().expect_err("the other level has no entry");
    assert_eq!(unsigned.lines.len(), 1, "{unsigned}");
}
