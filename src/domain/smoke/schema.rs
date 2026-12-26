//! JSON values held to the schemas of this binary's OpenAPI document.
//!
//! The schemas of an OpenAPI 3.1 document are JSON Schema 2020-12. This
//! module knows the keywords that the document uses, and no others.
//!
//! **Why not the `jsonschema` crate.** The request tests validate with it
//! (`tests/support/openapi_schema.rs`), as an implementation that shares
//! nothing with the one that wrote the document. In the binary it would bring
//! more than two dozen crates into the image, and one of them has a licence,
//! MIT-0, that `deny.toml` does not allow (ADR 0022 §4), all for the dozen
//! keywords below. The tests hold this module to it instead:
//! `tests/domain/smoke_schema.rs` asks both about the same thousands of good
//! and broken answers, for every schema of the document.
//!
//! **A keyword that is not known is an error of the document**
//! ([`SchemaError`]), and never something that is quietly not checked. So a
//! DTO that brings a new keyword fails the tests of CI until [`Schemas`]
//! checks it.
//!
//! A place where a value breaks a schema is said in terms of the schema, such
//! as `Banner/properties/link/type`. The value itself is never part of it,
//! because the suite shows no value of an answer.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use chrono::DateTime;
use regex::{Regex, RegexBuilder};
use serde_json::{Map, Value};

/// What a reference to a named schema starts with.
const NAMED: &str = "#/components/schemas/";

/// The keywords that say something to a reader and nothing about a value.
const NOTES: [&str; 6] = [
    "title",
    "description",
    "example",
    "examples",
    "default",
    "deprecated",
];

/// Why a schema cannot be checked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SchemaError {
    /// Something that must be a schema is no JSON object.
    #[error("a schema is not an object")]
    NotAnObject,
    /// A keyword, or a `format`, that this module does not know.
    #[error("the suite cannot check `{0}` yet; add it to domain::smoke::schema")]
    Unknown(String),
    /// The value of a keyword is not one that the keyword takes.
    #[error("the value of `{0}` is not one that JSON Schema allows")]
    Value(String),
    /// A reference to a schema that the document does not have.
    #[error("the reference `{0}` leads nowhere")]
    Reference(String),
}

/// One of the types of a JSON value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Array,
    Boolean,
    Integer,
    Null,
    Number,
    Object,
    String,
}

impl Kind {
    /// The type that a schema calls `name`.
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "array" => Self::Array,
            "boolean" => Self::Boolean,
            "integer" => Self::Integer,
            "null" => Self::Null,
            "number" => Self::Number,
            "object" => Self::Object,
            "string" => Self::String,
            _ => return None,
        })
    }

    /// Whether `value` is of this type. A number without a fraction is an
    /// integer however it is written, so `1.0` is one.
    fn has(self, value: &Value) -> bool {
        match self {
            Self::Array => value.is_array(),
            Self::Boolean => value.is_boolean(),
            Self::Integer => {
                value.is_i64()
                    || value.is_u64()
                    || value.as_f64().is_some_and(|number| number.fract() == 0.0)
            }
            Self::Null => value.is_null(),
            Self::Number => value.is_number(),
            Self::Object => value.is_object(),
            Self::String => value.is_string(),
        }
    }
}

/// A bound of a length.
#[derive(Debug, Clone, Copy)]
enum Bound {
    AtLeast(u64),
    AtMost(u64),
}

impl Bound {
    /// Whether `length` keeps to it.
    fn has(self, length: usize) -> bool {
        let length = u64::try_from(length).unwrap_or(u64::MAX);
        match self {
            Self::AtLeast(least) => length >= least,
            Self::AtMost(most) => length <= most,
        }
    }
}

/// One keyword of a schema, with its value. Each says nothing about a value
/// of a type that it is not for, as JSON Schema has it.
#[derive(Debug, Clone)]
enum Rule {
    Reference(String),
    Type(Vec<Kind>),
    Enum(Vec<Value>),
    OneOf(Vec<Schema>),
    Properties(BTreeMap<String, Schema>),
    Required(Vec<String>),
    Items(Box<Schema>),
    ItemCount(Bound),
    TextLength(Bound),
    Minimum(f64),
    Maximum(f64),
    Pattern(Regex),
    DateTime,
}

/// A schema, ready to judge by.
#[derive(Debug, Clone)]
pub struct Schema(Vec<(String, Rule)>);

/// The named schemas of the document, which every schema can refer to.
#[derive(Debug, Clone, Default)]
pub struct Schemas(BTreeMap<String, Schema>);

/// Where in a schema the check is: a chain back to the named schema that it
/// started from. It becomes a text only when something is broken.
#[derive(Clone, Copy)]
struct Place<'a> {
    before: Option<&'a Place<'a>>,
    step: &'a str,
}

impl fmt::Display for Place<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(before) = self.before {
            write!(formatter, "{before}/")?;
        }
        formatter.write_str(self.step)
    }
}

impl<'a> Place<'a> {
    /// The place `step` below this one.
    const fn below(&'a self, step: &'a str) -> Self {
        Self {
            before: Some(self),
            step,
        }
    }
}

impl Schemas {
    /// Reads every named schema of a document.
    ///
    /// - `document`: the parsed OpenAPI document.
    ///
    /// # Errors
    ///
    /// The first [`SchemaError`] of one of them.
    pub fn parse(document: &Value) -> Result<Self, SchemaError> {
        let named = document
            .pointer("/components/schemas")
            .and_then(Value::as_object);
        let known: BTreeSet<&str> = named
            .into_iter()
            .flat_map(|named| named.keys().map(String::as_str))
            .collect();
        named
            .into_iter()
            .flatten()
            .map(|(name, schema)| Ok((name.clone(), parse(schema, &known)?)))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// Reads a schema that may refer to the named ones.
    ///
    /// - `schema`: the schema, such as that of an operation's answer.
    ///
    /// # Errors
    ///
    /// Its [`SchemaError`].
    pub fn read(&self, schema: &Value) -> Result<Schema, SchemaError> {
        parse(schema, &self.0.keys().map(String::as_str).collect())
    }

    /// The places of `schema` that `value` breaks; none when it keeps to it.
    ///
    /// - `schema`: a schema that [`Self::read`] gave.
    /// - `value`: the body of an answer.
    #[must_use]
    pub fn broken(&self, schema: &Schema, value: &Value) -> BTreeSet<String> {
        let mut broken = BTreeSet::new();
        let start = Place {
            before: None,
            step: "body",
        };
        self.judge(schema, value, start, &mut broken);
        broken
    }

    /// The recursion of [`Self::broken`]. It goes one level into `value` for
    /// every level into a schema but for a reference and `oneOf`, and
    /// `serde_json` nests no value deeper than 128 levels.
    fn judge(&self, schema: &Schema, value: &Value, at: Place<'_>, broken: &mut BTreeSet<String>) {
        for (keyword, rule) in &schema.0 {
            let here = at.below(keyword);
            let keeps = match (rule, value) {
                (Rule::Reference(name), _) => {
                    // The place starts again at the named schema: that is
                    // where a reader finds the rule.
                    if let Some(schema) = self.0.get(name) {
                        let start = Place {
                            before: None,
                            step: name,
                        };
                        self.judge(schema, value, start, broken);
                    }
                    true
                }
                (Rule::Properties(properties), Value::Object(members)) => {
                    for (name, schema) in properties {
                        if let Some(member) = members.get(name) {
                            self.judge(schema, member, here.below(name), broken);
                        }
                    }
                    true
                }
                (Rule::Required(names), Value::Object(members)) => {
                    for name in names.iter().filter(|name| !members.contains_key(*name)) {
                        broken.insert(here.below(name).to_string());
                    }
                    true
                }
                (Rule::Items(schema), Value::Array(items)) => {
                    for item in items {
                        self.judge(schema, item, here, broken);
                    }
                    true
                }
                (Rule::OneOf(schemas), _) => {
                    let kept = schemas.iter().filter(|schema| {
                        let mut inside = BTreeSet::new();
                        self.judge(schema, value, here, &mut inside);
                        inside.is_empty()
                    });
                    kept.count() == 1
                }
                (rule, value) => rule.holds(value),
            };
            if !keeps {
                broken.insert(here.to_string());
            }
        }
    }
}

impl Rule {
    /// Whether `value` keeps to a rule that has no schema in it.
    fn holds(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::Type(kinds), value) => kinds.iter().any(|kind| kind.has(value)),
            (Self::Enum(values), value) => values.contains(value),
            (Self::ItemCount(bound), Value::Array(items)) => bound.has(items.len()),
            (Self::TextLength(bound), Value::String(text)) => bound.has(text.chars().count()),
            (Self::Minimum(least), Value::Number(number)) => {
                number.as_f64().is_none_or(|number| number >= *least)
            }
            (Self::Maximum(most), Value::Number(number)) => {
                number.as_f64().is_none_or(|number| number <= *most)
            }
            (Self::Pattern(pattern), Value::String(text)) => pattern.is_match(text),
            (Self::DateTime, Value::String(text)) => DateTime::parse_from_rfc3339(text).is_ok(),
            // Rules with a schema in them, and values of another type.
            _ => true,
        }
    }
}

/// Reads one schema.
///
/// - `schema`: its JSON.
/// - `known`: the names that a reference may have.
fn parse(schema: &Value, known: &BTreeSet<&str>) -> Result<Schema, SchemaError> {
    let schema = schema.as_object().ok_or(SchemaError::NotAnObject)?;
    let mut rules = Vec::new();
    for (keyword, value) in schema {
        if !NOTES.contains(&keyword.as_str())
            && let Some(rule) = rule(keyword, value, known)?
        {
            rules.push((keyword.clone(), rule));
        }
    }
    Ok(Schema(rules))
}

/// Reads one keyword, `None` for one that says nothing that can be broken.
fn rule(keyword: &str, value: &Value, known: &BTreeSet<&str>) -> Result<Option<Rule>, SchemaError> {
    let wrong = || SchemaError::Value(keyword.to_owned());
    let list = || value.as_array().ok_or_else(wrong);
    let object = || value.as_object().ok_or_else(wrong);
    let count = || value.as_u64().ok_or_else(wrong);
    let number = || value.as_f64().ok_or_else(wrong);
    let text = || value.as_str().ok_or_else(wrong);
    Ok(Some(match keyword {
        "$ref" => {
            let name = text()?
                .strip_prefix(NAMED)
                .filter(|name| known.contains(name))
                .ok_or_else(|| SchemaError::Reference(value.to_string()))?;
            Rule::Reference(name.to_owned())
        }
        "type" => {
            let one = std::slice::from_ref(value);
            let kinds = value.as_array().map_or(one, Vec::as_slice);
            let kinds: Option<Vec<Kind>> = kinds
                .iter()
                .map(|kind| Kind::named(kind.as_str()?))
                .collect();
            Rule::Type(kinds.ok_or_else(wrong)?)
        }
        "enum" => Rule::Enum(list()?.clone()),
        "oneOf" => {
            let schemas = list()?.iter().map(|schema| parse(schema, known));
            Rule::OneOf(schemas.collect::<Result<_, _>>()?)
        }
        "properties" => Rule::Properties(properties(object()?, known)?),
        "required" => {
            let names: Option<Vec<String>> = list()?
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect();
            Rule::Required(names.ok_or_else(wrong)?)
        }
        "items" => Rule::Items(Box::new(parse(value, known)?)),
        "minItems" => Rule::ItemCount(Bound::AtLeast(count()?)),
        "maxItems" => Rule::ItemCount(Bound::AtMost(count()?)),
        "minLength" => Rule::TextLength(Bound::AtLeast(count()?)),
        "maxLength" => Rule::TextLength(Bound::AtMost(count()?)),
        "minimum" => Rule::Minimum(number()?),
        "maximum" => Rule::Maximum(number()?),
        // Without `unicode`, `\d` is the ten digits, as in the ECMA-262
        // patterns of JSON Schema.
        "pattern" => Rule::Pattern(
            RegexBuilder::new(text()?)
                .unicode(false)
                .build()
                .map_err(|_| wrong())?,
        ),
        "format" => match text()? {
            "date-time" => Rule::DateTime,
            // OpenAPI's own: they tell a client which integer type to take.
            "int32" | "int64" => return Ok(None),
            other => return Err(SchemaError::Unknown(format!("format: {other}"))),
        },
        other => return Err(SchemaError::Unknown(other.to_owned())),
    }))
}

/// Reads the schemas of an object's members.
fn properties(
    members: &Map<String, Value>,
    known: &BTreeSet<&str>,
) -> Result<BTreeMap<String, Schema>, SchemaError> {
    members
        .iter()
        .map(|(name, schema)| Ok((name.clone(), parse(schema, known)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    /// The places of `schema` that `value` breaks, beside a named schema
    /// `Tree` that refers to itself.
    fn broken(schema: &Value, value: &Value) -> Vec<String> {
        let document = json!({ "components": { "schemas": { "Tree": {
            "type": "object", "required": ["children"], "description": "A tree.",
            "properties": {
                "children": { "type": "array", "items": { "$ref": "#/components/schemas/Tree" } },
            },
        } } } });
        let schemas = Schemas::parse(&document).expect("a good document");
        let schema = schemas.read(schema).expect("a good schema");
        schemas.broken(&schema, value).into_iter().collect()
    }

    #[test]
    fn every_keyword_takes_what_it_describes_and_refuses_the_rest() {
        for (schema, good, bad) in [
            (
                json!({ "type": "integer" }),
                json!([0, -3, 2.0]),
                json!([0.5, "1", null]),
            ),
            (
                json!({ "type": "number" }),
                json!([0, 0.5]),
                json!(["1", true]),
            ),
            (
                json!({ "type": ["string", "null"] }),
                json!(["", null]),
                json!([0, false, [], {}]),
            ),
            (
                json!({ "enum": ["a", 1] }),
                json!(["a", 1]),
                json!(["b", 2, null]),
            ),
            (
                json!({ "oneOf": [{ "type": "integer" }, { "type": ["null", "number"] }] }),
                json!([null, 0.5]),
                // An integer is both.
                json!([1, "a"]),
            ),
            (
                json!({ "minimum": 1, "maximum": 3 }),
                json!([1, 3, "a"]),
                json!([0, 3.5]),
            ),
            (
                json!({ "minLength": 2, "maxLength": 3 }),
                json!(["őű", "abc", 1]),
                json!(["ő", "abcd"]),
            ),
            (
                json!({ "minItems": 1, "maxItems": 2 }),
                json!([[1], [1, 2], "a"]),
                json!([[], [1, 2, 3]]),
            ),
            (
                json!({ "pattern": "^\\d{2}$" }),
                json!(["12", 1]),
                // Arabic digits, and a line end that `$` does not skip.
                json!(["1", "123", "\u{661}\u{662}", "12\n"]),
            ),
            (
                json!({ "type": "string", "format": "date-time" }),
                json!(["2026-09-01T08:00:00Z", "2026-09-01T08:00:00.5+02:00"]),
                json!(["2026-09-01", "2026-13-01T08:00:00Z", ""]),
            ),
            (
                json!({ "format": "int64", "title": "x" }),
                json!(["a"]),
                json!([]),
            ),
        ] {
            for value in good.as_array().expect("values") {
                assert_eq!(broken(&schema, value), [""; 0], "{schema} {value}");
            }
            for value in bad.as_array().expect("values") {
                assert_eq!(broken(&schema, value).len(), 1, "{schema} {value}");
            }
        }
    }

    #[test]
    fn a_broken_place_is_named_from_the_nearest_named_schema() {
        let tree = json!({ "$ref": "#/components/schemas/Tree", "description": "The root." });
        let good = json!({ "children": [{ "children": [] }], "more": 1 });
        assert_eq!(broken(&tree, &good), [""; 0]);
        let bad = json!({ "children": [{ "children": ["titkos"] }, { "titkos": 1 }] });
        assert_eq!(broken(&tree, &bad), ["Tree/required/children", "Tree/type"]);
        let list =
            json!({ "type": "array", "items": { "properties": { "a": { "type": "null" } } } });
        assert_eq!(
            broken(&list, &json!([{ "a": 1 }, {}])),
            ["body/items/properties/a/type"]
        );
        assert_eq!(broken(&list, &json!({})), ["body/type"]);
    }

    #[test]
    fn a_schema_that_could_not_be_checked_whole_is_refused() {
        let unknown = |keyword: &str| SchemaError::Unknown(keyword.to_owned());
        let value = |keyword: &str| SchemaError::Value(keyword.to_owned());
        for (schema, error) in [
            (json!([]), SchemaError::NotAnObject),
            (json!({ "items": true }), SchemaError::NotAnObject),
            (json!({ "multipleOf": 2 }), unknown("multipleOf")),
            (
                json!({ "properties": { "a": { "additionalProperties": false } } }),
                unknown("additionalProperties"),
            ),
            (json!({ "format": "uri" }), unknown("format: uri")),
            (json!({ "type": "text" }), value("type")),
            (json!({ "type": ["null", 1] }), value("type")),
            (json!({ "required": [1] }), value("required")),
            (json!({ "minLength": -1 }), value("minLength")),
            (json!({ "pattern": "(" }), value("pattern")),
            (
                json!({ "oneOf": [{ "$ref": "#/components/schemas/None" }] }),
                SchemaError::Reference("\"#/components/schemas/None\"".to_owned()),
            ),
        ] {
            let refused = Schemas::default().read(&schema);
            assert_eq!(refused.err(), Some(error), "{schema}");
            let document = json!({ "components": { "schemas": { "A": schema } } });
            assert!(Schemas::parse(&document).is_err(), "{schema}");
        }
    }

    proptest! {
        #[test]
        fn a_length_is_counted_in_characters_and_the_text_is_never_said(
            text in "\\PC{0,8}",
            most in 0_usize..8,
        ) {
            let schema = json!({ "properties": { "a": { "maxLength": most } } });
            let places = broken(&schema, &json!({ "a": text }));
            let expected: &[&str] = if text.chars().count() > most {
                &["body/properties/a/maxLength"]
            } else {
                &[]
            };
            prop_assert_eq!(places, expected);
        }

        #[test]
        fn a_number_is_held_to_its_bounds(number in any::<i32>(), least in any::<i32>()) {
            let schema = json!({ "type": "integer", "minimum": least });
            prop_assert_eq!(broken(&schema, &json!(number)).is_empty(), number >= least);
        }
    }
}
