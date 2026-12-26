//! The checks of `support::form_rules`, proven on a probe resource: a
//! correct handler passes, and a handler that breaks one rule is reported
//! with the resource, the field and that rule, and nothing else is. So is
//! everything that the registry of the probe leaves out.

use axum::{
    Json,
    extract::{Path, State},
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
};
use backend3::{
    controllers::admin::routes::{AdminRoute, build},
    domain::{
        authz::Requirement,
        input::{self, FieldError, FieldRule},
    },
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value as Bound};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::support::{
    admin_probe::{account_with, probe_server},
    form_rules::{
        Bench, Encoding, Exception, Field, Form, Home, InputLine, Inputs, Instead, Kind, OtherBody,
        OtherWrite, Refusal, Registry, Row, Rule, deviations, members, unregistered,
    },
    with_app,
};

/// The probe's route, as the route table writes it.
const ROUTE: &str = "/api/admin/probe-forms";

/// The route of one probe record, as the route table writes it.
const RECORD_ROUTE: &str = "/api/admin/probe-forms/{id}";

/// The name that [`Fault::MakesAName`] stores for an empty one.
const MADE_NAME: &str = "Névtelen";

/// The longest name and note.
const TEXT_MAX: usize = 60;

/// The largest count.
const COUNT_MAX: i64 = 10;

/// What the probe's handler does wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// Nothing.
    None,
    /// Cuts a text that is too long and stores the rest.
    CutsText,
    /// Fails with a server error for a text that is too long.
    FailsOverLimit,
    /// Counts UTF-16 code units, as JavaScript's `length` does.
    CountsCodeUnits,
    /// Checks one character more than the limit that is registered.
    HasAnotherLimit,
    /// Stores the white space around a text.
    KeepsWhiteSpace,
    /// Trims as Rust's `str::trim` does, which keeps U+FEFF.
    TrimsAsRust,
    /// Stores an empty optional text as `''`.
    StoresEmptyText,
    /// Takes a note that is not there for a missing one.
    RequiresTheNote,
    /// Refuses a field without naming it.
    NamesNoField,
    /// Writes an activity entry for a request that it refuses.
    WritesOnRefusal,
    /// Hands a count to the database without checking it.
    ChecksNoRange,
    /// Refuses the whole body when it has no count, as a DTO without an
    /// `Option` does.
    RefusesTheBodyWithoutACount,
    /// Fails with a server error when the body has no count.
    FailsWithoutACount,
    /// Makes a name of its own when the body has none.
    MakesAName,
    /// Keeps the stored note when an update empties it.
    IgnoresAnEmptiedNote,
    /// Lets the table's CHECK refuse a value.
    LeavesTheCheckToTheTable,
    /// Reads a body with members that nobody declares.
    TakesUnknownMembers,
    /// Reads them in the items of a list only.
    TakesUnknownItemMembers,
}

/// The probe's request DTO.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeRequest {
    name: String,
    note: Option<String>,
    count: Option<i64>,
    #[expect(dead_code, reason = "only its members matter")]
    items: Vec<ProbeItem>,
}

/// An item of the probe's list.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeItem {
    #[serde(rename = "label")]
    _label: Option<String>,
}

/// A DTO that reads any member.
#[derive(Deserialize)]
struct OpenRequest {
    #[serde(rename = "name")]
    _name: Option<String>,
}

/// The envelope of a refusal at `field`.
fn refused(field: Option<&str>, code: &str, params: &Value) -> Response {
    let body = json!({"error": code, "description": "", "field": field, "params": params});
    (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response()
}

/// `body` without the members that [`ProbeRequest`] does not declare, as a DTO
/// without `deny_unknown_fields` would read it.
fn declared_only(mut body: Value, fault: Fault) -> Value {
    if fault == Fault::TakesUnknownMembers
        && let Some(members) = body.as_object_mut()
    {
        members.retain(|name, _| ["name", "note", "count", "items"].contains(&name.as_str()));
    }
    if fault == Fault::TakesUnknownItemMembers {
        for item in body["items"].as_array_mut().into_iter().flatten() {
            if let Some(members) = item.as_object_mut() {
                members.retain(|name, _| name == "label");
            }
        }
    }
    body
}

/// A text of the probe as `fault` checks it: the text to store, or the rule
/// that it breaks. `None` stands for the server error of
/// [`Fault::FailsOverLimit`].
fn checked(field: &'static str, raw: &str, fault: Fault) -> Option<Result<String, FieldError>> {
    let max = match fault {
        Fault::HasAnotherLimit => TEXT_MAX + 1,
        _ => TEXT_MAX,
    };
    let text = match fault {
        Fault::KeepsWhiteSpace if !input::trim(raw).is_empty() => raw,
        Fault::TrimsAsRust => raw.trim(),
        _ => input::trim(raw),
    };
    let length = match fault {
        Fault::CountsCodeUnits => text.encode_utf16().count(),
        // The white space that it keeps is no length of the text.
        Fault::KeepsWhiteSpace => input::char_count(input::trim(raw)),
        _ => input::char_count(text),
    };
    let broken = |rule| Some(Err(FieldError::new(field, rule)));
    if text.is_empty() {
        return broken(FieldRule::Required);
    }
    if text.contains(input::NUL) {
        return broken(FieldRule::InvalidCharacter);
    }
    if length > max {
        return match fault {
            Fault::FailsOverLimit => None,
            Fault::CutsText => Some(Ok(text.chars().take(max).collect())),
            _ => broken(FieldRule::TooLong { max }),
        };
    }
    Some(Ok(text.to_owned()))
}

/// The probe's writes: the write contract in one function, with `fault`.
///
/// - `id`: the record to update, or `None` to create one.
async fn save(ctx: AppContext, id: Option<i64>, body: Value, fault: Fault) -> Response {
    let body = declared_only(body, fault);
    let Ok(request) = serde_json::from_value::<ProbeRequest>(body) else {
        return refused(None, "invalid_body", &json!({}));
    };
    let db = &ctx.db;
    let refuse = |error: FieldError| async move {
        if fault == Fault::WritesOnRefusal {
            let entry = "INSERT INTO activity_log (actor_kind, action) VALUES ('system', 'create')";
            db.execute_unprepared(entry).await.expect(entry);
        }
        let (code, params) = match error.rule {
            FieldRule::Required => ("field_required", json!({})),
            FieldRule::TooLong { max } => ("field_too_long", json!({ "max": max })),
            FieldRule::OutOfRange { .. } => ("field_out_of_range", json!({})),
            _ => ("field_invalid_character", json!({})),
        };
        let field = (fault != Fault::NamesNoField).then_some(error.field);
        refused(field, code, &params)
    };
    let name = match checked("name", &request.name, fault) {
        Some(Ok(name)) => name,
        Some(Err(error)) if fault == Fault::MakesAName && error.rule == FieldRule::Required => {
            MADE_NAME.to_owned()
        }
        Some(Err(error)) => return refuse(error).await,
        None => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if name == "tilos" && fault != Fault::LeavesTheCheckToTheTable {
        return refuse(FieldError::new("name", FieldRule::InvalidCharacter)).await;
    }
    let note = request.note.unwrap_or_default();
    let note = match checked("note", &note, fault) {
        Some(Ok(note)) => Some(note),
        Some(Err(error)) if error.rule == FieldRule::Required => match fault {
            Fault::RequiresTheNote => return refuse(error).await,
            Fault::StoresEmptyText => Some(String::new()),
            _ => None,
        },
        Some(Err(error)) => return refuse(error).await,
        None => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let Some(count) = request.count else {
        return match fault {
            Fault::RefusesTheBodyWithoutACount => refused(None, "invalid_body", &json!({})),
            Fault::FailsWithoutACount => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            _ => refuse(FieldError::new("count", FieldRule::Required)).await,
        };
    };
    if fault != Fault::ChecksNoRange
        && let Err(error) = input::whole_number("count", count, 1, COUNT_MAX)
    {
        return refuse(error).await;
    }
    let mut values = vec![Bound::from(name), Bound::from(note), Bound::from(count)];
    values.extend(id.map(Bound::from));
    let sql = match (id, fault) {
        (None, _) => {
            "INSERT INTO probe_forms (name, note, count) VALUES ($1, $2, $3::bigint) RETURNING id"
        }
        (Some(_), Fault::IgnoresAnEmptiedNote) => {
            "UPDATE probe_forms SET name = $1, note = coalesce($2, note), count = $3::bigint \
             WHERE id = $4 RETURNING id"
        }
        (Some(_), _) => {
            "UPDATE probe_forms SET name = $1, note = $2, count = $3::bigint \
             WHERE id = $4 RETURNING id"
        }
    };
    let write = Statement::from_sql_and_values(DbBackend::Postgres, sql, values);
    match ctx.db.query_one_raw(write).await {
        Ok(row) => {
            let id: i64 = row.expect("a row").try_get_by_index(0).expect("the id");
            (StatusCode::CREATED, Json(json!({ "id": id }))).into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// The probe's one form.
fn form() -> Form {
    Form {
        resource: "probe",
        write: "create",
        method: Method::POST,
        route: ROUTE,
        path: Box::new(|_| ROUTE.to_owned()),
        body: Box::new(|serial| {
            json!({"name": format!("Próba {serial}"), "note": null, "count": 1,
                   "items": [{"label": null}]})
        }),
        encoding: Encoding::Json,
        version: None,
        row: Row::Answered("probe_forms"),
        fields: vec![
            Field::text("name", TEXT_MAX),
            Field::text("note", TEXT_MAX),
            Field::new(
                "count",
                Kind::Number {
                    min: 1,
                    max: COUNT_MAX,
                },
            )
            .checked_by("probe_forms_count_in_range"),
            Field::new(
                "items.0.label",
                Kind::AsTyped("the probe does not store it"),
            )
            .stored_in(Home::Nowhere("the probe does not store it")),
        ],
        declares: vec![
            ("", members::<ProbeRequest>()),
            ("items.0", members::<ProbeItem>()),
        ],
        inputs: Inputs::Listed {
            resource: "probe",
            form: "create",
            state: None,
        },
        refusals: vec![Refusal {
            field: "name",
            set: vec![("name", json!("tilos"))],
            code: "field_invalid_character",
            check: Some("probe_forms_name_allowed"),
        }],
    }
}

/// The probe's edit form of record 1, whose valid body holds `note`.
fn edit_form(note: &'static str) -> Form {
    Form {
        write: "edit",
        method: Method::PUT,
        route: RECORD_ROUTE,
        path: Box::new(|_| format!("{ROUTE}/1")),
        body: Box::new(move |serial| {
            json!({"name": format!("Próba {serial}"), "note": note, "count": 1,
                   "items": [{"label": null}]})
        }),
        row: Row::Of("probe_forms", 1),
        inputs: Inputs::Listed {
            resource: "probe",
            form: "edit",
            state: None,
        },
        ..form()
    }
}

/// The registry of the probe.
fn registry() -> Registry {
    Registry {
        forms: vec![form()],
        others: Vec::new(),
        other_tables: Vec::new(),
        other_columns: Vec::new(),
        other_checks: Vec::new(),
        exceptions: Vec::new(),
    }
}

/// The probe's line of the shared table.
fn line() -> InputLine {
    let names = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    InputLine {
        resource: "probe".to_owned(),
        form: "create".to_owned(),
        state: None,
        required: names(&["name", "count"]),
        optional: names(&["note", "items.0.label"]),
        switches: Vec::new(),
    }
}

/// The line of the probe's edit form.
fn edit_line() -> InputLine {
    InputLine {
        form: "edit".to_owned(),
        ..line()
    }
}

/// The probe's table: a trailing `extra` adds to it.
async fn create_table(ctx: &AppContext, extra: &str) {
    let sql = format!(
        "CREATE TABLE probe_forms ( \
             id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, \
             name text NOT NULL, note text, count integer NOT NULL, \
             CONSTRAINT probe_forms_name_allowed CHECK (name <> 'tilos'), \
             CONSTRAINT probe_forms_count_in_range CHECK (count BETWEEN 1 AND 10) \
         ); {extra}"
    );
    ctx.db.execute_unprepared(&sql).await.expect(&sql);
}

/// Runs the checks on a handler with `fault`, on a database that has the
/// probe's table, and returns what they report.
async fn report(ctx: &AppContext, user_id: i64, fault: Fault, registry: &Registry) -> Vec<String> {
    let create =
        move |State(ctx): State<AppContext>, Json(body): Json<Value>| save(ctx, None, body, fault);
    let edit = move |State(ctx): State<AppContext>,
                     Path(id): Path<i64>,
                     Json(body): Json<Value>| save(ctx, Some(id), body, fault);
    let anyone = Requirement::AnyActiveUser;
    let routes = vec![
        AdminRoute::post("/probe-forms", anyone, create),
        AdminRoute::put("/probe-forms/{id}", anyone, edit),
    ];
    let server = probe_server(ctx, build(routes));
    let bench = Bench {
        server: &server,
        ctx,
        user_id,
    };
    deviations(&bench, registry, &[line(), edit_line()]).await
}

/// What each fault must be reported as: the start of every line, in order,
/// each once however many of the rule's requests found it.
fn expected(fault: Fault) -> &'static [&'static str] {
    match fault {
        // A new record has no note to keep, so only an update shows the
        // second.
        Fault::None | Fault::IgnoresAnEmptiedNote => &[],
        Fault::CutsText | Fault::FailsOverLimit | Fault::HasAnotherLimit => &[
            "probe create, name: SHR-13, one over the limit",
            "probe create, note: SHR-13, one over the limit",
        ],
        Fault::CountsCodeUnits => &[
            "probe create, name: SHR-13, exactly the limit",
            "probe create, note: SHR-13, exactly the limit",
        ],
        Fault::KeepsWhiteSpace => &[
            "probe create, name: SHR-09, white space around it",
            "probe create, note: SHR-09, white space around it",
        ],
        Fault::TrimsAsRust => &[
            "probe create, name: SHR-09, only white space",
            "probe create, name: SHR-09, white space around it",
            "probe create, note: SHR-09, only white space",
            "probe create, note: SHR-09, white space around it",
        ],
        Fault::StoresEmptyText => &[
            "probe create, note: SHR-07/SHR-09, an empty value",
            "probe create, note: SHR-09, only white space",
        ],
        // The valid record has no note.
        Fault::RequiresTheNote => &["probe create, the body: the valid record"],
        Fault::NamesNoField | Fault::WritesOnRefusal => &[
            "probe create, name: SHR-07/SHR-09, an empty value",
            "probe create, name: SHR-09, only white space",
            "probe create, name: SHR-13, one over the limit",
            "probe create, name: SHR-13, U+0000",
            "probe create, note: SHR-13, one over the limit",
            "probe create, note: SHR-13, U+0000",
            "probe create, count: SHR-07/SHR-09, an empty value",
            "probe create, count: SHR-13, outside the range",
            "probe create, name: SHR-13, a CHECK of the table",
        ],
        Fault::ChecksNoRange => &["probe create, count: SHR-13, outside the range"],
        Fault::RefusesTheBodyWithoutACount | Fault::FailsWithoutACount => {
            &["probe create, count: SHR-07/SHR-09, an empty value"]
        }
        Fault::MakesAName => &[
            "probe create, name: SHR-07/SHR-09, an empty value",
            "probe create, name: SHR-09, only white space",
        ],

        Fault::LeavesTheCheckToTheTable => &["probe create, name: SHR-13, a CHECK of the table"],
        Fault::TakesUnknownMembers => {
            &["probe create, ismeretlen: SHR-10, an unknown member: it was saved"]
        }
        Fault::TakesUnknownItemMembers => {
            &["probe create, items.0.ismeretlen: SHR-10, an unknown member: it was saved"]
        }
    }
}

#[tokio::test]
async fn a_handler_that_breaks_one_rule_is_reported_with_its_field_and_that_rule() {
    with_app(|_router, ctx| async move {
        create_table(&ctx, "").await;
        let user = account_with(&ctx, "proba@example.test", &[], &[], |_| {}).await;
        for fault in [
            Fault::None,
            Fault::CutsText,
            Fault::FailsOverLimit,
            Fault::CountsCodeUnits,
            Fault::HasAnotherLimit,
            Fault::KeepsWhiteSpace,
            Fault::TrimsAsRust,
            Fault::StoresEmptyText,
            Fault::RequiresTheNote,
            Fault::NamesNoField,
            Fault::WritesOnRefusal,
            Fault::ChecksNoRange,
            Fault::RefusesTheBodyWithoutACount,
            Fault::FailsWithoutACount,
            Fault::MakesAName,
            Fault::IgnoresAnEmptiedNote,
            Fault::LeavesTheCheckToTheTable,
            Fault::TakesUnknownMembers,
            Fault::TakesUnknownItemMembers,
        ] {
            let mut lines = report(&ctx, user.id, fault, &registry()).await;
            let expected = expected(fault);
            let named = |line: &String| {
                let start = expected.iter().find(|start| line.starts_with(**start));
                start.map_or_else(|| line.clone(), |start| (*start).to_owned())
            };
            let mut starts: Vec<String> = Vec::new();
            for start in lines.iter().map(named) {
                if !starts.contains(&start) {
                    starts.push(start);
                }
            }
            assert_eq!(starts, expected, "{fault:?}: {lines:#?}");
            // What was found is part of the message.
            lines.retain(|line| !line.contains(": "));
            assert_eq!(lines, Vec::<String>::new());
        }
    })
    .await;
}

#[tokio::test]
async fn a_server_error_and_a_cut_text_are_named_as_such() {
    with_app(|_router, ctx| async move {
        create_table(&ctx, "").await;
        let user = account_with(&ctx, "proba@example.test", &[], &[], |_| {}).await;
        for (fault, words) in [
            (Fault::CutsText, "not refused at the field: it was saved"),
            (Fault::FailsOverLimit, "a server error: 500"),
            (Fault::NamesNoField, "422 field_too_long at no field"),
            (Fault::WritesOnRefusal, "refused, but something was written"),
            (Fault::HasAnotherLimit, "it was saved"),
        ] {
            let lines = report(&ctx, user.id, fault, &registry()).await;
            let over = "probe create, name: SHR-13, one over the limit";
            let line = lines.iter().find(|line| line.starts_with(over));
            assert!(
                line.is_some_and(|line| line.contains(words)),
                "{fault:?}: {lines:#?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn an_update_that_ignores_an_emptied_field_is_reported() {
    with_app(|_router, ctx| async move {
        let record = "INSERT INTO probe_forms (name, count) VALUES ('Próba', 1)";
        create_table(&ctx, record).await;
        let user = account_with(&ctx, "proba@example.test", &[], &[], |_| {}).await;
        let edits = |note| Registry {
            forms: vec![edit_form(note)],
            ..registry()
        };
        let correct = report(&ctx, user.id, Fault::None, &edits("Jegyzet")).await;
        assert_eq!(correct, Vec::<String>::new());
        let kept = "expected null, stored \"Jegyzet\"";
        assert_eq!(
            report(
                &ctx,
                user.id,
                Fault::IgnoresAnEmptiedNote,
                &edits("Jegyzet")
            )
            .await,
            [
                format!("probe edit, note: SHR-07/SHR-09, an empty value: {kept}"),
                format!("probe edit, note: SHR-09, only white space: {kept}"),
            ]
        );
        // A valid body without a note would prove nothing, and says so.
        assert_eq!(
            report(&ctx, user.id, Fault::None, &edits("")).await,
            [
                "probe edit, note: the valid record: the update's valid body has no value there, \
                 so an empty one would change nothing"
            ]
        );
    })
    .await;
}

/// The probe's registry with one exception per rule of `rules` for `field`.
fn excused(field: &'static str, rules: &[Rule], instead: Instead) -> Registry {
    let exception = |&rule: &Rule| Exception {
        resource: "probe",
        write: "create",
        field,
        rule,
        instead,
        reason: "the probe's own",
    };
    Registry {
        exceptions: rules.iter().map(exception).collect(),
        ..registry()
    }
}

#[tokio::test]
async fn an_exception_excuses_what_it_names_and_only_as_long_as_the_server_does_it() {
    with_app(|_router, ctx| async move {
        create_table(&ctx, "").await;
        let user = account_with(&ctx, "proba@example.test", &[], &[], |_| {}).await;
        let registry = excused("count", &[Rule::Empty], Instead::RefusesTheBody);
        let fault = Fault::RefusesTheBodyWithoutACount;
        let covered = report(&ctx, user.id, fault, &registry).await;
        assert_eq!(covered, Vec::<String>::new());

        let another = report(&ctx, user.id, Fault::LeavesTheCheckToTheTable, &registry).await;
        assert_eq!(another.len(), 2, "{another:#?}");
        assert!(another[0].starts_with("probe create, name: SHR-13, a CHECK of the table"));
        let unused = "probe create, count: SHR-07/SHR-09, an empty value: the exception is no \
                      longer needed: the probe's own";
        assert_eq!(another[1], unused);
        assert_eq!(
            report(&ctx, user.id, Fault::None, &registry).await,
            [unused]
        );

        let made = Instead::Saves(|_| json!(MADE_NAME));
        let registry = excused("name", &[Rule::Empty, Rule::Blank], made);
        let covered = report(&ctx, user.id, Fault::MakesAName, &registry).await;
        assert_eq!(covered, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
async fn an_exception_never_excuses_another_answer() {
    const EMPTY: &[Rule] = &[Rule::Empty];
    const BOTH: &[Rule] = &[Rule::Empty, Rule::Blank];
    with_app(|_router, ctx| async move {
        create_table(&ctx, "").await;
        let user = account_with(&ctx, "proba@example.test", &[], &[], |_| {}).await;
        let another: Instead = Instead::Saves(|_| json!("Más"));
        for (fault, registry, words) in [
            (
                Fault::FailsWithoutACount,
                excused("count", EMPTY, Instead::RefusesTheBody),
                "probe create, count: SHR-07/SHR-09, an empty value: a server error: 500 no code \
                 at no field, which its exception does not excuse",
            ),
            (
                Fault::WritesOnRefusal,
                excused("count", EMPTY, Instead::RefusesTheBody),
                "probe create, count: SHR-07/SHR-09, an empty value: refused, but something was \
                 written: 422 field_required at count, which its exception does not excuse",
            ),
            (
                Fault::MakesAName,
                excused("name", BOTH, Instead::RefusesTheBody),
                "probe create, name: SHR-09, only white space: not refused as an unreadable body: \
                 it was saved, which its exception does not excuse",
            ),
            (
                Fault::MakesAName,
                excused("name", BOTH, another),
                "probe create, name: SHR-07/SHR-09, an empty value: expected \"Más\", stored \
                 \"Névtelen\", which its exception does not excuse",
            ),
        ] {
            let lines = report(&ctx, user.id, fault, &registry).await;
            assert!(
                lines.iter().any(|line| line == words),
                "{fault:?}: {lines:#?}"
            );
        }
    })
    .await;
}

/// What the probe's registry does not know: a column, a CHECK, a table, and a
/// column with a length of its own that is not the server's limit.
const STRANGE_SCHEMA: &str = "ALTER TABLE probe_forms ADD COLUMN subtitle text; \
    ALTER TABLE probe_forms ALTER COLUMN note TYPE varchar(59); \
    ALTER TABLE probe_forms ADD CONSTRAINT probe_forms_note_allowed CHECK (note <> 'x'); \
    CREATE TABLE probe_tags (id bigint)";

/// A table for the items of the probe's list, with a CHECK on the item, one
/// on its place, and one that no request can break.
const LINK_TABLE: &str = "CREATE TABLE probe_links ( \
    form_id bigint, label text, place smallint, \
    CONSTRAINT probe_links_label_known CHECK (label <> 'x'), \
    CONSTRAINT probe_links_place_in_list CHECK (place < 3), \
    CONSTRAINT probe_links_form_known CHECK (form_id > 0))";

/// What [`unregistered`] says of the probe, without the application's own
/// tables, which the probe's registry does not name.
///
/// - `ctx`: a database with [`STRANGE_SCHEMA`].
/// - `registry`: the writes.
/// - `routes`: the paths of the routes that write, all by `POST`.
/// - `lines`: the lines of the shared table.
async fn left_out(
    ctx: &AppContext,
    registry: &Registry,
    routes: &[&str],
    lines: &[InputLine],
) -> Vec<String> {
    let server = probe_server(ctx, build(Vec::new()));
    let bench = Bench {
        server: &server,
        ctx,
        user_id: 0,
    };
    let routes: Vec<(Method, String)> = routes
        .iter()
        .map(|&path| (Method::POST, path.to_owned()))
        .collect();
    let mut found = unregistered(&bench, registry, &routes, lines).await;
    found.retain(|line| line.contains("probe"));
    found
}

#[tokio::test]
async fn whatever_the_registry_leaves_out_is_named() {
    with_app(|_router, ctx| async move {
        create_table(&ctx, STRANGE_SCHEMA).await;
        let copy = "/api/admin/probe-forms/copy";
        assert_eq!(
            left_out(&ctx, &registry(), &[ROUTE, copy], &[line()]).await,
            [
                "POST /api/admin/probe-forms/copy: the route writes and is not registered",
                "the table probe_tags is not registered",
                "probe_forms.note: the column holds 59 characters, the server allows 60",
                "probe_forms.subtitle: the column is not registered",
                "probe_forms: the CHECK probe_forms_note_allowed is not registered",
            ]
        );

        // A member without a field, a field without a member and without a
        // line, and a DTO that takes any member, which has none to name.
        let open = "/api/admin/probe-forms/open";
        let mut registry = known_schema();
        registry.forms[0].declares[0].1.push("subtitle".to_owned());
        registry.forms[0]
            .fields
            .push(Field::text("motto", TEXT_MAX));
        registry
            .others
            .push(other_write(open, "the probe's", members::<OpenRequest>()));
        assert_eq!(
            left_out(&ctx, &registry, &[ROUTE, open], &[line()]).await,
            [
                "probe create, subtitle: the member is not registered",
                "probe create, motto: registered, but no DTO declares it",
                "probe create, motto: tests/fixtures/form_fields.json does not say whether it is \
                 required",
                "POST /api/admin/probe-forms/open, \"\": SHR-10, an unknown member: the DTO takes \
                 any member",
                "probe_forms.note: the column holds 59 characters, the server allows 60",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn whatever_is_registered_and_not_there_is_named() {
    with_app(|_router, ctx| async move {
        create_table(&ctx, STRANGE_SCHEMA).await;
        let gone = "/api/admin/probe-forms/gone";
        let mut registry = known_schema();
        let name = vec!["name".to_owned()];
        registry.others.push(other_write(gone, "", name));
        registry.other_tables.push(("probe_gone", "gone"));
        registry.other_columns.extend([
            ("probe_forms", "gone", "gone"),
            ("probe_forms", "count", "a field is stored in it"),
        ]);
        registry
            .other_checks
            .push(("probe_forms", "probe_forms_gone", "gone"));
        assert_eq!(
            left_out(&ctx, &registry, &[ROUTE], &[line(), edit_line()]).await,
            [
                "POST /api/admin/probe-forms/gone: registered, but the route table has no such \
                 route",
                "POST /api/admin/probe-forms/gone, \"\" name: the member is not registered",
                "POST /api/admin/probe-forms/gone: registered without a reason",
                "tests/fixtures/form_fields.json: no registered form is the edit form of probe",
                "the table probe_gone is registered, but the schema has none",
                "probe_forms.note: the column holds 59 characters, the server allows 60",
                "probe_forms.count: registered as a column that no field is stored in, but one is",
                "probe_forms.gone: registered, but the table has no such column",
                "probe_forms: the CHECK probe_forms_gone is registered, but not there",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn the_columns_and_checks_of_a_link_table_are_compared_too() {
    with_app(|_router, ctx| async move {
        create_table(&ctx, LINK_TABLE).await;
        let mut registry = registry();
        let label = registry.forms[0]
            .fields
            .iter_mut()
            .find(|field| field.path == "items.0.label")
            .expect("the list's item");
        label.home = Home::Rows {
            table: "probe_links",
            column: "label",
        };
        assert_eq!(
            left_out(&ctx, &registry, &[ROUTE], &[line()]).await,
            [
                "probe_links.form_id: the column is not registered",
                "probe_links.place: the column is not registered",
                "probe_links: the CHECK probe_links_form_known is not registered",
                "probe_links: the CHECK probe_links_label_known is not registered",
                "probe_links: the CHECK probe_links_place_in_list is not registered",
            ]
        );

        // The field's own CHECK, one that a refusal of the field names, and
        // the rest with its reason.
        let form = &mut registry.forms[0];
        form.fields = std::mem::take(&mut form.fields)
            .into_iter()
            .map(|field| match field.path {
                "items.0.label" => field.checked_by("probe_links_label_known"),
                _ => field,
            })
            .collect();
        form.refusals.push(Refusal {
            field: "items.0.label",
            set: Vec::new(),
            code: "too_many",
            check: Some("probe_links_place_in_list"),
        });
        registry.other_columns = vec![
            ("probe_links", "form_id", "the record's"),
            ("probe_links", "place", "the server counts it"),
        ];
        registry.other_checks = vec![("probe_links", "probe_links_form_known", "the record's")];
        assert_eq!(
            left_out(&ctx, &registry, &[ROUTE], &[line()]).await,
            Vec::<String>::new()
        );
    })
    .await;
}

/// The probe's registry with what [`STRANGE_SCHEMA`] adds, but for the length
/// of the note.
fn known_schema() -> Registry {
    Registry {
        other_tables: vec![("probe_tags", "the probe's")],
        other_columns: vec![("probe_forms", "subtitle", "the probe's")],
        other_checks: vec![("probe_forms", "probe_forms_note_allowed", "the probe's")],
        ..registry()
    }
}

/// A write at `route` without fields, whose body is empty and whose DTO
/// declares `declared`.
fn other_write(route: &str, reason: &'static str, declared: Vec<String>) -> OtherWrite {
    OtherWrite {
        method: Method::POST,
        route: route.to_owned(),
        reason,
        sent_to: None,
        body: OtherBody::Json {
            encoding: Encoding::Json,
            sample: json!({}),
            declares: vec![("", declared)],
            left_out: &[],
        },
    }
}

#[test]
fn the_members_of_a_dto_are_read_from_its_own_refusal() {
    assert_eq!(
        members::<ProbeRequest>(),
        ["name", "note", "count", "items"]
    );
    assert_eq!(members::<ProbeItem>(), ["label"]);
}

#[test]
fn a_dto_that_takes_any_member_names_none() {
    assert_eq!(members::<OpenRequest>(), Vec::<String>::new());
}
