//! The smoke suite's own schema check (`domain::smoke::schema`) held to an
//! independent one: the `jsonschema` crate, by which the request tests judge
//! (`tests/support/openapi_schema.rs`).
//!
//! Both are asked about the same values for every named schema of the
//! OpenAPI document that this binary serves. The values are made from the
//! schema itself, so that most of them are nearly right: a value that keeps to
//! it, with a few places changed at random. They agree on every one, so what
//! the suite says about a server is what the tests of CI would have said.

use backend3::{controllers::v1::openapi::document_json, domain::smoke::schema::Schemas};
use proptest::{prelude::*, sample::Index};
use serde_json::{Map, Value, json};

use crate::support::openapi_schema::component_errors;

/// The document that this binary serves.
fn document() -> Value {
    serde_json::from_str(&document_json().expect("the document")).expect("JSON")
}

/// Texts that keep to one pattern or format of the document, or to none.
const TEXTS: [&str; 9] = [
    "2026-09-01",
    "2026-09-01 08:00:00",
    "2026-09-01T08:00:00Z",
    "2026-09-01T08:00:00.123Z",
    "#a1B2c3",
    "egy-oldal",
    "\u{662}\u{660}\u{662}\u{666}-09-01",
    "2026-09-01\n",
    "",
];

/// Values of every type, some of them at the edge of one.
fn odd_values() -> Vec<Value> {
    vec![
        json!(null),
        json!(true),
        json!(0),
        json!(-1),
        json!(2.0),
        json!(2.5),
        json!(100),
        json!(9_007_199_254_740_993_i64),
        json!("titkos"),
        json!([]),
        json!([null]),
        json!({}),
    ]
}

/// Makes a value for `schema`, one choice for each byte of `choices`. At the
/// end of the bytes every choice is the first one, which keeps to the schema.
fn value_for(document: &Value, schema: &Value, choices: &mut impl Iterator<Item = u8>) -> Value {
    let mut pick = |number: usize| usize::from(choices.next().unwrap_or(0)) % number;
    // One place in sixteen gets a value that knows nothing of the schema.
    if pick(16) == 15 {
        let odd = odd_values();
        let place = pick(odd.len());
        return odd[place].clone();
    }
    if let Some(reference) = schema["$ref"].as_str() {
        let named = document
            .pointer(&reference[1..])
            .expect("a reference within the document");
        return value_for(document, named, choices);
    }
    if let Some(schemas) = schema["oneOf"].as_array() {
        let place = pick(schemas.len());
        return value_for(document, &schemas[place], choices);
    }
    if let Some(values) = schema["enum"].as_array() {
        return values[pick(values.len())].clone();
    }
    let kind = match &schema["type"] {
        Value::Array(kinds) => &kinds[pick(kinds.len())],
        kind => kind,
    };
    match kind.as_str().expect("a type") {
        "object" => {
            let mut members = Map::new();
            for (name, schema) in schema["properties"].as_object().into_iter().flatten() {
                // One member in sixteen is left out.
                if usize::from(choices.next().unwrap_or(0)) % 16 != 15 {
                    members.insert(name.clone(), value_for(document, schema, choices));
                }
            }
            Value::Object(members)
        }
        "array" => {
            // A schema that holds itself ends here, because a list that is
            // made after the last byte is as short as it may be.
            let least = schema["minItems"].as_u64().unwrap_or(0);
            let more = u64::try_from(pick(3)).expect("a small number");
            (0..least + more)
                .map(|_| value_for(document, &schema["items"], choices))
                .collect()
        }
        "string" => {
            let place = pick(TEXTS.len());
            match schema["pattern"].as_str() {
                Some(pattern) if place == 0 => json!(
                    TEXTS
                        .iter()
                        .find(|text| kept(pattern, text))
                        .expect("a text for every pattern of the document")
                ),
                _ => json!(TEXTS[place]),
            }
        }
        "integer" => {
            let least = schema["minimum"].as_i64().unwrap_or(0);
            let most = schema["maximum"].as_i64().unwrap_or(least + 7);
            // One more than the range, so that the last one is outside.
            let width = usize::try_from(most - least + 2).unwrap_or(256);
            json!(least + i64::try_from(pick(width)).expect("a small number"))
        }
        "boolean" => json!(pick(2) == 0),
        "null" => Value::Null,
        other => panic!("no values for the type {other}"),
    }
}

/// Whether `jsonschema` finds that `text` matches `pattern`.
fn kept(pattern: &str, text: &str) -> bool {
    let document = json!({ "components": { "schemas": { "T": { "pattern": pattern } } } });
    component_errors(&document, "T", &json!(text)).is_empty()
}

/// Asks both about `value` and asserts that they agree. Gives whether it
/// keeps to the schema `name`.
fn agree(document: &Value, schemas: &Schemas, name: &str, value: &Value) -> bool {
    let reference = json!({ "$ref": format!("#/components/schemas/{name}") });
    let schema = schemas.read(&reference).expect("a named schema");
    let ours = schemas.broken(&schema, value);
    let theirs = component_errors(document, name, value);
    assert_eq!(
        ours.is_empty(),
        theirs.is_empty(),
        "{name} {value}\n{ours:?}\n{theirs:?}"
    );
    ours.is_empty()
}

/// The names of the document's schemas.
fn names(document: &Value) -> Vec<String> {
    let schemas = document["components"]["schemas"].as_object();
    schemas.expect("schemas").keys().cloned().collect()
}

#[test]
fn a_value_made_for_each_schema_is_kept_and_one_change_is_seen_by_both() {
    let document = document();
    let schemas = Schemas::parse(&document).expect("every keyword is known");
    for name in names(&document) {
        let schema = &document["components"]["schemas"][&name];
        let good = value_for(&document, schema, &mut std::iter::empty());
        assert!(agree(&document, &schemas, &name, &good), "{name} {good}");
        let mut refused = 0;
        for odd in odd_values() {
            refused += usize::from(!agree(&document, &schemas, &name, &odd));
            for member in good.as_object().into_iter().flat_map(Map::keys) {
                let mut changed = good.clone();
                changed[member] = odd.clone();
                refused += usize::from(!agree(&document, &schemas, &name, &changed));
            }
        }
        for member in good.as_object().into_iter().flat_map(Map::keys) {
            let mut without = good.clone();
            without.as_object_mut().expect("an object").remove(member);
            refused += usize::from(!agree(&document, &schemas, &name, &without));
        }
        assert!(refused > 5, "{name}: {refused}");
    }
}

proptest! {
    #[test]
    fn both_agree_on_every_value(
        choices in prop::collection::vec(any::<u8>(), 0..300),
        name in any::<Index>(),
    ) {
        let document = document();
        let schemas = Schemas::parse(&document).expect("every keyword is known");
        let names = names(&document);
        let name = name.get(&names);
        let schema = &document["components"]["schemas"][name];
        let value = value_for(&document, schema, &mut choices.into_iter());
        agree(&document, &schemas, name, &value);
    }
}
