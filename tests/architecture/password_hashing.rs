//! Passwords are hashed off the request threads, a few at a time, and with
//! the hasher of the permits (`src/models/password_hashing.rs`):
//!
//! - In `src/`, async code calls the functions that hash only inside the
//!   parentheses of a `.run_with(...)`, the call of
//!   `PasswordHashing::run_with`, which gives the work a hasher.
//! - Everything that hashes there hashes with the hasher that it was given.
//!   The tests that every failed check of a password costs the same count the
//!   hashes of the hasher that they give (`tests/support/hashing_cost.rs`),
//!   so a hash made past it would be one that they do not see. A function that
//!   hashes therefore takes a hasher, and the application's own is named only
//!   where the permits get it and in the functions of `users.rs` that take
//!   none ([`WITHOUT_A_HASHER`]). Those are for the tests, which make and
//!   check a hash with them: nothing else in `src/` calls them.
//!
//! The functions are those of `src/models/users.rs` ([`HASHING_FUNCTIONS`]),
//! the methods of a hasher ([`HASHER_METHODS`]) and the bcrypt and argon2
//! crates with `loco_rs::hash`, which only the application's hasher calls.
//! The blocking functions of `users.rs` may call one another: they are the
//! code that `run_with` is given. Each of them that hashes must be in the list
//! itself, so a new helper there fails this check until it is added and takes
//! a hasher, and then its own callers are checked too. Every other file calls
//! them inside a `.run_with(...)`, in blocking functions too, because a
//! blocking helper elsewhere would hide the call from this check. Unit tests
//! in `src/` count as well; none of them hashes a password.
//!
//! A function that is passed by its name, and an import that renames one of
//! these names, count as a call. Like the other checks it reads text: it does
//! not know which type's `run_with` it sees.

use std::{fs, ops::Range, path::Path};

use super::{Token, block_from, closing, ident, rust_files, src_dir, strip, tokenize};

/// The file, relative to `src/`, that decides what is hashed.
const HASHING_FILE: &str = "models/users.rs";

/// The file, relative to `src/`, of the permits, the hasher's trait and the
/// application's hasher.
const HASHER_FILE: &str = "models/password_hashing.rs";

/// The functions that hash, of `src/models/users.rs` and `loco_rs::hash`.
/// [`hashing_report`] names a function of [`HASHING_FILE`] that is missing.
const HASHING_FUNCTIONS: &[&str] = &[
    "hash_password",
    "verify_password",
    "check_stored_password",
    "check_stored_password_with",
    "verify_stored_password",
    "verify_dummy_password",
    "verify_dummy_legacy_password",
    "verify_both_dummies",
    "check_sign_in",
    "check_current_password",
    "check_own_password",
    "find_open_recovery_code",
    "check_password_for_new_codes",
    "check_password_and_recovery_code",
];

/// Those of [`HASHING_FUNCTIONS`] that take no hasher and hash with
/// [`HASHER`], for the tests. In `src/` only they call one another, so no
/// request and no task hashes with them.
const WITHOUT_A_HASHER: &[&str] = &[
    "hash_password",
    "verify_password",
    "check_stored_password",
    "verify_stored_password",
];

/// The trait of a hasher: a function that names it in its signature was
/// given one.
const HASHER_TRAIT: &str = "PasswordHasher";

/// The application's hasher.
const HASHER: &str = "Argon2idAndBcrypt";

/// The methods of [`HASHER_TRAIT`], each one hash.
const HASHER_METHODS: &[&str] = &["hash_argon2id", "verify_argon2id", "verify_bcrypt"];

/// The method of the permits that sets another hasher, for the tests.
const SET_HASHER: &str = "with_hasher";

/// The crates whose functions hash.
const HASHING_CRATES: &[&str] = &["bcrypt", "argon2"];

/// The functions of `loco_rs::hash` that hash, as `hash::<name>(...)`. Its
/// `random_string`, which makes a preview token, does not.
const LOCO_FUNCTIONS: &[&str] = &["hash_password", "verify_password"];

/// The `fn` of the innermost function whose body holds the token `index`.
fn function_around(tokens: &[Token], index: usize) -> Option<usize> {
    (0..index).rev().find(|&at| {
        ident(tokens.get(at)) == Some("fn")
            && block_from(tokens, at).is_some_and(|body| body.contains(&index))
    })
}

/// Whether the token `index` is in the arguments of a `.run_with(...)`.
fn in_run_with(tokens: &[Token], index: usize) -> bool {
    (1..index).any(|at| {
        ident(tokens.get(at)) == Some("run_with")
            && tokens[at - 1] == Token::Punct('.')
            && tokens.get(at + 1) == Some(&Token::Punct('('))
            && closing(tokens, at + 1).is_some_and(|end| (at + 1..end).contains(&index))
    })
}

/// Whether the code at the token `index` was given a hasher: it is in the
/// arguments of a `.run_with(...)`, or in a function whose signature names
/// [`HASHER_TRAIT`].
fn was_given_a_hasher(tokens: &[Token], index: usize) -> bool {
    in_run_with(tokens, index)
        || function_around(tokens, index).is_some_and(|at| {
            let body = block_from(tokens, at).expect("the function around has a body");
            (at..body.start).any(|token| ident(tokens.get(token)) == Some(HASHER_TRAIT))
        })
}

/// Whether the token `index` is in an `async` block or an `async fn`.
fn in_async(tokens: &[Token], index: usize) -> bool {
    let within = |range: Option<Range<usize>>| range.is_some_and(|range| range.contains(&index));
    (0..index).any(|at| {
        let next = ident(tokens.get(at + 1));
        let block = tokens.get(at + 1) == Some(&Token::Punct('{')) || next == Some("move");
        ident(tokens.get(at)) == Some("async")
            && (block || next == Some("fn"))
            && within(block_from(tokens, at))
    })
}

/// Whether the token `index` is in a `use` item.
fn in_import(tokens: &[Token], index: usize) -> bool {
    let item = tokens[..index].iter().rev();
    item.take_while(|&token| token != &Token::Punct(';'))
        .any(|token| ident(Some(token)) == Some("use"))
}

/// Whether [`HASHER`] may be named at the token `index`: where
/// [`HASHER_FILE`] defines it and gives it to the permits, and in
/// [`HASHING_FILE`] in the import and in the functions of
/// [`WITHOUT_A_HASHER`]. An import that renames it hides it from this check,
/// so it may not.
fn may_name_the_hasher(relative: &Path, tokens: &[Token], index: usize) -> bool {
    let function = function_around(tokens, index).and_then(|at| ident(tokens.get(at + 1)));
    if relative == Path::new(HASHER_FILE) {
        let before = index.checked_sub(1).and_then(|at| ident(tokens.get(at)));
        return matches!(before, Some("struct" | "for")) || function == Some("new");
    }
    let imported = in_import(tokens, index) && ident(tokens.get(index + 1)) != Some("as");
    relative == Path::new(HASHING_FILE)
        && (imported || function.is_some_and(|function| WITHOUT_A_HASHER.contains(&function)))
}

/// What is wrong with hashing at the token `index`, the name of a hashing
/// function, method or crate, or `None` when it may hash there:
///
/// - with a crate or `loco_rs::hash`, in the methods of the application's
///   hasher;
/// - otherwise in the arguments of a `.run_with(...)` or, in
///   [`HASHING_FILE`], in the body of a function of [`HASHING_FUNCTIONS`] and
///   in no async code, and there with the hasher that was given. Only a
///   function of [`WITHOUT_A_HASHER`] need not be given one.
///
/// - `relative`: the file, relative to `src/`.
/// - `library`: whether `name` is a crate or a function of `loco_rs::hash`.
fn problem(
    relative: &Path,
    tokens: &[Token],
    index: usize,
    name: &str,
    library: bool,
) -> Option<String> {
    let function = function_around(tokens, index).and_then(|at| ident(tokens.get(at + 1)));
    if library {
        let hasher = relative == Path::new(HASHER_FILE)
            && function.is_some_and(|function| HASHER_METHODS.contains(&function));
        return (!hasher).then(|| format!("{name} outside the application's hasher"));
    }
    if WITHOUT_A_HASHER.contains(&name) && was_given_a_hasher(tokens, index) {
        return Some(format!("{name} hashes without the hasher that was given"));
    }
    if in_run_with(tokens, index) {
        return None;
    }
    // One of the blocking functions of users.rs.
    let blocking =
        function.filter(|_| relative == Path::new(HASHING_FILE) && !in_async(tokens, index));
    match blocking {
        None => Some(name.to_owned()),
        Some(missing) if !HASHING_FUNCTIONS.contains(&missing) => {
            Some(format!("{missing} hashes and is not in HASHING_FUNCTIONS"))
        }
        Some(listed)
            if !WITHOUT_A_HASHER.contains(&listed) && !was_given_a_hasher(tokens, index) =>
        {
            Some(format!("{listed} hashes and takes no hasher"))
        }
        Some(_) => None,
    }
}

/// Every place in `source` that hashes where it may not or with a hasher
/// that it may not use, and every function of [`HASHING_FILE`] that hashes
/// without being in [`HASHING_FUNCTIONS`] or without taking a hasher.
fn hashing_report(relative: &Path, source: &str) -> Vec<String> {
    let tokens = tokenize(&strip(source));
    let mut report = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let Some(name) = ident(Some(token)) else {
            continue;
        };
        let before = |back: usize| index.checked_sub(back).and_then(|at| ident(tokens.get(at)));
        let next = tokens.get(index + 1);
        let renamed = ident(next) == Some("as");
        // The definition of a function hashes nothing, and neither does an
        // import that keeps its name. Every other mention can be a call.
        let used = before(1) != Some("fn") && (renamed || !in_import(&tokens, index));
        let of_loco = LOCO_FUNCTIONS.contains(&name)
            && before(2) == Some("hash")
            && tokens.get(index - 1) == Some(&Token::PathSep);
        let of_a_crate =
            HASHING_CRATES.contains(&name) && (renamed || next == Some(&Token::PathSep));
        let library = of_a_crate || of_loco;
        let hashes = HASHING_FUNCTIONS.contains(&name) || HASHER_METHODS.contains(&name);
        if library || (hashes && used) {
            report.extend(problem(relative, &tokens, index, name, library));
        } else if name == HASHER && !may_name_the_hasher(relative, &tokens, index) {
            report.push(format!("{HASHER} in the place of a hasher that is given"));
        } else if name == SET_HASHER && used {
            report.push(format!("{SET_HASHER} is for tests"));
        }
    }
    report
}

#[test]
fn passwords_are_hashed_only_under_a_hashing_permit() {
    let src = src_dir();
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut report = Vec::new();
    for file in files {
        let relative = file.strip_prefix(&src).expect("below src");
        let source = fs::read_to_string(&file).expect("read source");
        for name in hashing_report(relative, &source) {
            report.push(format!("src/{}: {name}", relative.display()));
        }
    }
    assert!(
        report.is_empty(),
        "hash passwords inside PasswordHashing::run_with, so that they neither hold up the \
         request threads nor run without a permit, and with the hasher that it gives, so that a \
         test can count them (src/{HASHER_FILE}); add a new blocking helper of \
         src/{HASHING_FILE}, which takes the hasher as an argument, to HASHING_FUNCTIONS in this \
         test:\n{}",
        report.join("\n")
    );
}

/// A file of `src/` that takes the permits and hashes with nothing itself.
const HANDLER: &str = "controllers/admin/users.rs";

/// Asserts that the lint reports exactly one place in each source.
///
/// - `cases`: the file, relative to `src/`, its source and the report.
fn assert_flagged(cases: &[(&str, &str, &str)]) {
    for &(file, source, expected) in cases {
        assert_eq!(
            hashing_report(Path::new(file), source),
            [expected],
            "{source}"
        );
    }
}

#[test]
fn hashing_lint_flags_hashing_outside_a_run() {
    let users = HASHING_FILE;
    let handler = HANDLER;
    assert_flagged(&[
        (
            handler,
            "async fn f() { users::hash_password(p)?; }",
            "hash_password",
        ),
        (
            handler,
            "fn f() { users::hash_password(p) }",
            "hash_password",
        ),
        (
            handler,
            "async fn f() { user.verify_password(&p); }",
            "verify_password",
        ),
        (
            users,
            "async fn f() { check_stored_password(h, p); }",
            "check_stored_password",
        ),
        (
            users,
            "async fn f() { hasher.verify_bcrypt(p, h) }",
            "verify_bcrypt",
        ),
        (
            users,
            "fn f() { async move { hash_password(p) } }",
            "hash_password",
        ),
        (
            users,
            "fn f() { async { hash_password(p) } }",
            "hash_password",
        ),
        (
            users,
            "async fn f() { hashing.run_with(g).await; hash_password(p) }",
            "hash_password",
        ),
        // `run` gives the work no hasher, so nothing hashes in it.
        (
            handler,
            "async fn f() { hashing.run(move || users::hash_password(&p)).await }",
            "hash_password",
        ),
        // A sign-in's step in the database (`SignInConnections::step`) hashes
        // nothing, which is why it is not called `run`.
        (
            handler,
            "async fn f() { connections.step(async move { users::hash_password(p) }).await }",
            "hash_password",
        ),
        // A new helper that async code could call without this check seeing
        // it, because the list does not name it yet.
        (
            users,
            "fn set_password(p: &str) -> R { hash_password(p) } \
             async fn change(p: &str) { set_password(p); }",
            "set_password hashes and is not in HASHING_FUNCTIONS",
        ),
        (
            users,
            "impl Model { fn verify_code(&self, p: &str) -> bool { verify_dummy_password(h, p) } }",
            "verify_code hashes and is not in HASHING_FUNCTIONS",
        ),
    ]);
}

#[test]
fn hashing_lint_flags_hashing_with_another_hasher() {
    let users = HASHING_FILE;
    let handler = HANDLER;
    assert_flagged(&[
        // The work and a function that were given a hasher hash with it.
        (
            handler,
            "async fn f() { hashing.run_with(move |hasher| users::hash_password(&p)).await }",
            "hash_password hashes without the hasher that was given",
        ),
        (
            users,
            "fn check_sign_in(hasher: &dyn PasswordHasher, p: &str) { check_stored_password(h, p); }",
            "check_stored_password hashes without the hasher that was given",
        ),
        (
            users,
            "fn check_sign_in(hasher: &dyn PasswordHasher, p: &str) { \
             check_stored_password_with(&Argon2idAndBcrypt, h, p); }",
            "Argon2idAndBcrypt in the place of a hasher that is given",
        ),
        (
            handler,
            "fn f() { ctx.shared_store.insert(hashing.with_hasher(other)); }",
            "with_hasher is for tests",
        ),
        // The libraries belong to the application's hasher alone.
        (
            handler,
            "fn f() { bcrypt::verify(p, h) }",
            "bcrypt outside the application's hasher",
        ),
        (
            handler,
            "use argon2::Argon2;",
            "argon2 outside the application's hasher",
        ),
        (
            users,
            "fn hash_password(p: &str) -> R { hash::hash_password(p) }",
            "hash_password outside the application's hasher",
        ),
        (
            HASHER_FILE,
            "async fn run_with(&self) { bcrypt::verify(p, h) }",
            "bcrypt outside the application's hasher",
        ),
    ]);
}

#[test]
fn hashing_lint_flags_a_hash_that_no_given_hasher_makes() {
    let users = HASHING_FILE;
    let handler = HANDLER;
    let named = "Argon2idAndBcrypt in the place of a hasher that is given";
    assert_flagged(&[
        // A listed helper that takes no hasher, whatever calls it.
        (
            users,
            "fn check_current_password(p: &str) { let _ = verify_stored_password(None, p); }",
            "check_current_password hashes and takes no hasher",
        ),
        (
            users,
            "fn verify_both_dummies(&self, p: &str) { self.hasher.verify_argon2id(p, D); }",
            "verify_both_dummies hashes and takes no hasher",
        ),
        // The application's hasher under another name, in reach of a function
        // that was given one.
        (
            users,
            "const OWN: &dyn PasswordHasher = &Argon2idAndBcrypt;",
            named,
        ),
        (users, "type Own = Argon2idAndBcrypt;", named),
        (
            users,
            "use super::password_hashing::{Argon2idAndBcrypt as Own, PasswordHasher};",
            named,
        ),
        (
            users,
            "fn own() -> impl PasswordHasher { Argon2idAndBcrypt }",
            named,
        ),
        (
            handler,
            "use crate::models::password_hashing::Argon2idAndBcrypt;",
            named,
        ),
        (
            HASHER_FILE,
            "pub const OWN: &dyn PasswordHasher = &Argon2idAndBcrypt;",
            named,
        ),
        // A function passed by its name, or renamed by its import.
        (
            users,
            "fn check_sign_in(hasher: &dyn PasswordHasher, p: &str) { \
             Some(p).map(hash_password); }",
            "hash_password hashes without the hasher that was given",
        ),
        (
            handler,
            "use crate::models::users::{check_stored_password as check};",
            "check_stored_password",
        ),
        (
            handler,
            "use bcrypt as b;",
            "bcrypt outside the application's hasher",
        ),
        (
            handler,
            "use loco_rs::hash::hash_password;",
            "hash_password outside the application's hasher",
        ),
    ]);
}

#[test]
fn hashing_lint_accepts_a_run_and_the_functions_it_is_given() {
    let nothing: [&str; 0] = [];
    let users = HASHING_FILE;
    let handler = HANDLER;
    for (file, source) in [
        (
            handler,
            "async fn f() { hashing.run_with(move |hasher| hasher.hash_argon2id(&p)).await }",
        ),
        (
            "models/posts.rs",
            "fn token() -> String { hash::random_string(40) }",
        ),
        (
            users,
            "async fn f() { hashing.run_with(move |hasher| check_sign_in(hasher, u, &p)).await }",
        ),
        (
            users,
            "pub fn hash_password(p: &str) -> R { Argon2idAndBcrypt.hash_argon2id(p) }",
        ),
        (
            users,
            "async fn a() {} fn verify_password(p: &str) -> bool { verify_stored_password(h, p) }",
        ),
        (
            users,
            "fn verify_dummy_password(hasher: &dyn PasswordHasher, p: &str) { \
             hasher.verify_argon2id(p, D); }",
        ),
        (
            users,
            "use super::password_hashing::{Argon2idAndBcrypt, PasswordHasher}; \
             pub fn check_stored_password(h: Option<&str>, p: &str) -> PasswordCheck { \
             check_stored_password_with(&Argon2idAndBcrypt, h, p) }",
        ),
        (
            HASHER_FILE,
            "pub struct Argon2idAndBcrypt; \
             impl P { pub fn new() -> Self { Self { hasher: Arc::new(Argon2idAndBcrypt) } } }",
        ),
        (
            HASHER_FILE,
            "trait PasswordHasher { fn verify_bcrypt(&self, p: &str, h: &str) -> Option<bool>; } \
             impl PasswordHasher for Argon2idAndBcrypt { \
             fn hash_argon2id(&self, p: &str) -> R { hash::hash_password(p) } \
             fn verify_bcrypt(&self, p: &str, h: &str) -> Option<bool> { bcrypt::verify(p, h).ok() } } \
             impl P { pub fn with_hasher(self, h: H) -> Self { Self { h, ..self } } }",
        ),
        (
            handler,
            "// users::hash_password(p)\nfn f() { g(\"bcrypt::verify\") }",
        ),
    ] {
        assert_eq!(hashing_report(Path::new(file), source), nothing, "{source}");
    }
}
