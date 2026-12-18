//! A handler answers its error through `controllers::error` (ADR 0023 §9,
//! "Logs"). Loco's own `IntoResponse` of its error logs a database error's
//! `Debug` form, with the values of the refused row; a handler returns
//! `HandlerResult` instead, whose answer logs the failure by its kind and
//! constraint. Two scans of `src/controllers/` hold every handler to it:
//!
//! - **No type is a `Result` of an answer with Loco's error**: the
//!   one-argument `Result` of `loco_rs::prelude`, whose error is
//!   `loco_rs::Error`, or the same with `Error` or `loco_rs::Error` written
//!   out, of `Response`, `impl IntoResponse`, one of the other answers that
//!   axum builds ([`ANSWER_TYPES`]: `Json<T>`, `Html<T>`, `Redirect`,
//!   `StatusCode`, ...), or a tuple that holds one, such as
//!   `(StatusCode, Json<T>)`. This finds a handler whatever it is marked
//!   with, and a helper whose answer a handler would pass on.
//! - **Every `#[debug_handler]` function returns `HandlerResult`**, or a type
//!   that names no `Result` at all, an answer that cannot fail. This finds a
//!   marked handler whatever its success type, a `Result<String>` included,
//!   which the first scan lets through because helpers return it.
//!
//! Like the other checks it reads text, so these stay review rules: a
//! handler without `#[debug_handler]` (a generic one, such as those of
//! `admin/history.rs` and `admin/trash.rs`, which the attribute does not
//! take) that returns Loco's `Result` of a type that is not an answer, such
//! as `Result<String>`; an alias that hides the `Result`; a handler outside
//! `src/controllers/`; and a `loco_rs::Error` that code turns into an answer
//! with `.into_response()` itself, where
//! `controllers::error::loco_error_response` is the one to call.

use std::{fs, path::Path};

use super::{Token, closing, ident, rust_files, src_dir, strip, tokenize};

/// The answers that axum builds, by the last name of their type: a `Result`
/// of one of them with Loco's error would be answered by Loco's
/// `IntoResponse`.
const ANSWER_TYPES: &[&str] = &[
    "Response",
    "Json",
    "Html",
    "Redirect",
    "StatusCode",
    "NoContent",
    "Sse",
];

/// The arguments of the list that opens at `tokens[open]`, a `<` or a `(`,
/// each as its tokens, or `None` when the list does not close.
fn generic_arguments(tokens: &[Token], open: usize) -> Option<Vec<&[Token]>> {
    let mut level = 0usize;
    let mut start = open + 1;
    let mut arguments = Vec::new();
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Punct('<' | '(' | '[') => level += 1,
            // The `>` of a `->` inside the list closes nothing.
            Token::Punct('>') if index > 0 && tokens[index - 1] == Token::Punct('-') => {}
            Token::Punct('>' | ')' | ']') => {
                level = level.checked_sub(1)?;
                if level == 0 {
                    // A trailing comma leaves no argument after it, and an
                    // empty list, `()`, has none.
                    if start < index {
                        arguments.push(&tokens[start..index]);
                    }
                    return Some(arguments);
                }
            }
            Token::Punct(',') if level == 1 => {
                arguments.push(&tokens[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    None
}

/// `argument` without the path in front of its last type name:
/// `axum::response::Response` is `Response`.
fn without_path(argument: &[Token]) -> &[Token] {
    let mut rest = argument;
    while let [Token::Ident(_), Token::PathSep, after @ ..] = rest {
        rest = after;
    }
    rest
}

/// Whether `argument` is an answer: one of [`ANSWER_TYPES`], with or without
/// its path and its generic arguments, `impl IntoResponse`, or a tuple with
/// one of them in it.
fn is_answer(argument: &[Token]) -> bool {
    let rest = without_path(argument);
    match rest {
        [Token::Ident(name), generics @ ..] if ANSWER_TYPES.contains(&name.as_str()) => {
            generics.is_empty() || generics.first() == Some(&Token::Punct('<'))
        }
        [Token::Ident(word), ..] if word == "impl" => rest
            .iter()
            .any(|token| ident(Some(token)) == Some("IntoResponse")),
        [Token::Punct('('), ..] => generic_arguments(rest, 0)
            .is_some_and(|elements| elements.iter().any(|element| is_answer(element))),
        _ => false,
    }
}

/// Whether `argument` is Loco's error, `Error` or `loco_rs::Error`.
fn is_loco_error(argument: &[Token]) -> bool {
    let error = [Token::Ident("Error".to_owned())];
    argument == error
        || argument
            == [
                Token::Ident("loco_rs".to_owned()),
                Token::PathSep,
                error[0].clone(),
            ]
}

/// How many times `source` names a `Result` of an answer with Loco's error.
fn loco_answer_results(source: &str) -> usize {
    let tokens = tokenize(&strip(source));
    (0..tokens.len())
        .filter(|&index| {
            ident(tokens.get(index)) == Some("Result")
                && tokens.get(index + 1) == Some(&Token::Punct('<'))
                && generic_arguments(&tokens, index + 1).is_some_and(|arguments| {
                    match arguments[..] {
                        [answer] => is_answer(answer),
                        [answer, error] => is_answer(answer) && is_loco_error(error),
                        _ => false,
                    }
                })
        })
        .count()
}

/// The index of the token after the `#[...]` attribute that opens at
/// `tokens[start]`, when it is `#[debug_handler]` with or without its path
/// (`axum::debug_handler`) and its arguments (`(state = AppContext)`).
fn after_debug_handler(tokens: &[Token], start: usize) -> Option<usize> {
    if tokens.get(start) != Some(&Token::Punct('#'))
        || tokens.get(start + 1) != Some(&Token::Punct('['))
    {
        return None;
    }
    let close = closing(tokens, start + 1)?;
    let inside = &tokens[start + 2..close];
    let name_end = inside
        .iter()
        .position(|token| token == &Token::Punct('('))
        .unwrap_or(inside.len());
    let path = without_path(&inside[..name_end]);
    (path == [Token::Ident("debug_handler".to_owned())]).then_some(close + 1)
}

/// The index of the token after the generic list that opens at
/// `tokens[open]`, a `<`, or `None` when it does not close.
fn after_generics(tokens: &[Token], open: usize) -> Option<usize> {
    let mut level = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Punct('<') => level += 1,
            Token::Punct('>') if tokens[index - 1] == Token::Punct('-') => {}
            Token::Punct('>') => {
                level = level.checked_sub(1)?;
                if level == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The return type of the function whose `fn` is `tokens[fn_index]`: the
/// tokens after its `->` up to its body or its `where`, empty when it has
/// no `->`. `None` when its name or parameter list cannot be read.
fn return_type(tokens: &[Token], fn_index: usize) -> Option<&[Token]> {
    let mut index = fn_index + 2;
    if tokens.get(index) == Some(&Token::Punct('<')) {
        index = after_generics(tokens, index)?;
    }
    if tokens.get(index) != Some(&Token::Punct('(')) {
        return None;
    }
    let start = closing(tokens, index)? + 1;
    if tokens.get(start) != Some(&Token::Punct('-'))
        || tokens.get(start + 1) != Some(&Token::Punct('>'))
    {
        return Some(&[]);
    }
    let mut level = 0usize;
    for (offset, token) in tokens[start + 2..].iter().enumerate() {
        let at = start + 2 + offset;
        match token {
            Token::Punct('<' | '(' | '[') => level += 1,
            Token::Punct('>') if tokens[at - 1] == Token::Punct('-') => {}
            Token::Punct('>' | ')' | ']') => level = level.saturating_sub(1),
            Token::Punct('{' | ';') if level == 0 => return Some(&tokens[start + 2..at]),
            Token::Ident(word) if level == 0 && word == "where" => {
                return Some(&tokens[start + 2..at]);
            }
            _ => {}
        }
    }
    None
}

/// Whether a handler may return `returned`: `HandlerResult`, with or without
/// its path and its generic argument, or a type that names no `Result`.
fn is_handler_return(returned: &[Token]) -> bool {
    ident(without_path(returned).first()) == Some("HandlerResult")
        || !returned
            .iter()
            .any(|token| ident(Some(token)) == Some("Result"))
}

/// The `#[debug_handler]` functions of `source`, each by its name and
/// whether it returns what [`is_handler_return`] allows. An attribute that
/// marks no function is named `(an attribute without a function)`, and a
/// function whose return type cannot be read does not return what is
/// allowed.
fn marked_handlers(source: &str) -> Vec<(String, bool)> {
    let tokens = tokenize(&strip(source));
    (0..tokens.len())
        .filter_map(|start| after_debug_handler(&tokens, start))
        .map(|after| {
            // The `fn` of the item that the attribute marks: before the
            // item's body or its `;`, after any other attribute and `pub`
            // or `async`.
            let item = &tokens[after..];
            let item_end = item
                .iter()
                .position(|token| matches!(token, Token::Punct('{' | ';')))
                .unwrap_or(item.len());
            let Some(fn_index) = item[..item_end]
                .iter()
                .position(|token| ident(Some(token)) == Some("fn"))
                .map(|offset| after + offset)
            else {
                return ("(an attribute without a function)".to_owned(), false);
            };
            let name = ident(tokens.get(fn_index + 1)).unwrap_or("(unnamed)");
            let allowed = return_type(&tokens, fn_index).is_some_and(is_handler_return);
            (name.to_owned(), allowed)
        })
        .collect()
}

/// The names of the `#[debug_handler]` functions of `source` that return
/// something other than [`is_handler_return`] allows ([`marked_handlers`]).
fn marked_handlers_with_other_results(source: &str) -> Vec<String> {
    marked_handlers(source)
        .into_iter()
        .filter_map(|(name, allowed)| (!allowed).then_some(name))
        .collect()
}

/// The files of `src/controllers/`, each with its path below the repository
/// root and its text.
fn controller_sources() -> Vec<(String, String)> {
    let mut files = Vec::new();
    rust_files(&src_dir().join("controllers"), &mut files);
    // The scans read the controllers they should.
    assert!(files.len() > 10, "{files:?}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    files
        .iter()
        .map(|file| {
            let source = fs::read_to_string(file).expect("read source");
            let relative = file.strip_prefix(root).expect("below the repository root");
            (relative.display().to_string(), source)
        })
        .collect()
}

#[test]
fn handlers_answer_their_errors_through_controllers_error() {
    let found: Vec<String> = controller_sources()
        .iter()
        .filter_map(|(relative, source)| {
            let count = loco_answer_results(source);
            (count > 0).then(|| format!("{relative}: {count}"))
        })
        .collect();
    assert!(
        found.is_empty(),
        "these files name a Result of an answer with Loco's error, whose IntoResponse logs a \
         database error with the values of its row; return \
         crate::controllers::error::HandlerResult instead (ADR 0023 §9):\n{}",
        found.join("\n")
    );
}

#[test]
fn every_marked_handler_returns_handler_result() {
    let mut marked = 0;
    let found: Vec<String> = controller_sources()
        .iter()
        .filter_map(|(relative, source)| {
            let handlers = marked_handlers(source);
            marked += handlers.len();
            let names: Vec<&str> = handlers
                .iter()
                .filter_map(|(name, allowed)| (!allowed).then_some(name.as_str()))
                .collect();
            (!names.is_empty()).then(|| format!("{relative}: {}", names.join(", ")))
        })
        .collect();
    assert!(
        found.is_empty(),
        "these #[debug_handler] functions return a Result other than \
         crate::controllers::error::HandlerResult, so a database error they return would be \
         logged by Loco with the values of its row (ADR 0023 §9):\n{}",
        found.join("\n")
    );
    // The scan sees the marked handlers: most handlers carry the attribute.
    assert!(marked > 20, "{marked}");
}

#[test]
fn the_scanner_finds_every_spelling_of_loco_s_answer_result() {
    for source in [
        "async fn list() -> Result<Response> {}",
        "fn f() -> Result<axum::response::Response> {}",
        "fn f() -> Result<impl IntoResponse> {}",
        "fn f() -> loco_rs::Result<Response> {}",
        "fn f() -> Result<Response, Error> {}",
        "fn f() -> Result<Response, loco_rs::Error> {}",
        "type Answer = Result<Response>;",
        "fn f() -> Result<\n    Response,\n> {}",
        "fn f() -> Result<Response<Body>> {}",
        "async fn show() -> Result<Json<LabelResponse>> {}",
        "fn f() -> Result<axum::Json<Vec<u8>>, Error> {}",
        "fn f() -> Result<Html<String>> {}",
        "fn f() -> Result<Redirect> {}",
        "fn f() -> Result<StatusCode> {}",
        "fn f() -> Result<(StatusCode, Json<T>)> {}",
        "fn f() -> Result<(HeaderMap, Response), loco_rs::Error> {}",
    ] {
        assert_eq!(loco_answer_results(source), 1, "{source}");
    }
    for source in [
        "async fn list() -> HandlerResult {}",
        "fn f() -> HandlerResult<Response> {}",
        "fn f() -> HandlerResult<Json<T>> {}",
        "fn f() -> Result<Self, Response> {}",
        "fn f() -> Result<Result<T, Response>> {}",
        "fn f() -> Result<Response, UploadError> {}",
        "fn f(body: Result<Json<T>, JsonRejection>) {}",
        "fn f() -> Result<ErrorResponse> {}",
        "fn f() -> Result<JsonValue> {}",
        "fn f() -> Result<Vec<Response>> {}",
        "fn f() -> Result<Box<dyn Fn() -> Response>> {}",
        "fn f() -> Result<String> {}",
        "fn f() -> Result<()> {}",
        "fn f() -> Result<(String, u8)> {}",
        "fn f() -> Result<(), fmt::Error> {}",
        "// fn f() -> Result<Response> {}\nfn g() {}",
        r#"const TEXT: &str = "-> Result<Response>";"#,
    ] {
        assert_eq!(loco_answer_results(source), 0, "{source}");
    }
}

#[test]
fn the_scanner_holds_every_marked_handler_to_handler_result() {
    for (source, expected) in [
        (
            "#[debug_handler]\nasync fn list() -> Result<String> {}",
            "list",
        ),
        (
            "#[debug_handler]\npub async fn show(\n    State(ctx): State<AppContext>,\n) -> \
             Result<Json<T>, Error> {}",
            "show",
        ),
        (
            "#[axum::debug_handler]\nasync fn f() -> std::result::Result<Response, Bad> {}",
            "f",
        ),
        (
            "#[debug_handler(state = AppContext)]\nasync fn me(s: S) -> Result<Response> {}",
            "me",
        ),
        (
            "#[debug_handler]\n#[allow(unused)]\nasync fn g<T: Fn(u8) -> u8>(t: T) -> \
             Result<u8> where T: Send {}",
            "g",
        ),
        (
            "#[debug_handler]\nstruct NotAFunction;",
            "(an attribute without a function)",
        ),
    ] {
        assert_eq!(
            marked_handlers_with_other_results(source),
            [expected],
            "{source}"
        );
    }
    for source in [
        "#[debug_handler]\nasync fn list() -> HandlerResult {}",
        "#[debug_handler]\nasync fn list() -> crate::controllers::error::HandlerResult {}",
        "#[debug_handler]\nasync fn list(body: Result<Json<T>, JsonRejection>) -> \
         HandlerResult<Json<T>> {}",
        "#[debug_handler(state = AppContext)]\npub async fn me(s: S) -> HandlerResult {}",
        "#[debug_handler]\nasync fn ping() -> impl IntoResponse {}",
        "#[debug_handler]\nasync fn ping() -> Response {}",
        "#[debug_handler]\nasync fn nothing() {}",
        "#[debug_handler]\nasync fn g<T>(t: T) -> HandlerResult where T: Send {}",
        "async fn helper() -> Result<String> {}",
        "#[derive(Debug)]\nstruct S;\nfn f() -> Result<String> {}",
        "// #[debug_handler]\nfn f() -> Result<String> {}",
    ] {
        assert_eq!(
            marked_handlers_with_other_results(source),
            Vec::<String>::new(),
            "{source}"
        );
    }
}
