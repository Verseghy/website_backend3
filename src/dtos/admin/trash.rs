//! The wire type of a trashed record's deletion (parity NEW-05; ADR 0011
//! §8), the same for every resource with a trash: a list that is asked for
//! the trash (`trashed=true`, `crate::domain::list_query::FilterKind::Trash`)
//! sends each row with a `deleted` member of this type, for the trash's
//! „Törölve” and „Törölte” columns. Every other answer of the resource leaves
//! the member out.

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use super::history::ActorResponse;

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
