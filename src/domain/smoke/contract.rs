//! The OpenAPI document of this binary, and whether a server keeps to it.
//!
//! The document that a run judges by is always the one that this binary
//! builds, never the one that the server sends: a server with a broken
//! document would otherwise be held to its own mistake. Whether the server
//! sends the same document is a check of its own ([`Contract::compare`]). A
//! server of another release fails it with both versions, and the other
//! checks still say what differs for a client.
//!
//! Every schema is read once, in [`Contract::parse`], because a run judges
//! some two thousand answers. [`super::schema`] says how, and why a place in
//! the schema is all that is said about a broken answer.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use serde_json::Value;

use super::schema::{Schema, SchemaError, Schemas};

/// The request methods that a path of an OpenAPI document can describe.
const METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

/// The longest contract version that is shown.
const VERSION_MAX_CHARS: usize = 20;

/// Why this binary's own document cannot judge anything: a defect of the
/// binary, which the tests of CI find first.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContractError {
    /// The document is no JSON object.
    #[error("this binary's OpenAPI document is not a JSON object")]
    NotAnObject,
    /// The document has no version of the form `1.2.3`.
    #[error("this binary's OpenAPI document has no contract version")]
    NoVersion,
    /// An answer refers to a response that the document does not have, or
    /// declares a body other than JSON.
    #[error("this binary's OpenAPI document does not say what GET {path} answers for {status}")]
    Unresolved {
        /// The path template.
        path: String,
        /// The declared status.
        status: String,
    },
    /// A schema cannot be judged by.
    #[error("this binary's OpenAPI document cannot be judged by: {0}")]
    Schema(#[from] SchemaError),
}

/// How the served document differs from this binary's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContractDifference {
    /// Another version.
    Version {
        /// This binary's.
        own: String,
        /// The server's, `None` when it has none of the form `1.2.3`.
        served: Option<String>,
    },
    /// The same version, but other content.
    Content,
}

/// What the document says of one answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judgement {
    /// The answer is one that the document describes.
    Kept,
    /// The document declares no answer with this status for the operation.
    NotDeclared,
    /// The body breaks the schema at these places of the schema.
    Broken(BTreeSet<String>),
}

/// The OpenAPI document of this binary, with its schemas read.
pub struct Contract {
    version: String,
    document: Value,
    /// The path templates that have a `GET`.
    templates: BTreeSet<String>,
    /// `METHOD template` of every other operation, which a read API has not.
    others: BTreeSet<String>,
    /// By template and status, `None` for an answer without a body, the `304`.
    answers: BTreeMap<(String, u16), Option<Schema>>,
    schemas: Schemas,
}

impl fmt::Debug for Contract {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Contract")
            .field("version", &self.version)
            .field("templates", &self.templates)
            .finish_non_exhaustive()
    }
}

impl Contract {
    /// Reads this binary's document with its schemas.
    ///
    /// - `text`: the document as the binary serves it.
    ///
    /// # Errors
    ///
    /// A [`ContractError`] for a document that cannot judge every answer that
    /// it declares.
    pub fn parse(text: &str) -> Result<Self, ContractError> {
        let document: Value = serde_json::from_str(text)
            .ok()
            .filter(Value::is_object)
            .ok_or(ContractError::NotAnObject)?;
        let version = version_of(&document).ok_or(ContractError::NoVersion)?;
        let mut contract = Self {
            version,
            document: Value::Null,
            templates: BTreeSet::new(),
            others: BTreeSet::new(),
            answers: BTreeMap::new(),
            schemas: Schemas::parse(&document)?,
        };
        let paths = document.get("paths").and_then(Value::as_object);
        for (path, item) in paths.into_iter().flatten() {
            for method in METHODS.into_iter().filter(|method| *method != "get") {
                if item.get(method).is_some() {
                    contract
                        .others
                        .insert(format!("{} {path}", method.to_ascii_uppercase()));
                }
            }
            let Some(operation) = item.get("get") else {
                continue;
            };
            contract.templates.insert(path.clone());
            let responses = operation.get("responses").and_then(Value::as_object);
            for (status, response) in responses.into_iter().flatten() {
                let unresolved = || ContractError::Unresolved {
                    path: path.clone(),
                    status: status.clone(),
                };
                let code: u16 = status.parse().map_err(|_| unresolved())?;
                let response = followed(&document, response).ok_or_else(unresolved)?;
                let schema = match response.get("content") {
                    None => None,
                    Some(content) => {
                        let schema = content.pointer("/application~1json/schema");
                        Some(contract.schemas.read(schema.ok_or_else(unresolved)?)?)
                    }
                };
                contract.answers.insert((path.clone(), code), schema);
            }
        }
        contract.document = document;
        Ok(contract)
    }

    /// The contract version, such as `1.20.0`.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The path templates that the document describes a `GET` for.
    #[must_use]
    pub const fn templates(&self) -> &BTreeSet<String> {
        &self.templates
    }

    /// `METHOD template` of every operation that is no `GET`. The public API
    /// only reads, so there is none.
    #[must_use]
    pub const fn other_operations(&self) -> &BTreeSet<String> {
        &self.others
    }

    /// Compares the document that the server sent with this binary's.
    ///
    /// - `served`: the parsed body of the server's answer.
    ///
    /// `None` when both are the same JSON. The order of the members and the
    /// white space between them say nothing to a client, so they are not
    /// compared.
    #[must_use]
    pub fn compare(&self, served: &Value) -> Option<ContractDifference> {
        if *served == self.document {
            return None;
        }
        let version = version_of(served);
        if version.as_deref() == Some(self.version.as_str()) {
            return Some(ContractDifference::Content);
        }
        Some(ContractDifference::Version {
            own: self.version.clone(),
            served: version,
        })
    }

    /// Holds one answer to the document.
    ///
    /// - `template`: the path template of the operation that was called.
    /// - `status`: the status of the answer.
    /// - `body`: the parsed body, `None` when there was none.
    #[must_use]
    pub fn judge(&self, template: &str, status: u16, body: Option<&Value>) -> Judgement {
        let Some(schema) = self.answers.get(&(template.to_owned(), status)) else {
            return Judgement::NotDeclared;
        };
        match (schema, body) {
            (None, None) => Judgement::Kept,
            (None, Some(_)) => Judgement::Broken(BTreeSet::from(["no body is declared".into()])),
            (Some(_), None) => Judgement::Broken(BTreeSet::from(["a body is declared".into()])),
            (Some(schema), Some(body)) => {
                let places = self.schemas.broken(schema, body);
                if places.is_empty() {
                    Judgement::Kept
                } else {
                    Judgement::Broken(places)
                }
            }
        }
    }
}

/// The version of an OpenAPI document, when it has the form of one: digits
/// and dots, short enough to be shown.
fn version_of(document: &Value) -> Option<String> {
    let version = document.pointer("/info/version")?.as_str()?;
    (!version.is_empty()
        && version.len() <= VERSION_MAX_CHARS
        && version.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
    .then(|| version.to_owned())
}

/// `response`, or what its `$ref` leads to; `None` when that is nothing.
fn followed<'a>(document: &'a Value, response: &'a Value) -> Option<&'a Value> {
    match response.get("$ref") {
        Some(reference) => document.pointer(reference.as_str()?.strip_prefix('#')?),
        None => Some(response),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    /// A small document: one list, one error, one `304` behind a reference.
    fn document() -> Value {
        json!({
            "openapi": "3.1.0",
            "info": { "title": "x", "version": "1.4.0" },
            "paths": {
                "/api/v1/things": {
                    "get": { "responses": {
                        "200": { "content": { "application/json": { "schema": {
                            "type": "array", "items": { "$ref": "#/components/schemas/Thing" }
                        } } } },
                        "304": { "$ref": "#/components/responses/NotModified" },
                    } }
                },
                "/api/v1/written": { "post": { "responses": {} } },
            },
            "components": {
                "responses": { "NotModified": { "description": "unchanged" } },
                "schemas": { "Thing": {
                    "type": "object", "required": ["id", "date"],
                    "properties": {
                        "id": { "type": "integer" },
                        "date": { "type": "string", "pattern": "^\\d{4}-\\d{2}-\\d{2}$" },
                    },
                } },
            },
        })
    }

    fn contract() -> Contract {
        Contract::parse(&document().to_string()).expect("a good document")
    }

    const THINGS: &str = "/api/v1/things";

    #[test]
    fn an_answer_is_judged_by_its_schema_and_status() {
        let contract = contract();
        assert_eq!(contract.version(), "1.4.0");
        assert_eq!(contract.templates().iter().collect::<Vec<_>>(), [THINGS]);
        assert_eq!(
            contract.other_operations().iter().collect::<Vec<_>>(),
            ["POST /api/v1/written"]
        );
        let good = json!([{ "id": 1, "date": "2026-09-01" }]);
        assert_eq!(contract.judge(THINGS, 200, Some(&good)), Judgement::Kept);
        assert_eq!(contract.judge(THINGS, 304, None), Judgement::Kept);
        assert_eq!(
            contract.judge(THINGS, 404, Some(&good)),
            Judgement::NotDeclared
        );
        assert_eq!(
            contract.judge("/api/v1/other", 200, None),
            Judgement::NotDeclared
        );
        for (status, body) in [(304, Some(&good)), (200, None)] {
            assert!(matches!(
                contract.judge(THINGS, status, body),
                Judgement::Broken(_)
            ));
        }
    }

    #[test]
    fn a_broken_body_is_named_by_the_place_in_the_schema_and_not_by_its_value() {
        let body = json!([
            { "id": "titkos", "date": "2026-09-01" },
            { "id": "titkos", "date": "titkos nap" },
        ]);
        let Judgement::Broken(places) = contract().judge(THINGS, 200, Some(&body)) else {
            panic!("a broken body");
        };
        // Both rows break `id` at one place of the schema.
        let expected = ["Thing/properties/date/pattern", "Thing/properties/id/type"];
        assert_eq!(places, BTreeSet::from(expected.map(str::to_owned)));
    }

    #[test]
    fn the_served_document_is_compared_as_json_and_by_version_first() {
        let contract = contract();
        assert_eq!(contract.compare(&document()), None);
        let mut other = document();
        other["info"]["title"] = json!("y");
        assert_eq!(contract.compare(&other), Some(ContractDifference::Content));
        for (version, served) in [
            (json!("1.5.0"), Some("1.5.0".to_owned())),
            (json!("<b>titkos</b>"), None),
            (json!("1".repeat(21)), None),
            (json!(7), None),
        ] {
            other["info"]["version"] = version;
            assert_eq!(
                contract.compare(&other),
                Some(ContractDifference::Version {
                    own: "1.4.0".to_owned(),
                    served
                })
            );
        }
    }

    #[test]
    fn a_document_that_cannot_judge_is_refused() {
        let changed = |change: &dyn Fn(&mut Value)| {
            let mut document = document();
            change(&mut document);
            Contract::parse(&document.to_string()).err()
        };
        let responses = "/paths/~1api~1v1~1things/get/responses";
        assert_eq!(
            Contract::parse("[]").err(),
            Some(ContractError::NotAnObject)
        );
        assert_eq!(
            changed(&|document| document["info"] = json!({})),
            Some(ContractError::NoVersion)
        );
        assert!(matches!(
            changed(&|document| {
                document.pointer_mut(responses).expect("there")["304"] =
                    json!({ "$ref": "#/components/responses/Gone" });
            }),
            Some(ContractError::Unresolved { status, .. }) if status == "304"
        ));
        let wrong = Some(ContractError::Schema(SchemaError::Value("type".to_owned())));
        assert_eq!(
            changed(&|document| {
                document.pointer_mut(responses).expect("there")["200"] = json!({
                    "content": { "application/json": { "schema": { "type": 7 } } }
                });
            }),
            wrong
        );
        assert_eq!(
            changed(&|document| {
                document["components"]["schemas"]["Thing"]["type"] = json!(7);
            }),
            wrong
        );
    }

    proptest! {
        #[test]
        fn a_shown_version_has_only_digits_and_dots(version in "\\PC{0,30}") {
            let document = json!({ "info": { "version": version } });
            if let Some(shown) = version_of(&document) {
                prop_assert_eq!(&shown, &version);
                prop_assert!(shown.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
                prop_assert!(shown.len() <= VERSION_MAX_CHARS);
            }
        }
    }
}
