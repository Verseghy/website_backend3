//! The lint behind ADR 0019 §4: every write of a post or a page has a
//! decision about the sitemap.
//!
//! A write that changes what the sitemap says queues the job that writes it
//! (`backend3::workers::generate_sitemap::commit_then_enqueue`). The models,
//! where the writes are, cannot queue a job (ADR 0008), so each caller does,
//! and a new one could forget it without a test that fails: the file would
//! only be out of date until the daily task. So [`WRITE_PATHS`] lists every
//! function that writes one of the two tables or calls a model function that
//! does, each with its decision, and this lint fails for a function that is
//! missing there, for one that does not do what the list says, and for an
//! entry that no function has any more.
//!
//! What counts as a write ([`write_paths`]):
//!
//! - a statement on the entity, by its path or by its name in
//!   `_entities::prelude` (`posts::Entity::update_many`,
//!   `Posts::update_many`), or SQL text that inserts into, updates, deletes
//!   from or truncates `posts` or `pages`;
//! - a step of `models::trash` with one of the two as its type argument
//!   (`trash::restore::<posts::Entity>(`);
//! - a row's own write (`row.update(db)`, one argument), in a function that
//!   names a row or an entity of the two (`posts::Model`), or that makes an
//!   active model (`into_active_model`) in a file that names one of the two
//!   models;
//! - in the two models' own files, also `Entity::update_many` and every
//!   `.insert(` and step of `super::trash`;
//! - in `src/models/`, a call of a function of the same file that writes. Only
//!   the functions that other files can reach are listed there;
//! - outside `src/models/`, a call by name of a model function that the list
//!   gives to its callers ([`Decision::Callers`]), in a file that names that
//!   model, and an active model of the two (`posts::ActiveModel`), which the
//!   import's writer stores.
//!
//! The `#[cfg(test)]` items are skipped. Limits: a text check, like the rest
//! of `tests/architecture.rs`. It does not see
//!
//! - an entity or a row type under another name: one that a `use` renames
//!   (`posts::Entity as Post`) or brings in without its module
//!   (`use ...::posts::Entity`), or a type alias;
//! - a write through a generic function or a macro that names neither entity,
//!   such as a trash step whose type argument the compiler infers, or SQL that
//!   the program puts together;
//! - whether a caller hands over the right rows;
//!   `tests/requests/admin_sitemap.rs` takes every step.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
};

use super::{
    admin_mounts::{Piece, matching, pieces, test_items},
    rust_files, src_dir, strip, tokenize, use_leaves,
};

/// What a write path does about the sitemap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    /// A model function, which cannot queue: each function that calls it has
    /// a decision of its own on the list.
    Callers,
    /// It commits with `generate_sitemap::commit_then_enqueue`, and with
    /// nothing else.
    Queues,
    /// It is one of many writes of a run, and this function of the same file
    /// queues once at the end.
    QueuesIn(&'static str),
    /// It never changes what the sitemap says; why.
    Never(&'static str),
}

/// Every function that writes a post or a page, by its file below `src/`.
const WRITE_PATHS: &[(&str, &str, Decision)] = &[
    ("models/posts.rs", "create", Decision::Callers),
    ("models/posts.rs", "edit", Decision::Callers),
    ("models/posts.rs", "set_index_image", Decision::Callers),
    ("models/posts.rs", "add_gallery_image", Decision::Callers),
    (
        "models/posts.rs",
        "regenerate_preview_token",
        Decision::Callers,
    ),
    ("models/posts.rs", "move_to_trash", Decision::Callers),
    ("models/posts.rs", "restore", Decision::Callers),
    ("models/posts.rs", "purge", Decision::Callers),
    ("models/posts.rs", "seed_posts", Decision::Never(SEED)),
    ("models/pages.rs", "create", Decision::Callers),
    ("models/pages.rs", "create_copy", Decision::Callers),
    ("models/pages.rs", "edit", Decision::Callers),
    ("models/pages.rs", "move_to_trash", Decision::Callers),
    ("models/pages.rs", "restore", Decision::Callers),
    ("models/pages.rs", "purge", Decision::Callers),
    ("models/pages.rs", "seed_pages", Decision::Never(SEED)),
    (
        "models/content.rs",
        "refresh_post_search_text",
        Decision::Never(SAME_LASTMOD),
    ),
    (
        "models/content.rs",
        "rebuild_post_search_text",
        Decision::Never(SAME_LASTMOD),
    ),
    (
        "models/content_normalize.rs",
        "retag",
        Decision::Never(SAME_LASTMOD),
    ),
    ("models/content_normalize.rs", "rewrite", Decision::Callers),
    ("controllers/admin/posts.rs", "save_new", Decision::Queues),
    ("controllers/admin/posts.rs", "save_image", Decision::Queues),
    ("controllers/admin/posts.rs", "update", Decision::Queues),
    (
        "controllers/admin/posts.rs",
        "delete_post",
        Decision::Queues,
    ),
    (
        "controllers/admin/posts.rs",
        "restore_post",
        Decision::Queues,
    ),
    (
        "controllers/admin/posts.rs",
        "purge_post",
        Decision::Never(TRASHED),
    ),
    (
        "controllers/admin/post_links.rs",
        "regenerate_preview_token",
        Decision::Never("only a draft gets a new preview token, and its `updated_at` stays"),
    ),
    ("controllers/admin/pages.rs", "create", Decision::Queues),
    ("controllers/admin/pages.rs", "update", Decision::Queues),
    ("controllers/admin/pages.rs", "clone_page", Decision::Queues),
    (
        "controllers/admin/pages.rs",
        "delete_page",
        Decision::Queues,
    ),
    (
        "controllers/admin/pages.rs",
        "restore_page",
        Decision::Queues,
    ),
    (
        "controllers/admin/pages.rs",
        "purge_page",
        Decision::Never(TRASHED),
    ),
    (
        "tasks/content_normalize.rs",
        "rewrite_row",
        Decision::QueuesIn("run"),
    ),
    (
        "tasks/import_mysql/posts.rs",
        "columns_without_body",
        Decision::Never(IMPORT),
    ),
    (
        "tasks/import_mysql/pages.rs",
        "import",
        Decision::Never(IMPORT),
    ),
    (
        "tasks/staging_seed.rs",
        "write_pages",
        Decision::Never(SEED),
    ),
    ("tasks/staging_seed.rs", "write_post", Decision::Never(SEED)),
];

/// Why the seeds queue nothing.
const SEED: &str = "invented content for an empty database: the daily task lists it where a \
                    sitemap may be written without an import (ADR 0136)";

/// Why a write that keeps the row's `updated_at` queues nothing.
const SAME_LASTMOD: &str = "it leaves `updated_at`, the address and the visibility as they are";

/// Why a purge queues nothing.
const TRASHED: &str = "a record in the trash is not listed, so its purge takes nothing away";

/// Why the import queues nothing.
const IMPORT: &str = "the first job after the import writes the sitemap (ADR 0136)";

/// The two tables, which are also the names of their entities' modules.
const TABLES: [&str; 2] = ["posts", "pages"];

/// The two entities' names in `src/models/_entities/prelude.rs`.
const PRELUDE_NAMES: [&str; 2] = ["Posts", "Pages"];

/// The types of an entity's module that say that a function has a row of its
/// table in hand, or can read one.
const ROW_TYPES: [&str; 3] = ["Entity", "Model", "ActiveModel"];

/// The functions of an entity that begin a write.
const ENTITY_WRITES: [&str; 7] = [
    "insert",
    "insert_many",
    "update",
    "update_many",
    "delete",
    "delete_many",
    "delete_by_id",
];

/// The methods of an active model that write its row, called with a
/// connection.
const ROW_WRITES: [&str; 4] = ["insert", "update", "save", "delete"];

/// The steps of `src/models/trash.rs`, each called with the entity as its type
/// argument.
const TRASH_STEPS: [&str; 5] = [
    "move_to_trash",
    "move_to_trash_with",
    "restore",
    "restore_with",
    "purge",
];

/// How a statement of SQL text begins that writes the table that follows.
const SQL_WRITES: [&str; 5] = [
    "insert into",
    "update",
    "delete from",
    "truncate",
    "merge into",
];

/// The commits that queue the job.
const TRIGGERS: [&str; 2] = ["commit_then_enqueue", "enqueue_after_commit"];

/// One function of a file.
#[derive(Debug, Clone)]
struct Function {
    /// Its name.
    name: String,
    /// Whether another file can reach it: `pub`, or `pub(...)`.
    reachable: bool,
    /// The pieces of its signature, from its `fn` to its body.
    signature: Range<usize>,
    /// The pieces of its body.
    body: Range<usize>,
}

/// The functions of `pieces` that have a body, outside the `#[cfg(test)]`
/// items.
fn functions(pieces: &[Piece]) -> Vec<Function> {
    let skipped = test_items(pieces);
    let word = |index: usize| match pieces.get(index) {
        Some(Piece::Word(word)) => Some(word.as_str()),
        _ => None,
    };
    let mut found = Vec::new();
    for index in 0..pieces.len() {
        if word(index) != Some("fn") || skipped.iter().any(|range| range.contains(&index)) {
            continue;
        }
        let Some(name) = word(index + 1) else {
            continue;
        };
        // The body opens at the first `{` outside the brackets of the
        // signature; a `;` there ends a declaration without one.
        let mut cursor = index + 2;
        let open = loop {
            match pieces.get(cursor) {
                Some(Piece::Punct('(' | '[')) => cursor = matching(pieces, cursor) + 1,
                Some(Piece::Punct('{')) => break Some(cursor),
                Some(Piece::Punct(';')) | None => break None,
                Some(_) => cursor += 1,
            }
        };
        let Some(open) = open else {
            continue;
        };
        let mut before = index;
        while before > 0 && matches!(word(before - 1), Some("async" | "const" | "unsafe")) {
            before -= 1;
        }
        let reachable = match before.checked_sub(1).and_then(|last| pieces.get(last)) {
            Some(Piece::Word(word)) => word == "pub",
            Some(Piece::Punct(')')) => {
                let opening = (0..before - 1)
                    .rev()
                    .find(|&at| pieces[at] == Piece::Punct('('));
                opening.is_some_and(|at| at > 0 && word(at - 1) == Some("pub"))
            }
            _ => false,
        };
        found.push(Function {
            name: name.to_owned(),
            reachable,
            signature: index..open,
            body: open..matching(pieces, open),
        });
    }
    found
}

/// Whether the pieces from `index` on are the path `segments`, with `::`
/// between each two.
fn is_path(pieces: &[Piece], index: usize, segments: &[&str]) -> bool {
    segments.iter().enumerate().all(|(number, segment)| {
        let at = index + 2 * number;
        matches!(pieces.get(at), Some(Piece::Word(word)) if word == segment)
            && (number == 0 || pieces.get(at - 1) == Some(&Piece::PathSep))
    })
}

/// Whether the SQL text `sql` holds a statement that writes one of the two
/// tables.
fn writes_in_sql(sql: &str) -> bool {
    let text = sql.to_lowercase();
    let words: Vec<&str> = text
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| !word.is_empty() && !matches!(*word, "only" | "table" | "public"))
        .collect();
    SQL_WRITES.iter().any(|start| {
        let start: Vec<&str> = start.split(' ').collect();
        words.windows(start.len() + 1).any(|window| {
            window[..start.len()] == start[..] && TABLES.contains(&window[start.len()])
        })
    })
}

/// The index after the entity of one of the two tables that starts at
/// `pieces[index]`, `posts::Entity` or `Posts`, or `None` when none does.
fn after_entity(pieces: &[Piece], index: usize) -> Option<usize> {
    if TABLES
        .iter()
        .any(|table| is_path(pieces, index, &[table, "Entity"]))
    {
        return Some(index + 3);
    }
    PRELUDE_NAMES
        .iter()
        .any(|name| is_path(pieces, index, &[name]))
        .then_some(index + 1)
}

/// Whether a statement on one of the two entities that begins a write starts
/// at `pieces[index]`: `posts::Entity::update_many`, `Pages::insert`.
fn is_entity_write(pieces: &[Piece], index: usize) -> bool {
    after_entity(pieces, index).is_some_and(|after| {
        pieces.get(after) == Some(&Piece::PathSep)
            && ENTITY_WRITES
                .iter()
                .any(|write| is_path(pieces, after + 1, &[write]))
    })
}

/// Whether the call of a trash step with one of the two entities among its
/// type arguments starts at `pieces[index]`: `restore::<posts::Entity>(`.
fn is_trash_step_of_an_entity(pieces: &[Piece], index: usize) -> bool {
    let is_step = TRASH_STEPS
        .iter()
        .any(|step| is_path(pieces, index, &[step]));
    is_step
        && pieces.get(index + 1) == Some(&Piece::PathSep)
        && pieces.get(index + 2) == Some(&Piece::Punct('<'))
        && (index + 3..pieces.len())
            .take_while(|&at| pieces[at] != Piece::Punct('('))
            .any(|at| after_entity(pieces, at).is_some())
}

/// Whether an active model's write of its row starts at `pieces[index]`: a
/// `.insert(`, `.update(`, `.save(` or `.delete(` with one argument, the
/// connection. A map's `.insert(key, value)` has two.
fn is_row_write(pieces: &[Piece], index: usize) -> bool {
    if pieces.get(index) != Some(&Piece::Punct('.'))
        || !ROW_WRITES
            .iter()
            .any(|write| is_path(pieces, index + 1, &[write]))
        || pieces.get(index + 2) != Some(&Piece::Punct('('))
    {
        return false;
    }
    let close = matching(pieces, index + 2);
    let mut at = index + 3;
    let mut arguments = usize::from(at < close);
    while at < close {
        match &pieces[at] {
            Piece::Punct('(' | '[' | '{') => at = matching(pieces, at),
            // A comma that the last argument ends with begins no other.
            Piece::Punct(',') if at + 1 < close => arguments += 1,
            _ => {}
        }
        at += 1;
    }
    arguments == 1
}

/// Whether `pieces` name a row or an entity of one of the two tables
/// (`posts::Model`, `Pages`).
fn names_a_row(pieces: &[Piece]) -> bool {
    (0..pieces.len()).any(|index| {
        after_entity(pieces, index).is_some()
            || TABLES.iter().any(|table| {
                ROW_TYPES
                    .iter()
                    .any(|row_type| is_path(pieces, index, &[table, row_type]))
            })
    })
}

/// Whether `function` writes one of the two tables itself (module
/// documentation).
///
/// - `relative`: its file, below `src/`.
/// - `pieces`: the pieces of the file.
/// - `file_names_a_model`: whether the file names one of the two models.
fn writes_directly(
    relative: &str,
    pieces: &[Piece],
    function: &Function,
    file_names_a_model: bool,
) -> bool {
    let body = &pieces[function.body.clone()];
    let own_file = TABLES.map(|table| format!("models/{table}.rs"));
    let own_file = own_file.iter().any(|file| file == relative);
    let outside_models = !relative.starts_with("models/");
    let has_a_row = names_a_row(&pieces[function.signature.clone()])
        || names_a_row(body)
        || (file_names_a_model && calls(body, &BTreeSet::from(["into_active_model"])));
    (0..body.len()).any(|index| {
        if let Piece::Literal(text) = &body[index] {
            return writes_in_sql(text);
        }
        is_entity_write(body, index)
            || is_trash_step_of_an_entity(body, index)
            || (has_a_row && is_row_write(body, index))
            || (outside_models
                && TABLES
                    .iter()
                    .any(|table| is_path(body, index, &[table, "ActiveModel"])))
            || (own_file && writes_its_own_table(body, index))
    })
}

/// Whether a write in one of the two models' own files, which name their
/// entity `Entity` and their row `Self`, starts at `body[index]`.
fn writes_its_own_table(body: &[Piece], index: usize) -> bool {
    let row_write = body[index] == Piece::Punct('.')
        && ROW_WRITES
            .iter()
            .any(|write| is_path(body, index + 1, &[write]))
        && body.get(index + 2) == Some(&Piece::Punct('('));
    row_write
        || ENTITY_WRITES
            .iter()
            .any(|write| is_path(body, index, &["Entity", write]))
        || TRASH_STEPS
            .iter()
            .any(|step| is_path(body, index, &["trash", step]))
}

/// Whether `body` calls a function or a method with one of `names`.
fn calls(body: &[Piece], names: &BTreeSet<&str>) -> bool {
    body.windows(2).any(|pair| {
        matches!(&pair[0], Piece::Word(name) if names.contains(name.as_str()))
            && pair[1] == Piece::Punct('(')
    })
}

/// Whether `body` calls the function `name` of the model `module`: by a path
/// that names the module or none (`posts::Model::create(`), as a method
/// (`.edit(`), whose receiver a text check cannot see, or by its bare name.
fn calls_model(body: &[Piece], module: &str, name: &str) -> bool {
    (0..body.len()).any(|index| {
        if !is_path(body, index, &[name]) || body.get(index + 1) != Some(&Piece::Punct('(')) {
            return false;
        }
        let mut segments = Vec::new();
        let mut at = index;
        while let Some([Piece::Word(segment), Piece::PathSep]) =
            at.checked_sub(2).map(|start| &body[start..at])
        {
            segments.push(segment.as_str());
            at -= 2;
        }
        segments.retain(|segment| !matches!(*segment, "Model" | "ActiveModel"));
        segments.first().is_none_or(|nearest| *nearest == module)
    })
}

/// The modules of `crate::models` that `source` names, in a `use` or in a
/// path, also through `_entities` (`models::_entities::posts`).
///
/// - `relative`: the file, below `src/`; in `src/models/`, `super::posts`
///   names the model too, while elsewhere it is another module.
fn named_models(relative: &str, source: &str, pieces: &[Piece]) -> BTreeSet<String> {
    let in_models = relative.starts_with("models/");
    let is_root = |segment: &str| segment == "models" || (in_models && segment == "super");
    let module = |segments: &[String]| {
        let root = segments.iter().rposition(|segment| is_root(segment))?;
        let mut below = segments[root + 1..].iter();
        below.find(|segment| *segment != "_entities").cloned()
    };
    let in_uses = use_leaves(&tokenize(&strip(source)))
        .into_iter()
        .filter_map(|leaf| module(&leaf.path));
    let in_paths = (0..pieces.len()).filter_map(|index| {
        if !matches!(&pieces[index], Piece::Word(first) if is_root(first)) {
            return None;
        }
        let mut segments = Vec::new();
        let mut at = index;
        while let Some(Piece::Word(segment)) = pieces.get(at) {
            segments.push(segment.clone());
            if pieces.get(at + 1) != Some(&Piece::PathSep) {
                break;
            }
            at += 2;
        }
        module(&segments)
    });
    in_uses.chain(in_paths).collect()
}

/// The functions of one file that write a post or a page, each with its body
/// (module documentation, "What counts as a write").
///
/// - `relative`: the file, below `src/`, with `/` between its folders.
/// - `source`: its text.
fn write_paths(relative: &str, source: &str) -> BTreeMap<String, Vec<Piece>> {
    let (pieces, _): (Vec<Piece>, Vec<usize>) = pieces(source).into_iter().unzip();
    let functions = functions(&pieces);
    let in_models = relative.starts_with("models/");
    let named = named_models(relative, source, &pieces);
    let names_a_model = TABLES.iter().any(|table| named.contains(*table));
    // The writers of the models that this file names, by their module.
    let given_to_callers: Vec<(&str, &str)> = WRITE_PATHS
        .iter()
        .filter(|(_, _, decision)| !in_models && *decision == Decision::Callers)
        .filter_map(|&(file, function, _)| {
            let module = file.strip_prefix("models/")?.strip_suffix(".rs")?;
            named.contains(module).then_some((module, function))
        })
        .collect();

    let mut writers: BTreeSet<&str> = functions
        .iter()
        .filter(|function| {
            let body = &pieces[function.body.clone()];
            writes_directly(relative, &pieces, function, names_a_model)
                || given_to_callers
                    .iter()
                    .any(|(module, name)| calls_model(body, module, name))
        })
        .map(|function| function.name.as_str())
        .collect();
    // In a model's file, also the functions that call one of these, until no
    // more are found.
    loop {
        let more: Vec<&str> = functions
            .iter()
            .filter(|function| {
                in_models
                    && !writers.contains(function.name.as_str())
                    && calls(&pieces[function.body.clone()], &writers)
            })
            .map(|function| function.name.as_str())
            .collect();
        if more.is_empty() {
            break;
        }
        writers.extend(more);
    }
    functions
        .iter()
        .filter(|function| writers.contains(function.name.as_str()))
        .filter(|function| !in_models || function.reachable)
        .map(|function| {
            (
                function.name.clone(),
                pieces[function.body.clone()].to_vec(),
            )
        })
        .collect()
}

/// Whether `body` queues the sitemap's job after its commit.
fn queues(body: &[Piece]) -> bool {
    let qualified =
        |trigger| (0..body.len()).any(|index| is_path(body, index, &["generate_sitemap", trigger]));
    // `workers::delete_owned_files` has a `commit_then_enqueue` too, so that
    // name counts only with its module.
    TRIGGERS.iter().any(|trigger| qualified(trigger))
        || calls(body, &BTreeSet::from(["enqueue_after_commit"]))
}

/// What is wrong with one file: its functions against [`WRITE_PATHS`].
fn problems(relative: &str, source: &str) -> Vec<String> {
    let found = write_paths(relative, source);
    let listed: BTreeMap<&str, Decision> = WRITE_PATHS
        .iter()
        .filter(|(file, _, _)| *file == relative)
        .map(|&(_, function, decision)| (function, decision))
        .collect();
    let mut problems = Vec::new();
    for (function, body) in &found {
        let problem = match listed.get(function.as_str()) {
            None => "writes a post or a page, and has no decision about the sitemap",
            Some(Decision::Queues) if !queues(body) => {
                "is listed as one that queues, and does not commit with \
                 `generate_sitemap::commit_then_enqueue`"
            }
            Some(Decision::Queues) if calls(body, &BTreeSet::from(["commit"])) => {
                "commits past `generate_sitemap::commit_then_enqueue` as well"
            }
            Some(Decision::Never(_)) if queues(body) => "is listed as one that never queues",
            Some(_) => continue,
        };
        problems.push(format!("src/{relative}: `{function}` {problem}"));
    }
    for (function, decision) in listed {
        if !found.contains_key(function) {
            problems.push(format!(
                "src/{relative}: `{function}` is on the list and writes no post and no page"
            ));
        }
        if let Decision::QueuesIn(other) = decision {
            let (pieces, _): (Vec<Piece>, Vec<usize>) = pieces(source).into_iter().unzip();
            let at_the_end = functions(&pieces)
                .iter()
                .any(|function| function.name == other && queues(&pieces[function.body.clone()]));
            if !at_the_end {
                problems.push(format!(
                    "src/{relative}: `{other}` does not queue for `{function}`, as the list says"
                ));
            }
        }
    }
    problems
}

#[test]
fn every_write_of_a_post_or_a_page_has_a_decision_about_the_sitemap() {
    let src = src_dir();
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut report = Vec::new();
    let mut read = BTreeSet::new();
    for file in files {
        let relative = file.strip_prefix(&src).expect("a file of src/");
        let relative = relative.to_str().expect("a UTF-8 path").to_owned();
        // The generated entities hold no statement and no function.
        if relative.starts_with("models/_entities/") {
            continue;
        }
        let source =
            fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        report.extend(problems(&relative, &source));
        read.insert(relative);
    }
    for (file, function, _) in WRITE_PATHS {
        if !read.contains(*file) {
            report.push(format!("src/{file}, of `{function}`, is not there"));
        }
    }
    assert!(
        report.is_empty(),
        "the sitemap lists the published posts and the visible pages with their `updated_at`, so \
         a write that changes one of them has to queue its job (ADR 0019 §4). Commit with \
         `generate_sitemap::commit_then_enqueue(ctx, txn, effect)`, with \
         `SitemapEffect::of_post` or `of_page` of the row before and after the write, and put the \
         function on `WRITE_PATHS` in tests/architecture/sitemap_writes.rs, or say there why it \
         never changes the file:\n{}",
        report.join("\n")
    );
}

/// The names of the write paths that the scan finds in `source`.
fn names(relative: &str, source: &str) -> Vec<String> {
    write_paths(relative, source).into_keys().collect()
}

#[test]
fn the_scan_finds_each_spelling_of_a_write() {
    let elsewhere = "models/labels.rs";
    for source in [
        "pub async fn f(db: &Db) { posts::Entity::update_many().exec(db).await }",
        "pub async fn f(db: &Db) { super::pages::Entity::delete_by_id(7).exec(db).await }",
        "pub(super) fn f() { run(\"UPDATE posts SET title = $1\") }",
        "pub(crate) async fn f() { run(r#\"INSERT\n  INTO public.pages (slug)\"#) }",
        "pub fn f() { run(\"WITH gone AS (DELETE FROM ONLY posts) SELECT 1\") }",
        "pub fn f() { run(\"TRUNCATE TABLE pages\") }",
        "async fn inner() { posts::Entity::insert(row) } pub async fn f() { inner().await }",
        "pub fn f<const N: usize>(rows: [u8; 4]) -> [u8; 4] { pages::Entity::insert_many(rows) }",
    ] {
        assert_eq!(names(elsewhere, source), ["f"], "{source}");
    }
    for source in [
        "pub fn f(db: &Db) { posts::Entity::find().all(db) }",
        "pub fn f() { run(\"UPDATE post_labels SET post_id = 1\") }",
        "pub fn f() { run(\"SELECT updated_at FROM posts\") }",
        "pub fn f() { run(\"SELECT id FROM posts FOR UPDATE\") }",
        "// posts::Entity::insert(row)\npub fn f() {}",
        "pub fn f() { rows.insert(1); Entity::update_many() }",
        "trait T { fn f(&self); }",
        "#[cfg(test)]\nmod tests { pub fn f() { posts::Entity::insert(row) } }",
        // Private and called by nobody that another file could reach.
        "fn f() { posts::Entity::insert(row) }",
    ] {
        assert_eq!(names(elsewhere, source), [""; 0], "{source}");
    }
    for source in [
        "pub fn f(db: &Db) { Entity::update_many().exec(db) }",
        "pub fn f(self, db: &Db) { self.insert(db) }",
        "pub fn f(self) { trash::purge::<Entity>(self) }",
    ] {
        assert_eq!(names("models/posts.rs", source), ["f"], "{source}");
    }
}

/// The ways of Sea-ORM and of `models::trash` to write a row without SQL text
/// or a function of the two models, in a model's file and in another.
#[test]
fn the_scan_finds_a_write_past_the_two_models() {
    for relative in ["models/labels.rs", "tasks/x.rs"] {
        for source in [
            "pub async fn f() { trash::restore::<posts::Entity>(&txn, a, r, None).await }",
            "pub async fn f() { purge::<super::pages::Entity>(&txn, a, r, None).await }",
            "pub async fn f() { trash::move_to_trash::<Pages>(&txn, a, r, None).await }",
            "pub async fn f(db: &Db) { Posts::update_many().exec(db).await }",
            "pub async fn f(db: &Db) { prelude::Pages::delete_by_id(id).exec(db).await }",
            "pub async fn f(row: posts::ActiveModel) { row.update(db).await }",
            "pub async fn f(row: pages::Model) { row.into_active_model().delete(&txn).await }",
            "pub async fn f(db: &Db) { let row = Posts::find_by_id(id).one(db).await?;\n\
             let mut row = row.into_active_model(); row.published = Set(true);\n\
             row.save(&ctx.db).await }",
            // The row's type is only in the file's `use`.
            "use crate::models::_entities::posts;\n\
             pub async fn f() { find(id).await?.into_active_model().update(\n&txn,\n).await }",
            "use crate::models::pages::{self, PageRow};\n\
             pub async fn f(row: PageRow) { row.into_active_model().insert(&txn).await }",
        ] {
            assert_eq!(names(relative, source), ["f"], "{relative}: {source}");
        }
        for source in [
            "pub async fn f() { trash::restore::<labels::Entity>(&txn, a, r, None).await }",
            "pub async fn f<E: Trashable>() { trash::purge::<E>(&txn, a, r, None).await }",
            "pub async fn f(db: &Db) { Posts::find().all(db).await }",
            "pub async fn f(row: labels::ActiveModel) { row.update(db).await }",
            "pub fn f(row: posts::Model) { seen.insert(row.id, row.title); all.insert() }",
            "use crate::models::labels;\n\
             pub async fn f() { row.into_active_model().update(&txn).await }",
        ] {
            assert_eq!(names(relative, source), [""; 0], "{relative}: {source}");
        }
    }
    // Beside the models, `super::posts` is the model; elsewhere it is not.
    let source = "use super::{posts, trash};\n\
                  pub async fn f() { row.into_active_model().update(&txn).await }";
    assert_eq!(names("models/labels.rs", source), ["f"]);
    assert_eq!(names("controllers/admin/x.rs", source), [""; 0]);
}

#[test]
fn the_scan_finds_a_caller_by_the_model_that_its_file_names() {
    let caller = "controllers/admin/x.rs";
    let edits = "async fn f(row: Row) { row.into_active_model().edit(&txn).await }";
    for (uses, found) in [
        ("use crate::models::posts;", true),
        (
            "use crate::{models::{labels, pages::{self, PageRow}}};",
            true,
        ),
        ("use crate::models::labels;", false),
        ("use super::pages::READ;", false),
    ] {
        let source = format!("{uses}\n{edits}");
        assert_eq!(!names(caller, &source).is_empty(), found, "{uses}");
    }
    for source in [
        "fn f() { crate::models::pages::Model::create(&txn) }",
        "fn f() { posts::ActiveModel { id: Set(1), ..row } }",
    ] {
        assert_eq!(names(caller, source), ["f"], "{source}");
    }
    // A definition is no call, and a function the list says `Never` of is
    // decided there.
    let source =
        "use crate::models::posts;\nfn edit() {}\nfn f() { posts::Model::seed_posts(&db) }";
    assert_eq!(names(caller, source), [""; 0]);
    // Another model's function of the same name, in a file that names both.
    let source = "use crate::models::{authors, posts};\n\
                  fn f() { authors::Model::create(&txn) }\nfn g() { posts::Model::create(&txn) }";
    assert_eq!(names(caller, source), ["g"]);
}

/// The lint reports each way in which a file can leave the list.
#[test]
fn a_file_that_leaves_the_list_is_reported() {
    let pages = "controllers/admin/pages.rs";
    let source = |update: &str, more: &str| {
        let queueing = ["create", "clone_page", "delete_page", "restore_page"].map(|name| {
            format!(
                "async fn {name}() {{ row.edit(&txn); \
                 generate_sitemap::commit_then_enqueue(ctx, txn, effect).await }}"
            )
        });
        format!(
            "use crate::models::pages;\n{}\nasync fn purge_page() {{ row.purge(&txn); \
             txn.commit().await }}\nasync fn update() {{ {update} }}\n{more}",
            queueing.join("\n")
        )
    };
    let good = "row.edit(&txn); generate_sitemap::commit_then_enqueue(&ctx, txn, effect).await";
    assert_eq!(problems(pages, &source(good, "")), [""; 0]);
    for (update, more, problem) in [
        (
            "row.edit(&txn); txn.commit().await",
            "",
            "does not commit with",
        ),
        // The other worker's helper of that name.
        (
            "row.edit(&txn); commit_then_enqueue(&ctx, txn, &files).await",
            "",
            "does not commit with",
        ),
        (
            "row.edit(&txn); if quick { txn.commit().await } else { \
             generate_sitemap::commit_then_enqueue(&ctx, txn, effect).await }",
            "",
            "commits past",
        ),
        ("txn.commit().await", "", "writes no post and no page"),
        (
            good,
            "async fn rename() { row.edit(&txn) }",
            "`rename` writes a post or a page",
        ),
    ] {
        let found = problems(pages, &source(update, more));
        assert_eq!(found.len(), 1, "{update}: {found:?}");
        assert!(found[0].contains(problem), "{update}: {found:?}");
    }
    let run = "tasks/content_normalize.rs";
    let source = |run: &str| {
        format!(
            "use crate::models::content_normalize::rewrite;\n\
             async fn rewrite_row() {{ rewrite(db).await }}\nasync fn run() {{ {run} }}"
        )
    };
    assert_eq!(
        problems(run, &source("enqueue_after_commit(ctx).await")),
        [""; 0]
    );
    let found = problems(run, &source("Ok(())"));
    assert!(
        found.len() == 1 && found[0].contains("does not queue"),
        "{found:?}"
    );
}

/// Each entry of the list has a function of its own.
#[test]
fn no_function_is_listed_twice() {
    let listed: BTreeSet<(&str, &str)> = WRITE_PATHS
        .iter()
        .map(|&(file, function, _)| (file, function))
        .collect();
    assert_eq!(listed.len(), WRITE_PATHS.len());
}
