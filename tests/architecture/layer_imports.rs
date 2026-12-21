//! The layer rule of ADR 0008, "Allowed dependencies": the controllers
//! depend on the models, the DTOs and the domain, and nothing below them
//! depends on the controllers. Only `src/app.rs`, the `Hooks` wiring, and
//! the binary name `crate::controllers`; the code of `src/models/`,
//! `src/dtos/`, `src/workers/`, `src/tasks/` and `src/initializers/` never
//! does ([`LOWER_LAYERS`]). backend3 has no initializer yet, so the scan
//! covers `src/initializers/` once it exists ([`LAYERS_TO_COME`]).
//! A task or a worker runs without a request, so an answer type or a
//! handler's helper that it reached for would bring the HTTP layer into it,
//! and a model that named a controller would close a cycle between the two.
//! `src/domain/` is held to more by the purity check of
//! `tests/architecture.rs`, which refuses every `crate::` path outside the
//! domain.
//!
//! The scan reads the leaves of every `use` tree ([`super::use_leaves`]:
//! `use crate::{models, controllers::admin}` has two) and every other path
//! that starts with `crate`, `self` or `super`, and resolves each from the
//! file's module as [`super::crate_path`] does. A module inside a file
//! (`mod tests`) is not counted, so a `super::` path there resolves no deeper
//! than Rust resolves it, and one that reaches the controllers is always
//! found. Unit tests are not skipped: a test of a model has no more reason
//! to name a controller than the model has.
//!
//! A glob of the crate root (`use crate::*;`, or `use super::*;` in a
//! layer's `mod.rs`) brings `controllers` into scope, after which a path that
//! starts with `controllers::` names the crate's own. So in a file with such
//! a glob the scan also reports every path and `use` leaf that starts with
//! `controllers`, unless a `::` or a `.` comes before it. The glob alone is
//! not reported: a `mod tests { use super::*; }` in a layer's `mod.rs` reads
//! to the scan as a glob of the crate root, because the scan does not count
//! the inline module, and it names no controller.
//!
//! Limits: a text check, like the rest of `tests/architecture.rs`. It does
//! not follow a name that a `use` brought in (`use crate as root;` and then
//! `root::controllers`), a glob that a parent module re-exports, or a macro
//! that writes the path; review covers those.

use std::{fs, path::Path};

use super::{
    Token, crate_path, ident, module_path, path_at, rust_files, src_dir, strip, tokenize,
    use_leaves,
};

/// The directories of `src/` whose code must not name the controllers: the
/// lower layers of ADR 0008's "Allowed dependencies".
const LOWER_LAYERS: &[&str] = &["models", "dtos", "workers", "tasks", "initializers"];

/// The lower layers that `src/` may not have yet, which the scan covers once
/// they exist. Every other layer must exist and hold Rust files, so that a
/// misspelt or moved directory fails the check instead of passing it empty.
const LAYERS_TO_COME: &[&str] = &["initializers"];

/// The module of `src/` that only `src/app.rs` and the binary may name.
const CONTROLLERS: &str = "controllers";

/// The words that start a path that the scan resolves outside a `use`: from
/// the crate's root, from the file's module and from its parent.
const PATH_STARTS: &[&str] = &["crate", "self", "super"];

/// Every path of `source` that resolves into `crate::controllers`, as
/// written: the leaves of its `use` trees first, a glob with its `*`, then
/// the other paths, each in the order of the source. In a file with a glob
/// of the crate root, a path or leaf that starts with `controllers` counts
/// too (the module documentation).
///
/// - `module`: the module path of the file below `src/`
///   ([`super::module_path`]), from which `self::` and `super::` resolve.
/// - `source`: the text of the file. Comments and literals are stripped
///   first, so neither a doc comment nor a string names a path.
fn controller_paths(module: &[String], source: &str) -> Vec<String> {
    let tokens = tokenize(&strip(source));
    let mut paths: Vec<Vec<String>> = use_leaves(&tokens)
        .into_iter()
        .map(|leaf| {
            let mut path = leaf.path;
            if leaf.glob {
                path.push("*".to_owned());
            }
            path
        })
        .collect();
    let mut index = 0;
    while index < tokens.len() {
        let previous = index.checked_sub(1).and_then(|before| tokens.get(before));
        match ident(tokens.get(index)) {
            // A `use` statement's paths are its leaves, read above.
            Some("use") => {
                index += tokens[index..]
                    .iter()
                    .position(|token| token == &Token::Punct(';'))
                    .unwrap_or(tokens.len() - index);
            }
            // The first word of a path, not a segment inside one; a bare
            // `controllers::` only as a path, not a field or a method
            // (`self.controllers`), which a `.` comes before.
            Some(word)
                if previous != Some(&Token::PathSep)
                    && (PATH_STARTS.contains(&word)
                        || (word == CONTROLLERS
                            && previous != Some(&Token::Punct('.'))
                            && tokens.get(index + 1) == Some(&Token::PathSep))) =>
            {
                let path = path_at(&tokens, index);
                // Past its segments and the separators between them.
                index += 2 * path.len() - 1;
                paths.push(path);
            }
            _ => index += 1,
        }
    }
    // `crate::*` and a `super::*` that climbs to the root both resolve to
    // the root's glob, `["*"]`.
    let root_glob = paths.iter().any(|path| crate_path(module, path) == ["*"]);
    paths
        .into_iter()
        .filter(|path| {
            let bare = path.first().is_some_and(|first| first == CONTROLLERS);
            (root_glob && bare)
                || crate_path(module, path)
                    .first()
                    .is_some_and(|first| first == CONTROLLERS)
        })
        .map(|path| path.join("::"))
        .collect()
}

#[test]
fn the_layers_below_the_controllers_never_name_them() {
    let src = src_dir();
    let mut report = Vec::new();
    for layer in LOWER_LAYERS {
        let directory = src.join(layer);
        if LAYERS_TO_COME.contains(layer) && !directory.exists() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&directory, &mut files);
        assert!(!files.is_empty(), "src/{layer}/ has no Rust files");
        for file in files {
            let relative = file.strip_prefix(&src).expect("a file of src/");
            let source = fs::read_to_string(&file)
                .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
            for path in controller_paths(&module_path(relative), &source) {
                report.push(format!("src/{}: names `{path}`", relative.display()));
            }
        }
    }
    report.sort();
    assert!(
        report.is_empty(),
        "only src/app.rs and the binary depend on the controllers (ADR 0008, \"Allowed \
         dependencies\"); move what these use into src/models/, src/dtos/ or src/domain/:\n{}",
        report.join("\n")
    );
}

/// What the scan finds in `source` as the file `file` below `src/`.
fn scan(file: &str, source: &str) -> Vec<String> {
    controller_paths(&module_path(Path::new(file)), source)
}

#[test]
fn layer_scanner_flags_every_path_into_the_controllers() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "models/users.rs",
            "use crate::controllers::admin;",
            &["crate::controllers::admin"],
        ),
        (
            "tasks/probe.rs",
            "fn f() -> R {\n    crate::controllers::error::loco_error_response(e)\n}",
            &["crate::controllers::error::loco_error_response"],
        ),
        (
            "workers/probe.rs",
            "use crate::{models::users, controllers::admin::session};",
            &["crate::controllers::admin::session"],
        ),
        (
            "dtos/admin/probe.rs",
            "use crate::{\n    controllers::{admin, v1},\n    models,\n};",
            &["crate::controllers::admin", "crate::controllers::v1"],
        ),
        (
            "models/users.rs",
            "use super::super::controllers::metrics;",
            &["super::super::controllers::metrics"],
        ),
        (
            "tasks/mod.rs",
            "pub use super::controllers::metrics::Metrics;",
            &["super::controllers::metrics::Metrics"],
        ),
        (
            "tasks/import_mysql/mod.rs",
            "use super::super::{models, controllers};",
            &["super::super::controllers"],
        ),
        (
            "models/users.rs",
            "use crate::controllers::*;\nuse crate::{controllers as web};",
            &["crate::controllers::*", "crate::controllers"],
        ),
        (
            "models/mod.rs",
            "type A = <crate::controllers::Answer as Trait>::Output;",
            &["crate::controllers::Answer"],
        ),
        (
            "tasks/mod.rs",
            "use crate::models;\nfn f() { super::controllers::x(); models::y(); }",
            &["super::controllers::x"],
        ),
        // After a glob of the crate root, a bare `controllers::` path names
        // the crate's own, in code and in a `use`.
        (
            "tasks/probe.rs",
            "use crate::*;\nfn f() { controllers::metrics::x(); }",
            &["controllers::metrics::x"],
        ),
        (
            "tasks/mod.rs",
            "use super::*;\nuse controllers::metrics;",
            &["controllers::metrics"],
        ),
        (
            "workers/probe.rs",
            "use super::super::*;\ntype A = Vec<controllers::Answer>;",
            &["controllers::Answer"],
        ),
        (
            "initializers/probe.rs",
            "use crate::controllers::metrics;",
            &["crate::controllers::metrics"],
        ),
    ];
    for (file, source, expected) in cases {
        assert_eq!(scan(file, source), *expected, "{file}: {source}");
    }
}

#[test]
fn layer_scanner_passes_what_names_no_controller() {
    let cases: &[(&str, &str)] = &[
        // Comments, doc comments and strings are no paths.
        (
            "models/users.rs",
            "// crate::controllers::admin\n/// See `crate::controllers::admin`.\n\
             /* crate::controllers */\nconst A: &str = \"crate::controllers::admin\";",
        ),
        (
            "tasks/probe.rs",
            "pub(crate) fn f(&self) { self.controllers.len(); }",
        ),
        (
            "models/users.rs",
            "use crate::{models::users, domain::authz};",
        ),
        // A module of its own that only shares the name.
        (
            "models/mod.rs",
            "mod controllers;\nuse self::controllers::X;",
        ),
        ("tasks/probe.rs", "use super::controllers::X;"),
        (
            "workers/probe.rs",
            "pub(super) fn f() -> crate::models::users::Model {}",
        ),
        // Without a glob of the crate root, a bare `controllers::` is a
        // module of the file's own.
        ("tasks/probe.rs", "fn f() { controllers::x(); }"),
        // A glob of a module below the root brings no `controllers` in.
        (
            "tasks/probe.rs",
            "use super::*;\nfn f() { controllers::x(); }",
        ),
        // A glob of the crate root that is followed by no bare path into
        // the controllers, such as a test module's `use super::*;` in a
        // layer's `mod.rs`, which the scan reads as the root's.
        (
            "models/mod.rs",
            "#[cfg(test)]\nmod tests {\n    use super::*;\n    fn f() { users::x(); }\n}",
        ),
        // After such a glob, a field or a method of that name is no path.
        (
            "tasks/mod.rs",
            "use super::*;\nfn f(a: A) { a.controllers.len(); a.controllers::<B>(); }",
        ),
    ];
    for (file, source) in cases {
        assert_eq!(scan(file, source), Vec::<String>::new(), "{file}: {source}");
    }
}
