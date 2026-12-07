//! The lint behind the cost tests of the normaliser and the sanitiser: every
//! walk is counted.
//!
//! The cost tests (`src/domain/normalise/cost.rs`) count the nodes that the
//! code visits, and fail when it visits the body again for every element.
//! `src/domain/rich_text/walks.rs` and `src/domain/normalise/dom.rs` do the
//! counting. Code that called ego-tree or scraper itself would walk
//! uncounted, and a quadratic walk would pass. So the rest of
//! `src/domain/normalise/` and the files of [`SANITISER`] must not use one
//! of [`UNCOUNTED`], called as a method or named as a path
//! (`NodeRef::parent`), nor the field `tree` of scraper's `Html`.
//!
//! The `#[cfg(test)]` items are skipped: the tests' own walks are not the
//! work that the cost tests count.
//!
//! Limits: a text check, like the rest of `tests/architecture.rs`. It does
//! not see a walk in a function of another file that the code calls.

use std::fs;

use super::{
    admin_mounts::{Piece, pieces, test_items},
    src_dir,
};

/// The files of `src/domain/rich_text/` that run in `Sanitizer::sanitize`
/// and read a parsed body.
const SANITISER: &[&str] = &["report.rs", "sanitize.rs", "structure.rs"];

/// The modules whose functions count: `dom::parent` is no uncounted walk.
const COUNTED: &[&str] = &["dom", "walks"];

/// The methods of ego-tree's `NodeRef` and `NodeMut` and of scraper's
/// `ElementRef` and `Html` that walk over nodes, step from one to another or
/// move them.
const UNCOUNTED: &[&str] = &[
    "ancestors",
    "append_id",
    "child_elements",
    "children",
    "clone_subtree",
    "descendants",
    "descendent_elements",
    "first_child",
    "first_children",
    "for_each_ancestor",
    "for_each_child",
    "for_each_descendant",
    "for_each_next_sibling",
    "for_each_prev_sibling",
    "for_each_sibling",
    "html",
    "inner_html",
    "insert_id_after",
    "insert_id_before",
    "into_first_child",
    "into_last_child",
    "into_next_sibling",
    "into_parent",
    "into_prev_sibling",
    "last_child",
    "last_children",
    "next_sibling",
    "next_siblings",
    "parent",
    "prepend_id",
    "prev_sibling",
    "prev_siblings",
    "reparent_from_id_append",
    "reparent_from_id_prepend",
    "select",
    "text",
    "traverse",
];

/// The uncounted walks in `source`, each as its line and what it names.
///
/// - `source`: the text of a file that this lint covers.
fn uncounted_walks(source: &str) -> Vec<(usize, String)> {
    let (pieces, lines): (Vec<Piece>, Vec<usize>) = pieces(source).into_iter().unzip();
    let skipped = test_items(&pieces);
    let uncounted = |name: &String| UNCOUNTED.contains(&name.as_str());
    let counts =
        |module: &Piece| matches!(module, Piece::Word(name) if COUNTED.contains(&name.as_str()));
    pieces
        .windows(3)
        .enumerate()
        .filter(|(index, _)| !skipped.iter().any(|range| range.contains(index)))
        .filter_map(|(index, window)| match window {
            [Piece::Punct('.'), Piece::Word(name), next]
                if name == "tree" || (uncounted(name) && next == &Piece::Punct('(')) =>
            {
                Some((lines[index + 1], name.clone()))
            }
            [module, Piece::PathSep, Piece::Word(name)] if uncounted(name) && !counts(module) => {
                Some((lines[index + 2], name.clone()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_normaliser_and_the_sanitiser_walk_the_tree_only_through_counted_helpers() {
    let domain = src_dir().join("domain");
    let dom = domain.join("normalise/dom.rs");
    let mut files = Vec::new();
    super::rust_files(&domain.join("normalise"), &mut files);
    assert!(files.contains(&dom), "{} is gone", dom.display());
    files.retain(|file| *file != dom);
    files.extend(
        SANITISER
            .iter()
            .map(|name| domain.join("rich_text").join(name)),
    );
    let mut found = Vec::new();
    for file in files {
        let source =
            fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        let name = file.strip_prefix(&domain).expect("a file of src/domain/");
        for (line, what) in uncounted_walks(&source) {
            found.push(format!("{}:{line}: `{what}`", name.display()));
        }
    }
    assert!(
        found.is_empty(),
        "these lines of src/domain/ reach the parsed body where the cost tests do not count it; \
         use the functions of normalise/dom.rs in the normaliser and of rich_text/walks.rs in \
         the sanitiser:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_scanner_flags_each_uncounted_walk_and_nothing_else() {
    for walk in UNCOUNTED {
        for (source, line) in [
            (format!("fn f() {{\n    node\n        .{walk}();\n}}"), 3),
            (
                format!("fn f() {{\n    successors(x, NodeRef::{walk});\n}}"),
                2,
            ),
            (
                format!("fn f() {{ <NodeRef<'_, Node>>::{walk}(&node); }}"),
                1,
            ),
        ] {
            assert_eq!(
                uncounted_walks(&source),
                [(line, (*walk).to_owned())],
                "{source}"
            );
        }
    }
    assert_eq!(
        uncounted_walks("fn f() { html.tree.get(id); }"),
        [(1, "tree".to_owned())]
    );
    // A walk after a test item is found again.
    assert_eq!(
        uncounted_walks("#[cfg(test)]\nmod cost;\nfn f() { node.children(); }"),
        [(3, "children".to_owned())]
    );
    for counted in [
        "fn f() { dom::children_of(node).any(shows); dom::children(html, id); }",
        "fn f() { dom::parent(node); walks::children_of(node).rev(); }",
        "fn f() { entry.children.len(); node.has_children(); } // node.children()",
        "fn f() {}\n#[cfg(test)]\nfn fresh() { node.children(); }",
        "#[cfg(test)]\nmod tests { fn f() { html.tree.nodes(); } }",
    ] {
        assert_eq!(uncounted_walks(counted), [], "{counted}");
    }
}
