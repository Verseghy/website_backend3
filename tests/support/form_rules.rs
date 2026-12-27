//! The shared form and validation rules, checked on every write of the admin
//! API (parity SHR-07, SHR-09, SHR-10 and SHR-13; ADR 0004,
//! ADR 0005, ADR 0009).
//!
//! Why it exists: the rules are the same for every resource, but each
//! resource's own tests check them for the fields that its author thought
//! of. A text column that a later slice adds without a limit, or a request
//! DTO without `deny_unknown_fields`, would pass every one of them. Here one
//! engine sends the same requests to every write, and what it knows about a
//! write is a [`Form`] of the [`Registry`]
//! (`tests/requests/admin_form_rules/registry.rs`).
//!
//! **Nothing can be left out of the registry.** [`unregistered`] compares it
//! with what the code and the database have at run time, and names what is
//! missing:
//!
//! - every route of the admin route table that writes;
//! - every member that a request DTO declares, read from the refusal of
//!   serde's derive ([`members`]);
//! - every table of the live schema, and every column and CHECK of a table
//!   that a form writes, the link tables of its lists included.
//!
//! **No list is written twice.** A limit is the constant of the domain module
//! that the server itself checks. Which fields the server requires is in
//! `tests/fixtures/form_fields.json` ([`listed_inputs`]) and nowhere else:
//! this engine proves each line of it on the server, and the admin's tests
//! (`admin/src/resources/form-fields.test.tsx`,
//! `admin/e2e/form-conventions.spec.ts`) hold the required markers to the
//! same lines.
//!
//! **What is sent** ([`deviations`]): the form's valid record, then for each
//! field the cases of its [`Kind`], one request each. A text is sent at its
//! limit, one over it, with every trimmed code point around it, empty, of
//! white space only and with U+0000; a number at the edges of its range and
//! of its column's type; a day and a wall time at the edges of the calendar;
//! an id that no record has. The texts are made of characters outside the
//! Basic Multilingual Plane and of combining marks ([`free_text`]), so a
//! count in UTF-16 units, bytes or letters gives itself away. Then every
//! object of the body, the nested ones too, is sent with one member more. A
//! refusal must be a `422` that names the field, and must write no revision
//! and no activity entry; a stored value is read back from the row. An
//! update's row gets a value again before each empty one: a row that holds
//! nothing already would hide an update that ignores an emptied field.
//!
//! What differs from the rules on purpose is an [`Exception`], with its
//! reason and with what the server does instead, which is checked like a
//! rule: a server error is never excused. One that no longer differs is
//! reported too, so that the list cannot outlive its reasons.
//!
//! The engine is proven on a probe resource whose handler breaks one rule at
//! a time (`tests/requests/admin_form_rules/proof.rs`).

use std::{collections::BTreeSet, fmt};

use axum::http::{
    Method,
    header::{COOKIE, ORIGIN},
};
use axum_test::TestServer;
use backend3::{
    domain::{
        budapest::CHRONO_TZ_LAST_CHANGE_YEAR,
        date_text::{FIRST_YEAR, LAST_YEAR},
        input::is_trimmed,
        session::SessionScope,
        session_cookie::SESSION_COOKIE_NAME,
    },
    models::users,
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{
    ADMIN_ORIGIN, admin_probe::session_token, authz_matrix::fill_path, image_fixture,
    repository_root,
};

/// The columns that every admin record has and only the server sets
/// (ADR 0009, ADR 0011): no form writes them.
const SYSTEM_COLUMNS: [&str; 7] = [
    "id",
    "created_at",
    "updated_at",
    "created_by",
    "updated_by",
    "deleted_at",
    "deleted_by",
];

/// A member that no request DTO declares.
const UNKNOWN_MEMBER: &str = "ismeretlen";

/// The code of a body that serde refuses: it names no field, because serde
/// stops before the server knows one.
const INVALID_BODY: &str = "invalid_body";

/// Which fields the server requires, for both test suites.
const INPUT_LINES: &str = "tests/fixtures/form_fields.json";

/// The expected code of a refusal whose code the rules do not fix.
const ANY_CODE: &str = "";

/// The multipart boundary of the uploads; no body of a test holds it.
const BOUNDARY: &str = "backend3-form-rules";

/// The member of a multipart form's body that stands for its file: any value
/// but `null` sends one. The server reads it from the `file` part.
const FILE_MEMBER: &str = "index_image";

/// The rule that a request tests, for the message of a deviation and for the
/// [`Exception`] of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// The registered valid record is saved.
    Valid,
    /// SHR-13: a value of exactly the limit is stored whole.
    AtLimit,
    /// SHR-13: one character, or one byte, more is refused at the field.
    OverLimit,
    /// SHR-13: U+0000, which a `text` value cannot hold, is refused.
    Nul,
    /// SHR-13: a value at the edge of its range or of the calendar.
    Edge,
    /// SHR-13: a value outside its range, or outside its column's type.
    Outside,
    /// SHR-13: a value that breaks a CHECK of the table is refused before a
    /// statement runs.
    Check,
    /// SHR-09: the white space around a text is not stored.
    Trimmed,
    /// SHR-09: a text of white space only is no text.
    Blank,
    /// SHR-07, SHR-09: an empty value is refused for a required field and
    /// stored as none for an optional one.
    Empty,
    /// SHR-10: a member that the DTO does not declare is refused.
    UnknownMember,
}

impl fmt::Display for Rule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Valid => "the valid record",
            Self::AtLimit => "SHR-13, exactly the limit",
            Self::OverLimit => "SHR-13, one over the limit",
            Self::Nul => "SHR-13, U+0000",
            Self::Edge => "SHR-13, the edge of the range",
            Self::Outside => "SHR-13, outside the range",
            Self::Check => "SHR-13, a CHECK of the table",
            Self::Trimmed => "SHR-09, white space around it",
            Self::Blank => "SHR-09, only white space",
            Self::Empty => "SHR-07/SHR-09, an empty value",
            Self::UnknownMember => "SHR-10, an unknown member",
        })
    }
}

/// How a text field's length is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// Unicode scalar values, as PostgreSQL's `length()` counts them.
    Characters,
    /// Bytes of UTF-8, as a file system counts a name.
    Bytes,
}

/// What a text field takes.
#[derive(Debug, Clone, Copy)]
pub struct Text {
    /// The longest value, in `unit`: the constant that the server checks.
    pub max: usize,
    /// How `max` is counted.
    pub unit: Unit,
    /// A valid value of exactly the given length (in `unit`), different for
    /// each serial number: [`free_text`], or one in the field's own form.
    pub sample: fn(serial: usize, length: usize) -> String,
    /// The code of a value over the limit.
    pub too_long: &'static str,
    /// The code of a value with U+0000.
    pub nul: &'static str,
    /// Why the field is kept as typed instead of trimmed: white space around
    /// it is then refused at the field, never removed without a word. `None`
    /// for a field that is trimmed.
    pub kept_as_typed: Option<&'static str>,
    /// Why no value of the limit's length can be stored, and the code that
    /// refuses it. `None` for a field that stores one.
    pub unreachable_limit: Option<(&'static str, &'static str)>,
}

/// What a field of a form holds, which decides the requests that test it.
#[derive(Debug, Clone, Copy)]
pub enum Kind {
    /// A text with a limit.
    Text(Text),
    /// A `#rrggbb` colour.
    Color,
    /// A whole number of a range.
    Number {
        /// The smallest value.
        min: i64,
        /// The largest value.
        max: i64,
    },
    /// The id of a record; `list` when the field is a list of them.
    Record {
        /// Whether the field is a list of ids.
        list: bool,
    },
    /// One of a fixed set of values, which the DTO reads as an enum.
    Choice,
    /// A set of such values, or of files: an empty one is no value.
    Set,
    /// `true` or `false`; the form always sends one.
    Switch,
    /// A calendar day, stored as its Budapest midnight.
    Day,
    /// A Budapest wall time; `edges` are the first and the last wall times
    /// that leave the record valid.
    WallTime {
        /// The wall times to try.
        edges: &'static [&'static str],
    },
    /// The address of an image that the record has, which the server made
    /// (ADR 0015 §5): any other text is refused; `list` for a list of them.
    Address {
        /// Whether the field is a list of addresses.
        list: bool,
    },
    /// The file part of a multipart form.
    File,
    /// A value that none of the rules may touch, with the reason: a rich-text
    /// body or a password. No value of it may cost a server error.
    AsTyped(&'static str),
}

/// Where a field's value is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Home {
    /// The column of the form's table that the path's first segment names.
    Column,
    /// This column of rows of another table, a row for each item of a list.
    Rows {
        /// The table.
        table: &'static str,
        /// The column that holds the item.
        column: &'static str,
    },
    /// No column, with the reason.
    Nowhere(&'static str),
}

/// One field of a [`Form`].
#[derive(Debug, Clone)]
pub struct Field {
    /// The field's path in the body, segments joined with dots
    /// (`phones.0.number`), as a refusal and `form_fields.json` spell it.
    pub path: &'static str,
    /// What it holds.
    pub kind: Kind,
    /// Where it is stored.
    pub home: Home,
    /// The code of an empty value, for a field that is required.
    pub required: &'static str,
    /// The code of an id that names no live record, for [`Kind::Record`].
    pub unavailable: &'static str,
    /// The CHECKs that the field's own cases would break, of the table that
    /// stores it.
    pub checks: Vec<&'static str>,
}

impl Field {
    /// A field at `path` that holds `kind`, stored in the column that the
    /// path's first segment names.
    pub fn new(path: &'static str, kind: Kind) -> Self {
        Self {
            path,
            kind,
            home: Home::Column,
            required: "field_required",
            unavailable: "field_unavailable_record",
            checks: Vec::new(),
        }
    }

    /// A trimmed text of at most `max` characters, any characters.
    pub fn text(path: &'static str, max: usize) -> Self {
        Self::formatted(path, max, free_text)
    }

    /// A trimmed text of at most `max` characters whose values have a form of
    /// their own, which `sample` makes ([`Text::sample`]).
    pub fn formatted(path: &'static str, max: usize, sample: fn(usize, usize) -> String) -> Self {
        Self::new(
            path,
            Kind::Text(Text {
                max,
                unit: Unit::Characters,
                sample,
                too_long: "field_too_long",
                nul: "field_invalid_character",
                kept_as_typed: None,
                unreachable_limit: None,
            }),
        )
    }

    /// The same field with its [`Text`] changed by `change`; a field of
    /// another kind stays as it is.
    pub fn with_text(mut self, change: impl FnOnce(&mut Text)) -> Self {
        if let Kind::Text(text) = &mut self.kind {
            change(text);
        }
        self
    }

    /// The same field, stored in `home`.
    pub fn stored_in(mut self, home: Home) -> Self {
        self.home = home;
        self
    }

    /// The same field, whose empty value is refused with `code`.
    pub fn required_with(mut self, code: &'static str) -> Self {
        self.required = code;
        self
    }

    /// The same field, where the id of no live record is refused with `code`.
    pub fn unavailable_with(mut self, code: &'static str) -> Self {
        self.unavailable = code;
        self
    }

    /// The same field, whose cases would break the CHECK `name`.
    pub fn checked_by(mut self, name: &'static str) -> Self {
        self.checks.push(name);
        self
    }

    /// The table and the column that store the field; `None` when none does.
    ///
    /// - `own`: the table of the form's own row, if it has one.
    fn place(&self, own: Option<&'static str>) -> Option<(&'static str, &'static str)> {
        match self.home {
            Home::Column => {
                let column = self.path.split('.').next().unwrap_or(self.path);
                own.map(|table| (table, column))
            }
            Home::Rows { table, column } => Some((table, column)),
            Home::Nowhere(_) => None,
        }
    }
}

/// A request of one form alone: values that the server refuses at a field.
#[derive(Debug, Clone)]
pub struct Refusal {
    /// The field that the refusal names.
    pub field: &'static str,
    /// The values to put into the valid body, by path.
    pub set: Vec<(&'static str, Value)>,
    /// The refusal's code.
    pub code: &'static str,
    /// The CHECK that the values would break, if one would, of the table that
    /// stores the field.
    pub check: Option<&'static str>,
}

/// How a form's body is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// As JSON.
    Json,
    /// As a multipart form with the JSON in its part `fields` and a small GIF
    /// in its part `file` ([`FILE_MEMBER`]).
    Multipart,
}

/// Which lines of `form_fields.json` say what the form requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inputs {
    /// The line of this resource, form and state.
    Listed {
        /// The line's `resource`.
        resource: &'static str,
        /// The line's `form`.
        form: &'static str,
        /// The line's `state`, when the form has more than one.
        state: Option<&'static str>,
    },
    /// None, with the reason; the names are the fields the server requires.
    Unlisted {
        /// Why no line of the file is about the write.
        reason: &'static str,
        /// The fields that the server requires.
        required: &'static [&'static str],
    },
}

/// Which row holds what a form saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// The row of the table with the `id` of the answer.
    Answered(&'static str),
    /// This row of the table.
    Of(&'static str, i64),
    /// None: the value is read from the answer, for the reason given.
    None(&'static str),
}

impl Row {
    /// The table, if a table holds it.
    fn table(self) -> Option<&'static str> {
        match self {
            Self::Answered(table) | Self::Of(table, _) => Some(table),
            Self::None(_) => None,
        }
    }
}

/// One write of the admin API whose body holds fields that a person fills in.
pub struct Form {
    /// The resource, for the messages and the exceptions.
    pub resource: &'static str,
    /// The write, for the messages and the exceptions: `create`, `edit`.
    pub write: &'static str,
    /// The route's method.
    pub method: Method,
    /// The route's path as the route table writes it.
    pub route: &'static str,
    /// The path that the request with a serial number is sent to.
    pub path: Box<dyn Fn(usize) -> String>,
    /// A valid body for a serial number: the body of each serial saves, also
    /// after those before it. An update's holds a value in every optional
    /// field, so that an empty one changes the row.
    pub body: Box<dyn Fn(usize) -> Value>,
    /// How the body is sent.
    pub encoding: Encoding,
    /// The path whose answer holds the `version` that an update states
    /// (ADR 0064); `None` for a write that states none.
    pub version: Option<String>,
    /// The row that holds what was saved.
    pub row: Row,
    /// The fields.
    pub fields: Vec<Field>,
    /// What the request DTOs declare: for each object of the body its path
    /// (empty for the body itself) and its [`members`].
    pub declares: Vec<(&'static str, Vec<String>)>,
    /// Which fields the server requires.
    pub inputs: Inputs,
    /// The form's own refusals.
    pub refusals: Vec<Refusal>,
}

/// A write whose body holds no field that the rules are about, or none at
/// all.
pub struct OtherWrite {
    /// The route's method.
    pub method: Method,
    /// The route's path as the route table writes it.
    pub route: String,
    /// Why the write is no [`Form`].
    pub reason: &'static str,
    /// The path to send it to, for a route whose parameters are no ids, and
    /// for a handler that looks its record up before it reads the body;
    /// `None` puts an id that no row has at every parameter.
    pub sent_to: Option<String>,
    /// What it reads.
    pub body: OtherBody,
}

/// What an [`OtherWrite`] reads.
pub enum OtherBody {
    /// No body.
    Nothing,
    /// A file, and no JSON.
    File,
    /// JSON that the handler reads only after something that the account of
    /// these checks does not have: the test file that checks its members.
    CheckedIn(&'static str),
    /// JSON: how it is sent, a body that the DTO reads, what the DTO
    /// declares, and the declared members that the body leaves out.
    Json {
        /// How the body is sent.
        encoding: Encoding,
        /// A body that the DTO reads.
        sample: Value,
        /// As [`Form::declares`].
        declares: Vec<(&'static str, Vec<String>)>,
        /// The members of the body itself that `sample` leaves out.
        left_out: &'static [&'static str],
    },
}

/// What the server does with a request instead of what the rule says.
#[derive(Debug, Clone, Copy)]
pub enum Instead {
    /// It refuses the body as one that cannot be read, and names no field.
    RefusesTheBody,
    /// It saves the record, with the value that this function gives for the
    /// body that was sent.
    Saves(fn(&Value) -> Value),
}

impl Instead {
    /// What the server must do with `body`.
    fn expect(self, body: &Value) -> Expect {
        match self {
            Self::RefusesTheBody => Expect::InvalidBody,
            Self::Saves(value) => Expect::Stored(value(body)),
        }
    }
}

/// A deviation of a field that stays, with its reason. It excuses what it
/// names and nothing else: another answer, a server error above all, is
/// reported as without it.
#[derive(Debug, Clone, Copy)]
pub struct Exception {
    /// The form's resource.
    pub resource: &'static str,
    /// The form's write.
    pub write: &'static str,
    /// The field, as the deviation names it.
    pub field: &'static str,
    /// The rule.
    pub rule: Rule,
    /// What the server does instead.
    pub instead: Instead,
    /// Why it stays.
    pub reason: &'static str,
}

/// A column or a CHECK that no form writes or breaks, with the reason.
pub type Left = (&'static str, &'static str, &'static str);

/// Every write of an admin API and everything it stores.
pub struct Registry {
    /// The writes with fields.
    pub forms: Vec<Form>,
    /// The other writes.
    pub others: Vec<OtherWrite>,
    /// The tables that no form writes: the table and the reason.
    pub other_tables: Vec<(&'static str, &'static str)>,
    /// The columns that no field is stored in, of a table that holds fields:
    /// the table, the column and the reason.
    pub other_columns: Vec<Left>,
    /// The CHECKs of such a table that no request can break: the table, the
    /// CHECK and the reason.
    pub other_checks: Vec<Left>,
    /// The deviations that stay.
    pub exceptions: Vec<Exception>,
}

/// A request that did not do what a rule says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Deviation {
    resource: &'static str,
    write: &'static str,
    field: String,
    rule: Rule,
    found: String,
}

impl fmt::Display for Deviation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} {}, {}: {}: {}",
            self.resource, self.write, self.field, self.rule, self.found
        )
    }
}

/// What the server must do with a request.
#[derive(Debug, Clone, PartialEq)]
enum Expect {
    /// Save it, with this value in the case's field.
    Stored(Value),
    /// Save it with this value, or refuse it at the field.
    StoredOrRefused(Value),
    /// Save the list at this path as this value: an empty item is no item,
    /// and the others stay.
    WithoutItem(String, Value),
    /// Save it.
    Saved,
    /// Refuse it at the field with this code, and the limit in `params`.
    Refused(&'static str, Option<usize>),
    /// Refuse it as a body that cannot be read.
    InvalidBody,
    /// Anything but a server error.
    NoServerError,
}

/// One request of a field.
struct Case {
    rule: Rule,
    /// The value of the field.
    value: Value,
    expect: Expect,
}

/// An answer of the server.
pub struct Answer {
    /// Its status.
    pub status: u16,
    /// Its JSON; `null` for an answer without one.
    pub body: Value,
}

impl Answer {
    /// Whether the write was accepted.
    pub fn is_saved(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The answer in a message: its status, and a refusal's code and field.
    pub fn words(&self) -> String {
        if self.is_saved() {
            return "it was saved".to_owned();
        }
        let field = self.body["field"].as_str().unwrap_or("no field");
        let error = self.body["error"].as_str().unwrap_or("no code");
        format!("{} {error} at {field}", self.status)
    }

    /// Whether it is a `422` at `field` with `code`, or with any code for
    /// [`ANY_CODE`].
    fn is_refused_at(&self, field: &Field, code: &str) -> bool {
        self.status == 422
            && self.body["field"] == field.path
            && (code == ANY_CODE || self.body["error"] == code)
    }

    /// Whether it is the `422` of a body that serde refused.
    fn is_invalid_body(&self) -> bool {
        self.status == 422 && self.body["error"] == INVALID_BODY
    }
}

/// The server under test and the account that calls it.
pub struct Bench<'a> {
    /// The server.
    pub server: &'a TestServer,
    /// Its context, for the database and the session key.
    pub ctx: &'a AppContext,
    /// The id of an account that may call every write.
    pub user_id: i64,
}

/// The members that the request DTO `T` declares, in its order, read from
/// the message with which serde's derive refuses another one; none for a `T`
/// that takes any member, which [`unregistered`] reports.
pub fn members<T: DeserializeOwned>() -> Vec<String> {
    let probe = json!({ UNKNOWN_MEMBER: null });
    let refusal = match serde_json::from_value::<T>(probe) {
        Ok(_) => String::new(),
        Err(error) => error.to_string(),
    };
    if !refusal.starts_with("unknown field") {
        return Vec::new();
    }
    // "unknown field `x`, expected one of `a`, `b`": the names stand at the
    // odd places between the back-ticks, the first of them the probe's own.
    refusal
        .split('`')
        .skip(1)
        .step_by(2)
        .skip(1)
        .map(str::to_owned)
        .collect()
}

/// A text of `length` characters that begins and ends with no white space:
/// the serial number, then letters of one to four bytes and a combining
/// mark, so that characters, bytes, UTF-16 units and visible letters all
/// count differently.
///
/// - `serial`: makes the text different from every other one.
/// - `length`: the number of characters, at least the serial's digits.
pub fn free_text(serial: usize, length: usize) -> String {
    const LETTERS: [char; 6] = ['Á', '𝒜', 'e', '\u{301}', '😀', 'x'];
    serial
        .to_string()
        .chars()
        .chain(LETTERS.into_iter().cycle())
        .take(length)
        .collect()
}

/// Every code point that the shared trim removes, in order.
fn trimmed_code_points() -> String {
    ('\0'..=char::MAX).filter(|c| is_trimmed(*c)).collect()
}

/// One line of `tests/fixtures/form_fields.json`: what a form of the admin
/// shows in one state, by whether the server takes an empty value.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputLine {
    /// The resource, as ra-core names it.
    pub resource: String,
    /// The form: `create` or `edit`.
    pub form: String,
    /// The state of a form whose required fields depend on a value.
    pub state: Option<String>,
    /// The fields that the server refuses when they are empty.
    pub required: Vec<String>,
    /// The fields that the server stores as none when they are empty.
    pub optional: Vec<String>,
    /// The fields that always hold a value.
    pub switches: Vec<String>,
}

/// The lines of `tests/fixtures/form_fields.json`.
///
/// # Panics
///
/// When the file cannot be read.
pub fn listed_inputs() -> Vec<InputLine> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        #[serde(rename = "description")]
        _description: String,
        forms: Vec<InputLine>,
    }
    let path = repository_root().join(INPUT_LINES);
    let bytes = std::fs::read(&path).expect(INPUT_LINES);
    let file: File = serde_json::from_slice(&bytes).expect(INPUT_LINES);
    file.forms
}

/// What the server does with an empty value of a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Emptiness {
    Required,
    Optional,
    Switch,
}

impl Form {
    /// The form in a message.
    fn name(&self) -> String {
        format!("{} {}", self.resource, self.write)
    }

    /// The form's line of `lines`; `None` without one.
    fn line<'l>(&self, lines: &'l [InputLine]) -> Option<&'l InputLine> {
        let Inputs::Listed {
            resource,
            form,
            state,
        } = self.inputs
        else {
            return None;
        };
        lines.iter().find(|line| {
            line.resource == resource && line.form == form && line.state.as_deref() == state
        })
    }

    /// What the server does with an empty `path`, or `None` when nothing
    /// says so.
    fn emptiness(&self, path: &str, lines: &[InputLine]) -> Option<Emptiness> {
        let holds = |names: &[String]| names.iter().any(|name| name == path);
        match self.inputs {
            Inputs::Unlisted { required, .. } => Some(if required.contains(&path) {
                Emptiness::Required
            } else {
                Emptiness::Optional
            }),
            Inputs::Listed { .. } => {
                let line = self.line(lines)?;
                if holds(&line.required) {
                    Some(Emptiness::Required)
                } else if holds(&line.optional) {
                    Some(Emptiness::Optional)
                } else if holds(&line.switches) {
                    Some(Emptiness::Switch)
                } else {
                    None
                }
            }
        }
    }
}

/// A [`Case`] of its parts.
fn case(rule: Rule, value: Value, expect: Expect) -> Case {
    Case {
        rule,
        value,
        expect,
    }
}

/// The cases of `field`, whose texts carry `serial`.
///
/// - `field`: the field.
/// - `emptiness`: what the server does with an empty value of it.
/// - `serial`: a number that no request before had.
fn cases(field: &Field, emptiness: Emptiness, serial: usize) -> Vec<Case> {
    let mut cases = empty_cases(field, emptiness);
    let outside = |value| case(Rule::Outside, value, Expect::InvalidBody);
    cases.extend(match field.kind {
        Kind::Text(text) => text_cases(&text, serial),
        Kind::Color => color_cases(),
        Kind::Number { min, max } => number_cases(min, max),
        Kind::Record { list } => record_cases(list, field.unavailable),
        Kind::Choice => vec![outside(json!("nincs ilyen"))],
        Kind::Set => vec![outside(json!(["nincs ilyen"]))],
        Kind::Switch => vec![outside(json!("igen"))],
        Kind::Day => day_cases(),
        Kind::WallTime { edges } => wall_time_cases(edges),
        Kind::Address { list } => address_cases(list, serial),
        Kind::File => Vec::new(),
        Kind::AsTyped(_) => vec![
            case(
                Rule::Nul,
                json!(format!("<p>{serial}\0</p>")),
                Expect::NoServerError,
            ),
            case(
                Rule::OverLimit,
                json!(free_text(serial, 10_000)),
                Expect::NoServerError,
            ),
        ],
    });
    cases
}

/// The cases of a [`Kind::Color`], apart from the empty ones.
fn color_cases() -> Vec<Case> {
    // Not the colour of the valid bodies, which an update's row holds already.
    let mut cases = vec![case(
        Rule::Trimmed,
        json!("\u{feff} #43A047\u{a0}\n"),
        Expect::Stored(json!("#43A047")),
    )];
    for value in ["#1E88E", "#1E88E55", "#1E88EG", "#1E88E5\0", "kék"] {
        let expect = Expect::Refused("field_invalid_color", None);
        cases.push(case(Rule::Check, json!(value), expect));
    }
    cases
}

/// The cases of a [`Kind::Number`] of `min` to `max`, apart from the empty
/// ones.
fn number_cases(min: i64, max: i64) -> Vec<Case> {
    let mut cases = Vec::new();
    for value in [min, max] {
        cases.push(case(Rule::Edge, json!(value), Expect::Stored(json!(value))));
    }
    // Past the range, past the column's `integer` and at the ends of what
    // the DTO can hold.
    for value in [
        min - 1,
        max + 1,
        i64::from(i32::MAX) + 1,
        i64::MIN,
        i64::MAX,
    ] {
        let expect = Expect::Refused("field_out_of_range", None);
        cases.push(case(Rule::Outside, json!(value), expect));
    }
    for value in [json!(i64::MAX.unsigned_abs() + 1), json!(1.5)] {
        cases.push(case(Rule::Outside, value, Expect::InvalidBody));
    }
    cases
}

/// The cases of a [`Kind::Record`], apart from the empty ones.
///
/// - `list`: whether the field is a list of ids.
/// - `unavailable`: the code of an id that names no live record.
fn record_cases(list: bool, unavailable: &'static str) -> Vec<Case> {
    let sent = |id: Value| if list { json!([id]) } else { id };
    let mut cases = Vec::new();
    for id in [0, -1, i64::from(i32::MAX) + 1, i64::MIN, i64::MAX] {
        let expect = Expect::Refused(unavailable, None);
        cases.push(case(Rule::Outside, sent(json!(id)), expect));
    }
    let beyond = json!(i64::MAX.unsigned_abs() + 1);
    cases.push(case(Rule::Outside, sent(beyond), Expect::InvalidBody));
    cases
}

/// The cases of a [`Kind::Day`], apart from the empty ones.
fn day_cases() -> Vec<Case> {
    let last = format!("{CHRONO_TZ_LAST_CHANGE_YEAR}-12-31");
    let after = format!("{}-01-01", CHRONO_TZ_LAST_CHANGE_YEAR + 1);
    let mut cases = vec![
        case(Rule::Edge, json!(last), Expect::Stored(json!(last))),
        case(
            Rule::Outside,
            json!(after),
            Expect::Refused("field_invalid_day", None),
        ),
    ];
    for day in [
        format!("{FIRST_YEAR:04}-01-01"),
        format!("{LAST_YEAR}-12-31"),
    ] {
        let expect = Expect::StoredOrRefused(json!(day));
        cases.push(case(Rule::Edge, json!(day), expect));
    }
    for day in ["2026-02-30", "0000-01-01", "+10000-01-01"] {
        cases.push(case(Rule::Outside, json!(day), Expect::InvalidBody));
    }
    cases
}

/// The cases of a [`Kind::WallTime`] with these `edges`, apart from the empty
/// ones.
fn wall_time_cases(edges: &[&str]) -> Vec<Case> {
    let mut cases = Vec::new();
    for time in edges {
        let expect = Expect::StoredOrRefused(json!(time));
        cases.push(case(Rule::Edge, json!(time), expect));
    }
    for time in ["2026-02-30 08:00:00", "+10000-01-01 00:00:00", "holnap"] {
        cases.push(case(Rule::Outside, json!(time), Expect::InvalidBody));
    }
    cases
}

/// The cases of a [`Kind::Address`], apart from the empty ones.
///
/// - `list`: whether the field is a list of addresses.
/// - `serial`: a number that no request before had.
fn address_cases(list: bool, serial: usize) -> Vec<Case> {
    [
        (Rule::Outside, "/storage/nincs-ilyen.gif".to_owned()),
        (Rule::Nul, "/storage/a\0.gif".to_owned()),
        (Rule::OverLimit, free_text(serial, 10_000)),
    ]
    .into_iter()
    .map(|(rule, address)| {
        let sent = if list {
            json!([address])
        } else {
            json!(address)
        };
        case(rule, sent, Expect::Refused("field_unknown_image", None))
    })
    .collect()
}

/// The cases of an empty value of `field`.
fn empty_cases(field: &Field, emptiness: Emptiness) -> Vec<Case> {
    let null = (Rule::Empty, Value::Null);
    let blank = || {
        vec![
            (Rule::Empty, json!("")),
            (Rule::Blank, json!(trimmed_code_points())),
        ]
    };
    let empty = match (field.kind, emptiness) {
        // `null` is no text at all: a member that is always there has it
        // only where no value is allowed.
        (Kind::Text(_), Emptiness::Optional) => {
            let mut values = blank();
            values.push(null);
            values
        }
        (Kind::Text(_) | Kind::Color, _) => blank(),
        (Kind::Set | Kind::Record { list: true } | Kind::Address { list: true }, _) => {
            vec![(Rule::Empty, json!([]))]
        }
        (Kind::AsTyped(_), _) => vec![(Rule::Empty, json!(""))],
        _ => vec![null],
    };
    empty
        .into_iter()
        .map(|(rule, value)| Case {
            rule,
            expect: match (emptiness, field.kind) {
                (Emptiness::Required, _) => Expect::Refused(field.required, None),
                (Emptiness::Switch, _) => Expect::InvalidBody,
                (Emptiness::Optional, Kind::AsTyped(_)) => match field.home {
                    Home::Nowhere(_) => Expect::Saved,
                    // A body's column holds the empty body
                    // (`backend3::models::content`).
                    _ => Expect::Stored(value.clone()),
                },
                (Emptiness::Optional, _) => Expect::Stored(match &value {
                    Value::Array(_) => value.clone(),
                    _ => Value::Null,
                }),
            },
            value,
        })
        .collect()
}

/// The cases of a [`Text`], apart from the empty ones.
fn text_cases(text: &Text, serial: usize) -> Vec<Case> {
    let at_limit = (text.sample)(serial, text.max);
    let length = match text.unit {
        Unit::Characters => at_limit.chars().count(),
        Unit::Bytes => at_limit.len(),
    };
    assert_eq!(length, text.max, "the sample of {at_limit:?}");
    // One character more at the end, so that a cut text would be the one
    // before, and nothing but the length is wrong.
    let over = (text.sample)(serial, text.max + 1);
    let short = (text.sample)(serial, text.max.min(40));
    let around = trimmed_code_points();
    let nul = format!("{}\0{}", &short[..1], &short[1..]);
    vec![
        Case {
            rule: Rule::AtLimit,
            expect: match text.unreachable_limit {
                None => Expect::Stored(json!(at_limit)),
                Some((_, code)) => Expect::Refused(code, None),
            },
            value: json!(at_limit),
        },
        Case {
            rule: Rule::OverLimit,
            value: json!(over),
            expect: Expect::Refused(text.too_long, Some(text.max)),
        },
        Case {
            rule: Rule::Trimmed,
            value: json!(format!("{around}{short}{around}")),
            expect: match text.kept_as_typed {
                None => Expect::Stored(json!(short)),
                Some(_) => Expect::Refused(ANY_CODE, None),
            },
        },
        Case {
            rule: Rule::Nul,
            value: json!(nul),
            expect: Expect::Refused(text.nul, None),
        },
    ]
}

/// Puts `value` at `path` of `body`, whose object there exists.
///
/// - `body`: the body.
/// - `path`: the dotted path.
/// - `value`: the value.
fn put(body: &mut Value, path: &str, value: Value) {
    let (parent, member) = path.rsplit_once('.').unwrap_or(("", path));
    match body.pointer_mut(&pointer(parent)) {
        Some(Value::Object(members)) => {
            members.insert(member.to_owned(), value);
        }
        Some(Value::Array(items)) => {
            let index: usize = member.parse().expect("the index of a list item");
            items[index] = value;
        }
        _ => panic!("the valid body has no object at {parent:?} for {path}"),
    }
}

/// The path of the list whose item is at `path`, for a path that ends in a
/// number.
fn list_of(path: &str) -> Option<(&str, usize)> {
    let (list, item) = path.rsplit_once('.')?;
    Some((list, item.parse().ok()?))
}

/// The list of `body` that the item at `path` belongs to, by its path, without
/// that item; `None` for a field that is no item of a list.
///
/// - `body`: the body.
/// - `path`: the field's path.
fn without_item(body: &Value, path: &str) -> Option<(String, Value)> {
    let (list, index) = list_of(path)?;
    let mut items = body.pointer(&pointer(list))?.as_array()?.clone();
    items.remove(index);
    Some((list.to_owned(), Value::Array(items)))
}

/// The JSON pointer of a dotted path; empty for the empty path.
fn pointer(path: &str) -> String {
    if path.is_empty() {
        String::new()
    } else {
        format!("/{}", path.replace('.', "/"))
    }
}

/// The dotted paths of every object of `value`, itself included as the empty
/// path.
///
/// - `value`: the value.
/// - `path`: its own path.
fn objects(value: &Value, path: &str) -> Vec<String> {
    let below = |name: &str| {
        if path.is_empty() {
            name.to_owned()
        } else {
            format!("{path}.{name}")
        }
    };
    match value {
        Value::Object(members) => std::iter::once(path.to_owned())
            .chain(
                members
                    .iter()
                    .flat_map(|(name, value)| objects(value, &below(name))),
            )
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .flat_map(|(index, item)| objects(item, &below(&index.to_string())))
            .collect(),
        _ => Vec::new(),
    }
}

/// The dotted paths of every text and number of `value`.
///
/// - `value`: the value.
/// - `path`: its own path.
fn leaves(value: &Value, path: &str) -> Vec<String> {
    let below = |name: String| {
        if path.is_empty() {
            name
        } else {
            format!("{path}.{name}")
        }
    };
    match value {
        Value::Object(members) => members
            .iter()
            .flat_map(|(name, value)| leaves(value, &below(name.clone())))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .flat_map(|(index, item)| leaves(item, &below(index.to_string())))
            .collect(),
        Value::String(_) | Value::Number(_) => vec![path.to_owned()],
        _ => Vec::new(),
    }
}

/// The multipart form of `body`, whose [`FILE_MEMBER`] says whether it has a
/// file. A `null` body has no fields: the form is the file alone.
fn multipart(body: &Value) -> Vec<u8> {
    let mut fields = body.clone();
    let file = fields
        .as_object_mut()
        .and_then(|members| members.remove(FILE_MEMBER));
    let mut form = Vec::new();
    if !fields.is_null() {
        let head = "Content-Disposition: form-data; name=\"fields\"";
        form.extend(format!("--{BOUNDARY}\r\n{head}\r\n\r\n{fields}\r\n").into_bytes());
    }
    if file != Some(Value::Null) {
        form.extend(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; \
                 filename=\"kep.gif\"\r\nContent-Type: image/gif\r\n\r\n"
            )
            .into_bytes(),
        );
        form.extend(image_fixture("gif/still.gif"));
        form.extend(b"\r\n");
    }
    form.extend(format!("--{BOUNDARY}--\r\n").into_bytes());
    form
}

impl Bench<'_> {
    /// Creates a record for a form to edit or to name, and returns its id.
    ///
    /// - `path`: the path of the create.
    /// - `encoding`: how its body is sent.
    /// - `body`: a valid body.
    ///
    /// # Panics
    ///
    /// When the server refuses it.
    pub async fn create(&self, path: &str, encoding: Encoding, body: &Value) -> i64 {
        let answer = self.send(&Method::POST, path, encoding, body).await;
        assert!(answer.is_saved(), "{path}: {}: {body}", answer.words());
        answer.body["id"].as_i64().expect("the new record's id")
    }

    /// The JSON that the server answers for `path`.
    ///
    /// # Panics
    ///
    /// When it refuses.
    pub async fn read(&self, path: &str) -> Value {
        let nothing = Value::Null;
        let answer = self
            .send(&Method::GET, path, Encoding::Json, &nothing)
            .await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.words());
        answer.body
    }

    /// Sends `body` as the account, from the admin's origin.
    ///
    /// - `method`, `path`: the request; a `GET` sends no body.
    /// - `encoding`, `body`: how the body is sent, and what it holds.
    ///
    /// The account is read again and its session signed again for every
    /// request, because a new own address ends the account's other sessions
    /// (ADR 0006).
    pub async fn send(
        &self,
        method: &Method,
        path: &str,
        encoding: Encoding,
        body: &Value,
    ) -> Answer {
        let user = users::Entity::find_by_id(self.user_id)
            .one(&self.ctx.db)
            .await
            .expect("read the account")
            .expect("the account");
        let token = session_token(self.ctx, &user, SessionScope::Admin);
        let request = self
            .server
            .method(method.clone(), path)
            .add_header(ORIGIN, ADMIN_ORIGIN)
            .add_header(COOKIE, format!("{SESSION_COOKIE_NAME}={token}"));
        let response = match encoding {
            _ if method == Method::GET => request.await,
            Encoding::Json => request.json(body).await,
            Encoding::Multipart => {
                request
                    .bytes(multipart(body).into())
                    .content_type(&format!("multipart/form-data; boundary={BOUNDARY}"))
                    .await
            }
        };
        Answer {
            status: response.status_code().as_u16(),
            body: serde_json::from_slice(response.as_bytes()).unwrap_or(Value::Null),
        }
    }

    /// Saves the valid body of `serial`, so that `field` holds a value again,
    /// and returns what is wrong when it then holds none, or another one.
    ///
    /// - `form`, `field`: the update and the field that is emptied next.
    /// - `serial`: a number that no request before had.
    async fn refill(&self, form: &Form, field: &Field, serial: usize) -> Option<String> {
        let body = (form.body)(serial);
        let sent = body.pointer(&pointer(field.path)).unwrap_or(&Value::Null);
        let sent = sent.clone();
        if is_nothing(&sent) {
            let words = "the update's valid body has no value there, so an empty one would \
                         change nothing";
            return Some(words.to_owned());
        }
        let answer = self.save(form, serial, body).await;
        let expect = Expect::Stored(sent);
        self.verdict(form, field, &expect, &answer, false).await
    }

    /// Sends `body` to the write of `form` for `serial`, with the version
    /// that is stored now when the write states one.
    async fn save(&self, form: &Form, serial: usize, mut body: Value) -> Answer {
        if let Some(read) = &form.version {
            put(
                &mut body,
                "version",
                self.read(read).await["version"].clone(),
            );
        }
        let path = (form.path)(serial);
        self.send(&form.method, &path, form.encoding, &body).await
    }

    /// The number of revisions and activity entries, which every write that
    /// saves something adds to.
    async fn history(&self) -> i64 {
        let sql = "SELECT (SELECT count(*) FROM revisions) + (SELECT count(*) FROM activity_log)";
        self.value(sql).await
    }

    /// The one value that `sql` selects.
    async fn value<T: sea_orm::TryGetable>(&self, sql: &str) -> T {
        self.ctx
            .db
            .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"))
            .unwrap_or_else(|| panic!("{sql}: no row"))
            .try_get_by_index(0)
            .unwrap_or_else(|error| panic!("{sql}: {error}"))
    }

    /// The texts that `sql` selects, each row's columns.
    async fn rows<const N: usize>(&self, sql: &str) -> Vec<[String; N]> {
        let rows = self
            .ctx
            .db
            .query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        rows.iter()
            .map(|row| {
                std::array::from_fn(|index| {
                    row.try_get_by_index(index)
                        .unwrap_or_else(|error| panic!("{sql}: {error}"))
                })
            })
            .collect()
    }

    /// What `field` of `form` holds after `answer`, in the row and in the
    /// answer, or what is wrong with it.
    ///
    /// A text is read from the row, where a cut or untrimmed one shows, and
    /// so is a body, which no answer holds; what the row holds in a form of
    /// its own (a day's instant, an enum's number, another table's rows) from
    /// the answer, which the server reads from the row.
    async fn stored(&self, form: &Form, field: &Field, answer: &Answer) -> Option<Value> {
        let in_row = matches!(
            field.kind,
            Kind::Text(_) | Kind::Color | Kind::Number { .. } | Kind::AsTyped(_)
        ) && field.home == Home::Column;
        let row = match form.row {
            Row::Answered(table) if in_row => Some((table, answer.body["id"].as_i64()?)),
            Row::Of(table, id) if in_row => Some((table, id)),
            _ => None,
        };
        let holder = match row {
            Some((table, id)) => {
                let sql = format!("SELECT to_jsonb(row) FROM {table} row WHERE row.id = {id}");
                self.value(&sql).await
            }
            None => answer.body.clone(),
        };
        holder.pointer(&pointer(field.path)).cloned()
    }

    /// What is wrong with the answer of a case, or `None`.
    ///
    /// - `form`, `field`: what was sent.
    /// - `expect`: what the server must do.
    /// - `answer`: what it answered.
    /// - `wrote`: whether it wrote a revision or an activity entry.
    async fn verdict(
        &self,
        form: &Form,
        field: &Field,
        expect: &Expect,
        answer: &Answer,
        wrote: bool,
    ) -> Option<String> {
        if answer.status >= 500 {
            return Some(format!("a server error: {}", answer.words()));
        }
        // A password that is not the account's own is recorded on purpose
        // (ADR 0006), and nothing else refuses a value that is kept as typed.
        if !answer.is_saved() && wrote && *expect != Expect::NoServerError {
            return Some(format!(
                "refused, but something was written: {}",
                answer.words()
            ));
        }
        match expect {
            Expect::NoServerError => None,
            Expect::Saved => (!answer.is_saved()).then(|| answer.words()),
            Expect::InvalidBody => {
                let words = || format!("not refused as an unreadable body: {}", answer.words());
                (!answer.is_invalid_body()).then(words)
            }
            Expect::StoredOrRefused(_) if answer.is_refused_at(field, ANY_CODE) => None,
            Expect::Stored(value) | Expect::StoredOrRefused(value) => {
                if !answer.is_saved() {
                    return Some(answer.words());
                }
                let stored = self.stored(form, field, answer).await;
                // A list's item leaves out the member that holds nothing.
                let stored = stored.unwrap_or(Value::Null);
                (stored != *value).then(|| {
                    format!(
                        "expected {}, stored {}",
                        shortened(value),
                        shortened(&stored)
                    )
                })
            }
            Expect::WithoutItem(list, value) => {
                let stored = answer.body.pointer(&pointer(list));
                (stored != Some(value)).then(|| {
                    let stored = stored.unwrap_or(&Value::Null);
                    format!(
                        "expected {}, stored {}",
                        shortened(value),
                        shortened(stored)
                    )
                })
            }
            Expect::Refused(code, max) => {
                if !answer.is_refused_at(field, code) {
                    return Some(format!("not refused at the field: {}", answer.words()));
                }
                let named = &answer.body["params"]["max"];
                max.filter(|max| *named != json!(max))
                    .map(|max| format!("the refusal names {named} as its limit, not {max}"))
            }
        }
    }
}

/// Whether `value` is what an optional field holds when it is empty.
fn is_nothing(value: &Value) -> bool {
    [Value::Null, json!(""), json!([])].contains(value)
}

/// `value` as JSON, cut in the middle of a message.
fn shortened(value: &Value) -> String {
    const SHOWN: usize = 60;
    let text = value.to_string();
    let length = text.chars().count();
    if length <= SHOWN {
        return text;
    }
    let start: String = text.chars().take(SHOWN).collect();
    format!("{start}… ({length} characters)")
}

/// Sends every case of every form of `registry` and returns what did not do
/// what the rules say, or what its exception says instead, a line each, and
/// the exceptions that are none.
///
/// - `bench`: the server and the account.
/// - `registry`: the writes.
/// - `lines`: which fields the server requires ([`listed_inputs`]).
pub async fn deviations(
    bench: &Bench<'_>,
    registry: &Registry,
    lines: &[InputLine],
) -> Vec<String> {
    let mut pass = Pass {
        bench,
        exceptions: &registry.exceptions,
        lines,
        serial: 1000,
        history: bench.history().await,
        needed: BTreeSet::new(),
        found: Vec::new(),
    };
    for form in &registry.forms {
        pass.form(form).await;
    }
    for write in &registry.others {
        pass.found.extend(other_deviations(bench, write).await);
    }
    let mut report: Vec<String> = pass.found.iter().map(Deviation::to_string).collect();
    for (index, exception) in registry.exceptions.iter().enumerate() {
        if !pass.needed.contains(&index) {
            report.push(format!(
                "{} {}, {}: {}: the exception is no longer needed: {}",
                exception.resource,
                exception.write,
                exception.field,
                exception.rule,
                exception.reason
            ));
        }
    }
    report
}

/// One run over the forms of a registry.
struct Pass<'a> {
    /// The server and the account.
    bench: &'a Bench<'a>,
    /// The deviations that stay.
    exceptions: &'a [Exception],
    /// Which fields the server requires.
    lines: &'a [InputLine],
    /// The last serial number. Every request has one of its own, so no unique
    /// name, address or day is sent twice.
    serial: usize,
    /// The revisions and activity entries so far ([`Bench::history`]).
    history: i64,
    /// The exceptions that a request needed, by their place in the registry.
    needed: BTreeSet<usize>,
    /// What did not do what it must.
    found: Vec<Deviation>,
}

impl Pass<'_> {
    /// A serial number that no request before had.
    fn next(&mut self) -> usize {
        self.serial += 1;
        self.serial
    }

    /// Notes that `field` of `form` broke `rule`, once for the same words.
    fn note(&mut self, form: &Form, field: &str, rule: Rule, found: String) {
        let deviation = Deviation {
            resource: form.resource,
            write: form.write,
            field: field.to_owned(),
            rule,
            found,
        };
        if !self.found.contains(&deviation) {
            self.found.push(deviation);
        }
    }

    /// Sends `body` to the write of `form` for `serial`, and returns the
    /// answer and whether the server wrote a revision or an activity entry.
    async fn send(&mut self, form: &Form, serial: usize, body: Value) -> (Answer, bool) {
        let answer = self.bench.save(form, serial, body).await;
        let before = std::mem::replace(&mut self.history, self.bench.history().await);
        (answer, self.history != before)
    }

    /// Every request of one form.
    async fn form(&mut self, form: &Form) {
        let serial = self.next();
        let valid = (form.body)(serial);
        let (answer, _) = self.send(form, serial, valid.clone()).await;
        if !answer.is_saved() {
            // Nothing else about the form can be told.
            self.note(form, "the body", Rule::Valid, answer.words());
            return;
        }
        for field in &form.fields {
            // `unregistered` reports a field without a line.
            if let Some(emptiness) = form.emptiness(field.path, self.lines) {
                let serial = self.next();
                for case in cases(field, emptiness, serial) {
                    self.case(form, field, emptiness, case).await;
                }
            }
        }
        for refusal in &form.refusals {
            self.refusal(form, refusal).await;
        }
        for object in objects(&valid, "") {
            let serial = self.next();
            let mut body = (form.body)(serial);
            put(&mut body, &member_of(&object), json!(1));
            let (answer, _) = self.send(form, serial, body).await;
            if !answer.is_invalid_body() {
                let member = member_of(&object);
                self.note(form, &member, Rule::UnknownMember, answer.words());
            }
        }
    }

    /// One request of a field.
    ///
    /// - `form`, `field`: what is sent.
    /// - `emptiness`: what the server does with an empty value of the field.
    /// - `case`: the value, and what the rules say about it.
    async fn case(&mut self, form: &Form, field: &Field, emptiness: Emptiness, case: Case) {
        // An update writes the same row again: without a value in it, an empty
        // one that the server ignores would look like one that it stored.
        let clears = emptiness == Emptiness::Optional
            && matches!(case.rule, Rule::Empty | Rule::Blank)
            && matches!(form.row, Row::Of(..))
            && !matches!(field.home, Home::Nowhere(_));
        if clears {
            let serial = self.next();
            let wrong = self.bench.refill(form, field, serial).await;
            self.history = self.bench.history().await;
            if let Some(words) = wrong {
                self.note(form, field.path, Rule::Valid, words);
            }
        }

        let serial = self.next();
        let mut body = (form.body)(serial);
        let expect = match without_item(&body, field.path) {
            Some((list, rest)) if case.expect == Expect::Stored(Value::Null) => {
                Expect::WithoutItem(list, rest)
            }
            _ => case.expect,
        };
        put(&mut body, field.path, case.value);
        let exception = self.exceptions.iter().position(|exception| {
            exception.resource == form.resource
                && exception.write == form.write
                && exception.field == field.path
                && exception.rule == case.rule
        });
        let instead = exception.map(|index| (index, self.exceptions[index].instead.expect(&body)));

        let bench = self.bench;
        let (answer, wrote) = self.send(form, serial, body).await;
        let verdict = bench.verdict(form, field, &expect, &answer, wrote).await;
        let found = match (verdict, instead) {
            (Some(_), Some((index, expect))) => {
                self.needed.insert(index);
                let verdict = bench.verdict(form, field, &expect, &answer, wrote).await;
                verdict.map(|words| format!("{words}, which its exception does not excuse"))
            }
            (verdict, _) => verdict,
        };
        if let Some(words) = found {
            self.note(form, field.path, case.rule, words);
        }
    }

    /// One refusal of the form's own.
    async fn refusal(&mut self, form: &Form, refusal: &Refusal) {
        let serial = self.next();
        let mut body = (form.body)(serial);
        for (path, value) in &refusal.set {
            put(&mut body, path, value.clone());
        }
        let bench = self.bench;
        let (answer, wrote) = self.send(form, serial, body).await;
        let field = Field::new(refusal.field, Kind::Choice);
        let expect = Expect::Refused(refusal.code, None);
        let verdict = bench.verdict(form, &field, &expect, &answer, wrote).await;
        if let Some(words) = verdict {
            self.note(form, refusal.field, Rule::Check, words);
        }
    }
}

/// The path of [`UNKNOWN_MEMBER`] in the object at `object`.
fn member_of(object: &str) -> String {
    if object.is_empty() {
        UNKNOWN_MEMBER.to_owned()
    } else {
        format!("{object}.{UNKNOWN_MEMBER}")
    }
}

/// The deviations of a write without fields: an unknown member of its body
/// that is taken, and a value that costs a server error.
async fn other_deviations(bench: &Bench<'_>, write: &OtherWrite) -> Vec<Deviation> {
    let OtherBody::Json {
        encoding, sample, ..
    } = &write.body
    else {
        return Vec::new();
    };
    // A leaked name would live as long as the test's process, which is what
    // the message needs; the registry's own names are constants.
    let deviation = |field: String, rule, found| Deviation {
        resource: "the write",
        write: String::leak(format!("{} {}", write.method, write.route)),
        field,
        rule,
        found,
    };
    let path = write
        .sent_to
        .clone()
        .unwrap_or_else(|| fill_path(&write.route));
    let mut found = Vec::new();
    let answer = bench.send(&write.method, &path, *encoding, sample).await;
    if answer.is_invalid_body() || answer.status >= 500 {
        found.push(deviation(
            "the body".to_owned(),
            Rule::Valid,
            answer.words(),
        ));
        return found;
    }
    for object in objects(sample, "") {
        let mut body = sample.clone();
        put(&mut body, &member_of(&object), json!(1));
        let answer = bench.send(&write.method, &path, *encoding, &body).await;
        if !answer.is_invalid_body() {
            found.push(deviation(
                member_of(&object),
                Rule::UnknownMember,
                answer.words(),
            ));
        }
    }
    for leaf in leaves(sample, "") {
        for (rule, value) in [
            (Rule::Nul, json!("a\0b")),
            (Rule::OverLimit, json!(free_text(1, 10_000))),
            (Rule::Outside, json!(i64::MAX)),
            (Rule::Outside, json!(i64::MIN)),
        ] {
            let mut body = sample.clone();
            let sent = body.pointer(&pointer(&leaf)).expect("the leaf");
            if sent.is_string() != value.is_string() {
                continue;
            }
            put(&mut body, &leaf, value);
            let answer = bench.send(&write.method, &path, *encoding, &body).await;
            if answer.status >= 500 {
                found.push(deviation(leaf.clone(), rule, answer.words()));
            }
        }
    }
    found
}

/// What the code or the database has and `registry` does not, and what
/// `registry` has and they do not, a line each.
///
/// - `bench`: for the live schema.
/// - `registry`: the writes.
/// - `routes`: every route that writes, by method and path.
/// - `lines`: which fields the server requires ([`listed_inputs`]).
pub async fn unregistered(
    bench: &Bench<'_>,
    registry: &Registry,
    routes: &[(Method, String)],
    lines: &[InputLine],
) -> Vec<String> {
    let mut found = unregistered_routes(registry, routes);
    for form in &registry.forms {
        found.extend(unregistered_members(form));
        found.extend(unlisted_fields(form, lines));
    }
    for write in &registry.others {
        if let OtherBody::Json {
            sample,
            declares,
            left_out,
            ..
        } = &write.body
        {
            let name = format!("{} {}", write.method, write.route);
            found.extend(undeclared_members(&name, sample, declares, left_out));
        }
    }
    found.extend(empty_reasons(registry));
    for line in lines {
        let is_used = registry.forms.iter().any(|form| {
            form.line(lines)
                .is_some_and(|used| std::ptr::eq(used, line))
        });
        if !is_used {
            found.push(format!(
                "{INPUT_LINES}: no registered form is the {} form of {}{}",
                line.form,
                line.resource,
                line.state
                    .as_ref()
                    .map(|state| format!(" in the state {state}"))
                    .unwrap_or_default()
            ));
        }
    }
    found.extend(unregistered_schema(bench, registry).await);
    found
}

/// What the registry leaves out without saying why, and the test files that it
/// names and that are not there.
fn empty_reasons(registry: &Registry) -> Vec<String> {
    let mut reasons: Vec<(String, &str)> = Vec::new();
    for form in &registry.forms {
        if let Inputs::Unlisted { reason, .. } = form.inputs {
            reasons.push((form.name(), reason));
        }
        if let Row::None(reason) = form.row {
            reasons.push((form.name(), reason));
        }
        for field in &form.fields {
            let name = format!("{}, {}", form.name(), field.path);
            if let Home::Nowhere(reason) = field.home {
                reasons.push((name.clone(), reason));
            }
            match field.kind {
                Kind::AsTyped(reason) => reasons.push((name, reason)),
                Kind::Text(text) => {
                    reasons.extend(text.kept_as_typed.map(|reason| (name.clone(), reason)));
                    reasons.extend(text.unreachable_limit.map(|(reason, _)| (name, reason)));
                }
                _ => {}
            }
        }
    }
    for write in &registry.others {
        let name = format!("{} {}", write.method, write.route);
        if let OtherBody::CheckedIn(file) = write.body
            && !repository_root().join(file).is_file()
        {
            reasons.push((format!("{name}: there is no {file}"), ""));
        }
        reasons.push((name, write.reason));
    }
    for (table, reason) in &registry.other_tables {
        reasons.push(((*table).to_owned(), reason));
    }
    for (table, name, reason) in registry.other_columns.iter().chain(&registry.other_checks) {
        reasons.push((format!("{table}.{name}"), reason));
    }
    for exception in &registry.exceptions {
        let name = format!(
            "{} {}, {}",
            exception.resource, exception.write, exception.field
        );
        reasons.push((name, exception.reason));
    }
    reasons
        .into_iter()
        .filter(|(_, reason)| reason.is_empty())
        .map(|(name, _)| format!("{name}: registered without a reason"))
        .collect()
}

/// The routes that write and are not registered, and the registered ones that
/// do not exist.
fn unregistered_routes(registry: &Registry, routes: &[(Method, String)]) -> Vec<String> {
    let registered: BTreeSet<(String, String)> = registry
        .forms
        .iter()
        .map(|form| (form.method.to_string(), form.route.to_owned()))
        .chain(
            registry
                .others
                .iter()
                .map(|write| (write.method.to_string(), write.route.clone())),
        )
        .collect();
    let mounted: BTreeSet<(String, String)> = routes
        .iter()
        .map(|(method, path)| (method.to_string(), path.clone()))
        .collect();
    let mut found = Vec::new();
    for (method, path) in mounted.difference(&registered) {
        found.push(format!(
            "{method} {path}: the route writes and is not registered"
        ));
    }
    for (method, path) in registered.difference(&mounted) {
        found.push(format!(
            "{method} {path}: registered, but the route table has no such route"
        ));
    }
    found
}

/// The members that a form's DTOs declare and the registry does not name, and
/// the reverse.
fn unregistered_members(form: &Form) -> Vec<String> {
    let name = form.name();
    let body = (form.body)(1);
    let mut found = Vec::new();
    for (object, declared) in &form.declares {
        if declared.is_empty() {
            found.push(open_dto(&name, object));
        }
        if !objects(&body, "").iter().any(|path| path == object) {
            found.push(format!(
                "{name}: its valid body has no object at {object:?}"
            ));
        }
        let path_of = |member: &str| match *object {
            "" => member.to_owned(),
            object => format!("{object}.{member}"),
        };
        for member in declared {
            let path = path_of(member);
            // An object's or a list's own member stands for what it holds.
            let is_named = form
                .fields
                .iter()
                .any(|field| field.path == path || field.path.starts_with(&format!("{path}.")));
            // The members of every update (ADR 0064, ADR 0058).
            let is_updates = ["version", "overwrite", "revert_of"].contains(&path.as_str());
            if !is_named && !is_updates {
                found.push(format!("{name}, {path}: the member is not registered"));
            }
        }
    }
    let declared: BTreeSet<String> = form
        .declares
        .iter()
        .flat_map(|(object, members)| {
            members.iter().map(move |member| {
                if object.is_empty() {
                    member.clone()
                } else {
                    format!("{object}.{member}")
                }
            })
        })
        .collect();
    for field in &form.fields {
        let is_declared = |path: &str| declared.contains(path);
        let is_known = is_declared(field.path)
            // The item of a list has the list's own member.
            || list_of(field.path).is_some_and(|(list, _)| is_declared(list))
            || form.declares.iter().any(|(object, members)| {
                members.is_empty() && is_member_of(field.path, object)
            });
        if !is_known && !matches!(field.kind, Kind::File) {
            found.push(format!(
                "{name}, {}: registered, but no DTO declares it",
                field.path
            ));
        }
    }
    found
}

/// The line of a DTO that takes a member that it does not declare, so its
/// [`members`] are not known.
fn open_dto(name: &str, object: &str) -> String {
    format!("{name}, {object:?}: SHR-10, an unknown member: the DTO takes any member")
}

/// Whether the member at `path` belongs to the object at `object` itself.
fn is_member_of(path: &str, object: &str) -> bool {
    path.rsplit_once('.').map_or("", |(parent, _)| parent) == object
}

/// The fields of a form that its line of [`INPUT_LINES`] does not name, and
/// the reverse.
fn unlisted_fields(form: &Form, lines: &[InputLine]) -> Vec<String> {
    let name = form.name();
    if matches!(form.inputs, Inputs::Unlisted { .. }) {
        return Vec::new();
    }
    let Some(line) = form.line(lines) else {
        return vec![format!("{name}: {INPUT_LINES} has no line for the form")];
    };
    let listed: Vec<&String> = line
        .required
        .iter()
        .chain(&line.optional)
        .chain(&line.switches)
        .collect();
    let mut found: Vec<String> = form
        .fields
        .iter()
        .filter(|field| !listed.iter().any(|name| *name == field.path))
        .map(|field| {
            format!(
                "{name}, {}: {INPUT_LINES} does not say whether it is required",
                field.path
            )
        })
        .collect();
    found.extend(
        listed
            .iter()
            .filter(|listed| !form.fields.iter().any(|field| field.path == **listed))
            .map(|listed| format!("{name}, {listed}: in {INPUT_LINES}, but not registered")),
    );
    found
}

/// The members of a write without fields that its DTOs declare and its sample
/// does not hold.
fn undeclared_members(
    name: &str,
    sample: &Value,
    declares: &[(&'static str, Vec<String>)],
    left_out: &[&str],
) -> Vec<String> {
    let open = declares
        .iter()
        .filter(|(_, declared)| declared.is_empty())
        .map(|(object, _)| open_dto(name, object));
    let not_held = declares.iter().flat_map(|(object, declared)| {
        let held = sample.pointer(&pointer(object));
        declared
            .iter()
            .filter(move |member| {
                held.is_none_or(|held| held.get(member.as_str()).is_none())
                    && !(object.is_empty() && left_out.contains(&member.as_str()))
            })
            .map(move |member| format!("{name}, {object:?} {member}: the member is not registered"))
    });
    open.chain(not_held).collect()
}

/// The tables, columns and CHECKs of the live schema that the registry does
/// not name, and the reverse.
async fn unregistered_schema(bench: &Bench<'_>, registry: &Registry) -> Vec<String> {
    let mut found = Vec::new();
    let tables: BTreeSet<String> = bench
        .rows::<1>(
            "SELECT table_name::text FROM information_schema.tables \
             WHERE table_schema = 'public' AND table_type = 'BASE TABLE'",
        )
        .await
        .into_iter()
        .map(|[table]| table)
        .collect();
    let written: BTreeSet<&str> = registry
        .forms
        .iter()
        .flat_map(|form| {
            let own = form.row.table();
            let of_fields = form.fields.iter().filter_map(move |field| field.place(own));
            own.into_iter().chain(of_fields.map(|(table, _)| table))
        })
        .collect();
    let registered: BTreeSet<String> = written
        .iter()
        .copied()
        .chain(registry.other_tables.iter().map(|(table, _)| *table))
        .map(str::to_owned)
        .collect();
    for table in tables.difference(&registered) {
        found.push(format!("the table {table} is not registered"));
    }
    for table in registered.difference(&tables) {
        found.push(format!(
            "the table {table} is registered, but the schema has none"
        ));
    }

    let mut columns = BTreeSet::new();
    for [table, column, limit] in bench
        .rows::<3>(
            "SELECT table_name::text, column_name::text, \
                    coalesce(character_maximum_length::text, '') \
             FROM information_schema.columns WHERE table_schema = 'public' \
             ORDER BY table_name, ordinal_position",
        )
        .await
    {
        if !written.contains(table.as_str()) || SYSTEM_COLUMNS.contains(&column.as_str()) {
            continue;
        }
        let fields: Vec<&Field> = registry
            .forms
            .iter()
            .flat_map(|form| form.fields.iter().map(|field| (form.row.table(), field)))
            .filter(|(own, field)| field.place(*own) == Some((table.as_str(), column.as_str())))
            .map(|(_, field)| field)
            .collect();
        let is_left = is_named(&registry.other_columns, &table, &column);
        match (fields.is_empty(), is_left) {
            (true, false) => {
                found.push(format!("{table}.{column}: the column is not registered"));
            }
            (false, true) => found.push(format!(
                "{table}.{column}: registered as a column that no field is stored in, but one is"
            )),
            _ => {}
        }
        // Every text column is `text` (ADR 0009, "Column types"): one with a
        // length of its own must have the limit that the server checks.
        for field in fields {
            if let Kind::Text(text) = field.kind
                && !limit.is_empty()
                && limit != text.max.to_string()
            {
                found.push(format!(
                    "{table}.{column}: the column holds {limit} characters, the server allows {}",
                    text.max
                ));
            }
        }
        columns.insert((table, column));
    }
    for (table, column, _) in &registry.other_columns {
        if !columns.contains(&((*table).to_owned(), (*column).to_owned())) {
            found.push(format!(
                "{table}.{column}: registered, but the table has no such column"
            ));
        }
    }
    found.extend(unregistered_checks(bench, registry, &written).await);
    found
}

/// The CHECKs of the tables `written` that nothing of the registry names, and
/// the reverse.
async fn unregistered_checks(
    bench: &Bench<'_>,
    registry: &Registry,
    written: &BTreeSet<&str>,
) -> Vec<String> {
    let live: BTreeSet<(String, String)> = bench
        .rows::<2>(
            "SELECT conrelid::regclass::text, conname::text FROM pg_constraint \
             WHERE contype = 'c' AND connamespace = 'public'::regnamespace",
        )
        .await
        .into_iter()
        .filter(|[table, _]| written.contains(table.as_str()))
        .map(|[table, check]| (table, check))
        .collect();
    let named: BTreeSet<(String, String)> = registry
        .forms
        .iter()
        .flat_map(|form| {
            // A refusal can name a field that the form does not have, such as
            // the target of another kind of menu item: its own table's.
            let table_of = |path: &str| {
                let own = form.row.table();
                let field = form.fields.iter().find(|field| field.path == path);
                let place = field.and_then(|field| field.place(own));
                place.map(|(table, _)| table).or(own)
            };
            let of_fields = form
                .fields
                .iter()
                .flat_map(|field| field.checks.iter().map(|check| (field.path, *check)));
            let of_refusals = form
                .refusals
                .iter()
                .filter_map(|refusal| refusal.check.map(|check| (refusal.field, check)));
            of_fields
                .chain(of_refusals)
                .filter_map(|(path, check)| Some((table_of(path)?.to_owned(), check.to_owned())))
                .collect::<Vec<_>>()
        })
        .chain(
            registry
                .other_checks
                .iter()
                .map(|(table, check, _)| ((*table).to_owned(), (*check).to_owned())),
        )
        .collect();
    let missing = live
        .difference(&named)
        .map(|(table, check)| format!("{table}: the CHECK {check} is not registered"));
    let stale = named
        .difference(&live)
        .map(|(table, check)| format!("{table}: the CHECK {check} is registered, but not there"));
    missing.chain(stale).collect()
}

/// Whether `left` names `name` of `table`.
fn is_named(left: &[Left], table: &str, name: &str) -> bool {
    left.iter()
        .any(|(of, named, _)| *of == table && *named == name)
}
