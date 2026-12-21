//! The wire types of the trash (parity NEW-05; ADR 0011 §6, §8).
//!
//! **A resource's own trash.** A list that is asked for the trash
//! (`trashed=true`, `crate::domain::list_query::FilterKind::Trash`) sends each
//! row with a `deleted` member, a [`DeletionResponse`], for the trash's
//! „Törölve” and „Törölte” columns. Every other answer of the resource leaves
//! the member out.
//!
//! **The global trash.** `GET /api/admin/trash` answers a
//! `ListResponse<TrashRecordResponse>` (`super::list`) with the records of
//! every type. `POST /api/admin/trash/restore` and `.../purge` read a
//! [`TrashStepRequest`] and answer `200` with a [`TrashStepResponse`]: one
//! result per record, in the request's order. Each record is its own step, so
//! one refusal leaves the other records' results as they are. A refusal is
//! the same [`ErrorEnvelope`] that the resource's own route answers.
//!
//! **Several records of one resource** (ADR 0056). `POST
//! /api/admin/<resource>/delete` and `.../restore` read a [`TrashIdsRequest`]
//! and answer the same [`TrashStepResponse`]. So does `POST
//! /api/admin/users/bulk-deactivate`, which is no trash step but works on the
//! selected rows in the same way.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use ts_rs::TS;

use super::{error::ErrorEnvelope, history::ActorResponse, write::deserialize_object};
use crate::domain::trash::MAX_STEP_RECORDS;

/// When a record was moved to the trash, and by whom.
// The doc comments here and on the fields are exported into the TypeScript
// binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct DeletionResponse {
    /// When it was deleted, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub at: DateTime<Utc>,
    /// Who deleted it.
    pub by: ActorResponse,
}

/// A record in the global trash, whatever its type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TrashRecordResponse {
    /// Its type, as the name of its resource, such as `labels`.
    pub resource: String,
    /// Its id, unique only within its type.
    #[ts(type = "number")]
    pub id: i64,
    /// Its name or title; `null` for people (users, authors, colleagues), who
    /// are shown by their id.
    pub label: Option<String>,
    /// When and by whom it was deleted.
    pub deleted: DeletionResponse,
}

/// A record that a bulk trash step takes, named by its type and id.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TrashRecordRef {
    /// Its type, as the name of its resource, such as `labels`.
    pub resource: String,
    /// Its id.
    #[ts(type = "number")]
    pub id: i64,
}

/// The body of a bulk restore or permanent delete: 1 to 100 records.
// The limit is `domain::trash::MAX_STEP_RECORDS`.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TrashStepRequest {
    /// The records, taken one after the other in this order.
    pub records: Vec<TrashRecordRef>,
}

/// The body of a bulk delete or restore of one resource's records, or of the
/// bulk deactivation of accounts: 1 to 100 ids.
// The limit is `domain::trash::MAX_STEP_RECORDS`.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TrashIdsRequest {
    /// The records' ids, taken one after the other in this order.
    #[ts(type = "Array<number>")]
    pub ids: Vec<i64>,
}

/// What a bulk step did with one record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TrashStepResult {
    /// The record's type, as the request named it.
    pub resource: String,
    /// The record's id, as the request named it.
    #[ts(type = "number")]
    pub id: i64,
    /// Why the record was left as it was; `null` when the step was done.
    pub refusal: Option<ErrorEnvelope>,
}

/// The answer to a bulk delete, restore, permanent delete or deactivation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct TrashStepResponse {
    /// One result per record of the request, in its order.
    pub results: Vec<TrashStepResult>,
}

/// The members of a [`TrashRecordRef`], read by serde's derive.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefFields {
    resource: String,
    id: i64,
}

impl<'de> Deserialize<'de> for TrashRecordRef {
    /// Reads the reference from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: one item of the request's `records`.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let RefFields { resource, id } = deserialize_object(
            deserializer,
            "a JSON object with the members resource and id",
        )?;
        Ok(Self { resource, id })
    }
}

/// The members of a [`TrashStepRequest`], read by serde's derive.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepFields {
    records: Vec<TrashRecordRef>,
}

impl<'de> Deserialize<'de> for TrashStepRequest {
    /// Reads the request from a JSON object only, with 1 to
    /// [`MAX_STEP_RECORDS`] records. The JSON body limit bounds what a longer
    /// list costs before it is refused.
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let StepFields { records } =
            deserialize_object(deserializer, "a JSON object with the member records")?;
        check_length(records.len())?;
        Ok(Self { records })
    }
}

/// The members of a [`TrashIdsRequest`], read by serde's derive.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdsFields {
    ids: Vec<i64>,
}

impl<'de> Deserialize<'de> for TrashIdsRequest {
    /// Reads the request as [`TrashStepRequest`] is read: from a JSON object
    /// only, with 1 to [`MAX_STEP_RECORDS`] ids.
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let IdsFields { ids } =
            deserialize_object(deserializer, "a JSON object with the member ids")?;
        check_length(ids.len())?;
        Ok(Self { ids })
    }
}

/// Refuses a bulk step of no record, or of more than [`MAX_STEP_RECORDS`].
///
/// - `count`: how many records the request names.
pub(super) fn check_length<E: Error>(count: usize) -> Result<(), E> {
    if (1..=MAX_STEP_RECORDS).contains(&count) {
        return Ok(());
    }
    Err(E::invalid_length(
        count,
        &format!("1 to {MAX_STEP_RECORDS} records").as_str(),
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::dtos::admin::error::ErrorCode;

    /// Reads `body` as a step request.
    fn read(body: Value) -> Result<TrashStepRequest, serde_json::Error> {
        serde_json::from_value(body)
    }

    #[test]
    fn a_step_request_names_its_records_in_order() {
        let request = read(json!({"records": [
            {"resource": "labels", "id": 7},
            {"id": 3, "resource": "posts"},
        ]}));
        let named = |resource: &str, id| TrashRecordRef {
            resource: resource.to_owned(),
            id,
        };
        assert_eq!(
            request.expect("valid").records,
            [named("labels", 7), named("posts", 3)]
        );
    }

    #[test]
    fn a_step_request_takes_one_to_a_hundred_records() {
        for (count, taken) in [(0, false), (1, true), (100, true), (101, false)] {
            let records = vec![json!({"resource": "labels", "id": 7}); count];
            let request = read(json!({ "records": records }));
            assert_eq!(request.is_ok(), taken, "{count}");
            if let Err(error) = request {
                assert!(
                    error.to_string().contains("expected 1 to 100 records"),
                    "{error}"
                );
            }
        }
    }

    #[test]
    fn a_step_request_refuses_every_other_shape() {
        for body in [
            json!([[{"resource": "labels", "id": 7}]]),
            json!({}),
            json!({"records": {"resource": "labels", "id": 7}}),
            json!({"records": [["labels", 7]]}),
            json!({"records": [{"resource": "labels"}]}),
            json!({"records": [{"resource": "labels", "id": "7"}]}),
            json!({"records": [{"resource": "labels", "id": 7.5}]}),
            json!({"records": [{"resource": "labels", "id": 7, "label": "Hírek"}]}),
            json!({"records": [{"resource": "labels", "id": 7}], "force": true}),
        ] {
            assert!(read(body.clone()).is_err(), "{body}");
        }
    }

    #[test]
    fn an_ids_request_takes_one_to_a_hundred_ids_in_order() {
        let read = serde_json::from_value::<TrashIdsRequest>;
        assert_eq!(read(json!({"ids": [7, 3]})).expect("valid").ids, [7, 3]);
        for (count, taken) in [(0, false), (1, true), (100, true), (101, false)] {
            let request = read(json!({ "ids": vec![7; count] }));
            assert_eq!(request.is_ok(), taken, "{count}");
        }
        for body in [
            json!([[7]]),
            json!([7]),
            json!({}),
            json!({"ids": 7}),
            json!({"ids": ["7"]}),
            json!({"ids": [7.5]}),
            json!({"ids": [7], "records": []}),
        ] {
            assert!(read(body.clone()).is_err(), "{body}");
        }
    }

    #[test]
    fn a_result_is_done_or_carries_the_refusal_s_envelope() {
        let result = |refusal| TrashStepResult {
            resource: "labels".to_owned(),
            id: 7,
            refusal,
        };
        let refusal = ErrorEnvelope::new(ErrorCode::NotFound);
        assert_eq!(
            serde_json::to_value(TrashStepResponse {
                results: vec![result(None), result(Some(refusal.clone()))],
            })
            .expect("serializes"),
            json!({"results": [
                {"resource": "labels", "id": 7, "refusal": null},
                {"resource": "labels", "id": 7, "refusal": refusal},
            ]})
        );
    }

    #[test]
    fn the_ids_are_numbers_in_typescript() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let config = ts_rs::Config::default();
        for declaration in [
            TrashRecordResponse::decl(&config),
            TrashRecordRef::decl(&config),
            TrashStepResult::decl(&config),
        ] {
            assert!(declaration.contains("id: number"), "{declaration}");
            assert!(!declaration.contains("bigint"), "{declaration}");
        }
        let ids = TrashIdsRequest::decl(&config);
        assert!(ids.contains("ids: Array<number>"), "{ids}");
    }
}
