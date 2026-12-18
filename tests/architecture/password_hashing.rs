//! Passwords are hashed off the request threads, a few at a time
//! (`src/models/password_hashing.rs`): in `src/`, async code calls the
//! functions that hash only inside the parentheses of a `.run(...)`, the
//! call of `PasswordHashing::run`.
//!
//! The functions are those of `src/models/users.rs` ([`HASHING_FUNCTIONS`])
//! and the bcrypt and argon2 crates. The blocking functions of `users.rs` may
//! call one another: they are the code that `run` is given. Each of them that
//! hashes must be in the list itself, so a new helper there fails this check
//! until it is added, and then its own callers are checked too. Every other
//! file calls them inside a `.run(...)`, in blocking functions too, because a
//! blocking helper elsewhere would hide the call from this check. Unit tests
//! in `src/` count as well; none of them hashes a password.
//!
//! Like the other checks it reads text: it does not know which type's `run`
//! it sees, and it does not see a function that is passed by name.

use std::{fs, ops::Range, path::Path};

use super::{Token, block_from, closing, ident, rust_files, src_dir, strip, tokenize};

/// The file, relative to `src/`, that defines the functions that hash.
const HASHING_FILE: &str = "models/users.rs";

/// The functions that hash, of `src/models/users.rs` and `loco_rs::hash`.
/// [`hashing_report`] names a function of [`HASHING_FILE`] that is missing.
const HASHING_FUNCTIONS: &[&str] = &[
    "hash_password",
    "verify_password",
    "check_stored_password",
    "verify_stored_password",
    "verify_dummy_password",
    "verify_dummy_legacy_password",
    "verify_both_dummies",
    "check_sign_in",
    "check_current_password",
    "check_own_password",
    "hash_recovery_code",
    "verify_recovery_code",
    "find_open_recovery_code",
    "check_password_for_new_codes",
    "check_password_and_recovery_code",
];

/// The crates whose functions hash.
const HASHING_CRATES: &[&str] = &["bcrypt", "argon2"];

/// What is wrong with hashing at the token `index`, the name of a hashing
/// function or crate, or `None` when it may hash there: in the arguments of a
/// `.run(...)` or, in [`HASHING_FILE`], in the body of a function of
/// [`HASHING_FUNCTIONS`] and in no async code.
fn problem(relative: &Path, tokens: &[Token], index: usize, name: &str) -> Option<String> {
    let within = |range: Option<Range<usize>>| range.is_some_and(|range| range.contains(&index));
    let starts = |start: usize, words: &[&str]| {
        (0..words.len()).all(|offset| ident(tokens.get(start + offset)) == Some(words[offset]))
    };
    let in_run = (1..index).any(|at| {
        starts(at, &["run"])
            && tokens[at - 1] == Token::Punct('.')
            && tokens.get(at + 1) == Some(&Token::Punct('('))
            && within(closing(tokens, at + 1).map(|end| at + 1..end))
    });
    if in_run {
        return None;
    }
    let in_body = |at: usize| within(block_from(tokens, at));
    let in_async = (0..index).any(|at| {
        let block = tokens.get(at + 1) == Some(&Token::Punct('{')) || starts(at + 1, &["move"]);
        starts(at, &["async"]) && (block || starts(at + 1, &["fn"])) && in_body(at)
    });
    // The innermost function around the call, when it is one of the blocking
    // functions of users.rs.
    let blocking = (0..index)
        .rev()
        .find(|&at| starts(at, &["fn"]) && in_body(at))
        .and_then(|at| ident(tokens.get(at + 1)))
        .filter(|_| relative == Path::new(HASHING_FILE) && !in_async);
    match blocking {
        None => Some(name.to_owned()),
        Some(listed) if HASHING_FUNCTIONS.contains(&listed) => None,
        Some(missing) => Some(format!("{missing} hashes and is not in HASHING_FUNCTIONS")),
    }
}

/// Every call in `source` that hashes where it may not, and every function
/// of [`HASHING_FILE`] that hashes without being in [`HASHING_FUNCTIONS`].
fn hashing_report(relative: &Path, source: &str) -> Vec<String> {
    let tokens = tokenize(&strip(source));
    let mut report = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let Some(name) = ident(Some(token)) else {
            continue;
        };
        let defined = index > 0 && ident(tokens.get(index - 1)) == Some("fn");
        let called = tokens.get(index + 1) == Some(&Token::Punct('(')) && !defined;
        let reached = tokens.get(index + 1) == Some(&Token::PathSep);
        let hashes = (HASHING_FUNCTIONS.contains(&name) && called)
            || (HASHING_CRATES.contains(&name) && reached);
        if hashes {
            report.extend(problem(relative, &tokens, index, name));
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
        "hash passwords inside PasswordHashing::run, so that they neither hold up the request \
         threads nor run without a permit (src/models/password_hashing.rs), and add a new \
         blocking helper of src/{HASHING_FILE} to HASHING_FUNCTIONS in this test:\n{}",
        report.join("\n")
    );
}

#[test]
fn hashing_lint_flags_hashing_outside_a_run() {
    let users = HASHING_FILE;
    let handler = "controllers/admin/users.rs";
    for (file, source, expected) in [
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
        (handler, "fn f() { bcrypt::verify(p, h) }", "bcrypt"),
        (handler, "use argon2::Argon2;", "argon2"),
        (
            users,
            "async fn f() { check_stored_password(h, p); }",
            "check_stored_password",
        ),
        (users, "async fn f() { bcrypt::verify(p, h) }", "bcrypt"),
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
            "async fn f() { hashing.run(g).await; hash_password(p) }",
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
            "impl Model { fn verify_code(&self, p: &str) -> bool { bcrypt::verify(p, h) } }",
            "verify_code hashes and is not in HASHING_FUNCTIONS",
        ),
    ] {
        assert_eq!(
            hashing_report(Path::new(file), source),
            [expected],
            "{source}"
        );
    }
}

#[test]
fn hashing_lint_accepts_a_run_and_the_functions_it_is_given() {
    let nothing: [&str; 0] = [];
    let users = HASHING_FILE;
    let handler = "controllers/admin/users.rs";
    for (file, source) in [
        (
            handler,
            "async fn f() { hashing.run(move || users::hash_password(&p)).await }",
        ),
        (
            users,
            "async fn f() { hashing.run(move || check_sign_in(u, &p)).await }",
        ),
        (
            users,
            "pub fn hash_password(p: &str) -> R { hash::hash_password(p) }",
        ),
        (
            users,
            "async fn a() {} fn verify_password(p: &str) -> bool { bcrypt::verify(p, h) }",
        ),
        (
            handler,
            "// users::hash_password(p)\nfn f() { g(\"bcrypt::verify\") }",
        ),
    ] {
        assert_eq!(hashing_report(Path::new(file), source), nothing, "{source}");
    }
}
