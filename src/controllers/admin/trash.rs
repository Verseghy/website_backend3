//! The global trash, „Lomtár” across all types (parity NEW-05; ADR 0011 §6,
//! §8): its list, `GET /api/admin/trash`, and the two bulk steps,
//! `POST /api/admin/trash/restore` and `POST /api/admin/trash/purge`, which
//! the screen uses for a single record too. Beside it, the bulk steps of one
//! resource's list (ADR 0056): the selected rows into the trash,
//! `POST /api/admin/<resource>/delete` ([`delete_ids`]), and their
//! „Visszavonás”, `POST /api/admin/<resource>/restore` ([`restore_ids`]). The
//! two are generic over the type, so a resource adds them with two lines of
//! the route table.
//!
//! **The registry.** [`REGISTRY`] lists every type with a trash. A resource
//! joins with one line there and implements [`TrashedType`] in its own
//! controller (recipe 13 of the project skill); `assert_trash_routes` of
//! `tests/support/trash.rs`, which every resource with a trash runs, fails
//! until it has.
//!
//! **The steps are the resource's own.** [`TrashedType::move_to_trash`],
//! [`TrashedType::restore`] and [`TrashedType::purge`] are the functions
//! behind the resource's own routes for one record, so a record is refused
//! here for the same reasons and with the same envelope.
//!
//! **Who may do what** (ADR 0011 §6). The list and the restore ask for `view
//! logs` ([`VIEW`]), the purge for the `admin` role ([`PURGE`]); the route
//! table checks both. A restore also asks, record by record, for what the
//! record's own restore route asks ([`TrashedType::restore_requires`]), and a
//! record that the account may not restore is refused as `forbidden`. The
//! list shows the records of every type to every account with `view logs`.
//! A resource's bulk steps ask for what its delete and its restore of one
//! record ask, in the route table, and never for `view logs`: an editor
//! without it deletes several records and undoes that.
//!
//! **One transaction per record.** The records are taken one after the other,
//! each in a transaction of its own: a purge marks its transaction as a
//! permanent delete, which must be the outermost one, and a refused record
//! must not undo the others. So the answer is `200` with one result per
//! record, refused ones included. All entries carry the request's id, which
//! groups them in the activity log (ADR 0011 §5). A database failure ends the
//! request with a `500`; the records before it keep their step.

use axum::{
    Extension, Json,
    extract::{RawQuery, rejection::JsonRejection},
};
use loco_rs::{controller::middleware::request_id::LocoRequestId, prelude::*};
use sea_orm::sea_query::SelectStatement;

use super::{
    authors, banners, canteen_days, colleagues, diaktoll, dishes, envelope_response, events,
    history::deletion_response, json_rejection_response, labels, media_trash, menu_items, notices,
    pages, posts, request_id_of, session::AdminSession, users,
};
use crate::{
    controllers::error::HandlerResult,
    domain::{
        activity::Actor,
        authz::{Permission, Requirement},
        list_query,
        trash::LIST,
    },
    dtos::admin::{
        error::{ErrorCode, ErrorEnvelope},
        list::{ListResponse, list_query_error_envelope},
        trash::{
            TrashIdsRequest, TrashRecordRef, TrashRecordResponse, TrashStepRequest,
            TrashStepResponse, TrashStepResult,
        },
    },
    models::global_trash,
};

/// What the list and the restore ask of the account: `view logs` (ADR 0007
/// §4, ADR 0011 §6).
pub const VIEW: Requirement = Requirement::Permission(Permission::ViewLogs);

/// What the permanent delete asks of the account: the `admin` role (ADR 0007
/// §2).
pub const PURGE: Requirement = Requirement::AdminRole;

/// Every type of record with a trash, in the order the resources joined: what
/// the global trash lists, restores and purges, and what the resources' own
/// bulk steps take.
pub const REGISTRY: &[&dyn TrashedType] = &[
    &labels::LabelTrash,
    &authors::AuthorTrash,
    &users::UserTrash,
    &posts::PostTrash,
    &pages::PageTrash,
    &events::EventTrash,
    &diaktoll::DiaktollTrash,
    &banners::BannerTrash,
    &dishes::DishTrash,
    &colleagues::ColleagueTrash,
    &menu_items::MenuItemTrash,
    &canteen_days::CanteenDayTrash,
    &notices::NoticeTrash,
    &media_trash::MediaTrash,
];

/// What a step did with one record: `T`, or the envelope that says why the
/// record was left as it was.
pub type StepOutcome<T> = std::result::Result<T, ErrorEnvelope>;

/// Who takes a step, and with what.
pub struct StepCaller<'a> {
    /// The application context.
    pub ctx: &'a AppContext,
    /// The checked session. Its grants decide the record-level rules, such as
    /// `publish posts` for a published post (ADR 0007 §5).
    pub session: &'a AdminSession,
    /// Loco's request id, which every entry of the request records.
    pub request_id: Option<String>,
}

impl StepCaller<'_> {
    /// The signed-in account as the actor of the step.
    #[must_use]
    pub const fn actor(&self) -> Actor {
        Actor::User(self.session.user.id)
    }
}

/// A type of record with a trash, as the global trash sees it: a resource
/// implements it on a unit struct in its controller and joins [`REGISTRY`].
#[async_trait::async_trait]
pub trait TrashedType: Sync {
    /// The type's ra-core resource name, the key of its access row
    /// (`domain::authz::RESOURCE_ACCESS`): its table's name, the
    /// `ENTITY_TYPE` of its revisions, whatever the path of its routes.
    fn resource(&self) -> &'static str;

    /// What a restore of one of its records asks of the account: the
    /// requirement of the resource's own restore route.
    fn restore_requires(&self) -> Requirement;

    /// The select of its records in the trash, from
    /// [`global_trash::trashed_rows`].
    ///
    /// # Errors
    ///
    /// As for [`global_trash::trashed_rows`].
    fn rows(&self) -> ModelResult<SelectStatement>;

    /// Whether a live record of the type has an id that its delete names:
    /// `true` for every type but the media trash, whose live files and
    /// folders have paths, so that their delete names those
    /// (`super::media_trash::delete`, ADR 0110) and the type has no
    /// `/{id}` delete route and no [`delete_ids`].
    fn deletes_by_id(&self) -> bool {
        true
    }

    /// Moves one live record to the trash in a transaction of its own, as the
    /// resource's own delete route does. The route has checked what a delete
    /// asks of the account.
    ///
    /// - `caller`: who deletes it.
    /// - `id`: the record's id, unchecked.
    ///
    /// # Errors
    ///
    /// An internal error when the database fails.
    async fn move_to_trash(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>>;

    /// Restores one record in a transaction of its own, as the resource's own
    /// route does. The caller has checked [`TrashedType::restore_requires`].
    ///
    /// - `caller`: who restores it.
    /// - `id`: the record's id, unchecked.
    ///
    /// # Errors
    ///
    /// An internal error when the database fails.
    async fn restore(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>>;

    /// Deletes one record for good in a transaction of its own, as the
    /// resource's own route does. The account has the `admin` role.
    ///
    /// Every type has one, as its own route does: the accounts' is their
    /// anonymisation, which keeps the row (ADR 0011 §6). It is not a default
    /// body, so that a resource cannot forget to join it.
    ///
    /// - `caller`: who deletes it.
    /// - `id`: the record's id, unchecked.
    ///
    /// # Errors
    ///
    /// An internal error when the database fails.
    async fn purge(&self, caller: &StepCaller<'_>, id: i64) -> Result<StepOutcome<()>>;
}

/// The bulk steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// „Törlés”, into the trash; only a resource's own list has it.
    Delete,
    /// „Visszaállítás”.
    Restore,
    /// „Végleges törlés”.
    Purge,
}

/// `GET /api/admin/trash`: one page of the records in the trash, of every
/// type, and their total, the latest deletion first.
///
/// - `ctx`: the application context; the handler takes the database from it.
/// - `query`: the raw query string, read by the list contract
///   ([`crate::domain::trash::LIST`]). A refused one is a `422` that names the
///   parameter.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn list(State(ctx): State<AppContext>, RawQuery(query): RawQuery) -> HandlerResult {
    let query = match list_query::parse(&LIST, query.as_deref()) {
        Ok(query) => query,
        Err(error) => return Ok(envelope_response(list_query_error_envelope(&error))),
    };
    let types = REGISTRY
        .iter()
        .map(|kind| kind.rows())
        .collect::<ModelResult<_>>()?;
    let page = global_trash::page(&ctx.db, types, &query).await?;
    Ok(format::json(ListResponse {
        total: page.total,
        data: page
            .rows
            .into_iter()
            .map(|record| TrashRecordResponse {
                resource: record.resource,
                id: record.id,
                label: record.label,
                deleted: deletion_response(record.deletion),
            })
            .collect(),
    })?)
}

/// `POST /api/admin/trash/restore`: brings records back from the trash, each
/// as its resource's own restore does, and answers `200` with one result per
/// record.
///
/// - `ctx`: the application context.
/// - `session`: the checked admin session; its account is the actor, and its
///   grants decide which records it may restore.
/// - `request_id`: Loco's request id, which every entry records.
/// - `body`: the records, a [`TrashStepRequest`]; anything else is
///   `422 invalid_body`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn restore(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<TrashStepRequest>, JsonRejection>,
) -> HandlerResult {
    let caller = StepCaller {
        ctx: &ctx,
        session: &session,
        request_id: request_id_of(request_id),
    };
    take_all(Step::Restore, &caller, body.map(named)).await
}

/// `POST /api/admin/trash/purge`, „Végleges törlés”: deletes records in the
/// trash for good, each as its resource's own purge does, and answers `200`
/// with one result per record.
///
/// - `ctx`: the application context.
/// - `session`: the checked admin session, of an account with the `admin`
///   role ([`PURGE`]); its account is the actor.
/// - `request_id`: Loco's request id, which every entry records.
/// - `body`: the records, a [`TrashStepRequest`]; anything else is
///   `422 invalid_body`.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
#[debug_handler]
pub async fn purge(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<TrashStepRequest>, JsonRejection>,
) -> HandlerResult {
    let caller = StepCaller {
        ctx: &ctx,
        session: &session,
        request_id: request_id_of(request_id),
    };
    take_all(Step::Purge, &caller, body.map(named)).await
}

/// `POST /api/admin/<resource>/delete`: moves several live records of `T` to
/// the trash, each as the resource's own delete does, and answers `200` with
/// one result per record (ADR 0056).
///
/// - `ctx`: the application context.
/// - `session`: the checked admin session, of an account that may delete the
///   resource's records; its account is the actor.
/// - `request_id`: Loco's request id, which every entry records.
/// - `body`: the ids, a [`TrashIdsRequest`]; anything else is
///   `422 invalid_body`.
///
/// No `#[debug_handler]`, which takes no generic function.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
pub async fn delete_ids<T: TrashedType + Default>(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<TrashIdsRequest>, JsonRejection>,
) -> HandlerResult {
    let caller = StepCaller {
        ctx: &ctx,
        session: &session,
        request_id: request_id_of(request_id),
    };
    take_all(Step::Delete, &caller, body.map(of_type::<T>)).await
}

/// `POST /api/admin/<resource>/restore`: brings several records of `T` back
/// from the trash, each as the resource's own restore does, and answers `200`
/// with one result per record (ADR 0056). It is the „Visszavonás” of
/// [`delete_ids`], which names exactly the records that moved, the last one
/// first.
///
/// - `ctx`, `request_id`, `body`: as for [`delete_ids`].
/// - `session`: the checked admin session, of an account that may restore the
///   resource's records; its account is the actor.
///
/// # Errors
///
/// An internal error (`500`) when the database fails.
pub async fn restore_ids<T: TrashedType + Default>(
    State(ctx): State<AppContext>,
    session: AdminSession,
    request_id: Option<Extension<LocoRequestId>>,
    body: std::result::Result<Json<TrashIdsRequest>, JsonRejection>,
) -> HandlerResult {
    let caller = StepCaller {
        ctx: &ctx,
        session: &session,
        request_id: request_id_of(request_id),
    };
    take_all(Step::Restore, &caller, body.map(of_type::<T>)).await
}

/// The records that a global step names.
///
/// - `request`: the body.
fn named(Json(request): Json<TrashStepRequest>) -> Vec<TrashRecordRef> {
    request.records
}

/// The records of `T` that a resource's bulk step names.
///
/// - `request`: the body.
fn of_type<T: TrashedType + Default>(Json(request): Json<TrashIdsRequest>) -> Vec<TrashRecordRef> {
    let resource = T::default().resource();
    request
        .ids
        .into_iter()
        .map(|id| TrashRecordRef {
            resource: resource.to_owned(),
            id,
        })
        .collect()
}

/// Takes `step` with every record of the request, in its order, and answers
/// the results.
///
/// - `step`: the step.
/// - `caller`: who takes it.
/// - `records`: the request's records, or why axum could not read them.
async fn take_all(
    step: Step,
    caller: &StepCaller<'_>,
    records: std::result::Result<Vec<TrashRecordRef>, JsonRejection>,
) -> HandlerResult {
    let records = match records {
        Ok(records) => records,
        Err(rejection) => return Ok(json_rejection_response(&rejection)),
    };
    let mut results = Vec::with_capacity(records.len());
    for TrashRecordRef { resource, id } in records {
        let refusal = take(step, caller, &resource, id).await?.err();
        results.push(TrashStepResult {
            resource,
            id,
            refusal,
        });
    }
    Ok(format::json(TrashStepResponse { results })?)
}

/// Takes `step` with one record. A type that has not joined [`REGISTRY`] has
/// no record, so it is `not_found`, like an id that names none.
///
/// - `step`: the step.
/// - `caller`: who takes it.
/// - `resource`: the record's type, as the request named it.
/// - `id`: the record's id.
async fn take(
    step: Step,
    caller: &StepCaller<'_>,
    resource: &str,
    id: i64,
) -> Result<StepOutcome<()>> {
    let Some(kind) = REGISTRY.iter().find(|kind| kind.resource() == resource) else {
        return Ok(Err(ErrorEnvelope::new(ErrorCode::NotFound)));
    };
    match step {
        Step::Delete => kind.move_to_trash(caller, id).await,
        // Before the record is looked up, as the resource's own route does:
        // the refusal says nothing about the record.
        Step::Restore if !kind.restore_requires().is_met_by(&caller.session.grants) => {
            Ok(Err(ErrorEnvelope::new(ErrorCode::Forbidden)))
        }
        Step::Restore => kind.restore(caller, id).await,
        Step::Purge => kind.purge(caller, id).await,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{
        controllers::admin::routes::{AdminRoute, table},
        domain::authz::{AccessAction, RESOURCE_ACCESS},
    };

    #[test]
    fn every_type_joins_once_under_the_name_of_its_access_row() {
        let names: BTreeSet<_> = REGISTRY.iter().map(|kind| kind.resource()).collect();
        assert_eq!(names.len(), REGISTRY.len(), "a type joined twice");
        for name in names {
            // The screen asks the access map about the record's resource.
            let offers_restore = RESOURCE_ACCESS
                .iter()
                .find(|row| row.resource == name)
                .is_some_and(|row| {
                    row.rules
                        .iter()
                        .any(|rule| rule.action == AccessAction::Restore)
                });
            assert!(offers_restore, "{name} has no access row with `restore`");
        }
    }

    /// The reads that serve a step of the trash without taking it, each with
    /// the resource whose delete asks first, in the table's order: the
    /// numbers of live posts that the questions of a label's delete and of
    /// the delete of several selected labels show (parity LBL-04, ADR 0011
    /// §3), and the records that name a media library entry, which the
    /// delete's question shows as the rename's and the move's do (ADR
    /// 0015 §5, References), or each of several entries, which is a `POST`
    /// for its paths alone and changes nothing. They ask what the delete
    /// asks, so they serve its action for the access map; [`routes_of`]
    /// leaves them out, and
    /// `only_the_known_reads_serve_a_step_without_taking_it` holds the list
    /// to the table.
    const QUESTION_READS: [(&str, &str, &str); 4] = [
        ("GET", "/api/admin/labels/{id}/usage", "labels"),
        ("GET", "/api/admin/labels/usage", "labels"),
        ("GET", "/api/admin/media/references", "media"),
        ("POST", "/api/admin/media/references", "media"),
    ];

    /// Whether `route` is one of the [`QUESTION_READS`].
    fn is_question_read(route: &AdminRoute) -> bool {
        QUESTION_READS
            .iter()
            .any(|(method, path, _)| *route.method() == *method && *path == route.path())
    }

    /// The type with a trash called `resource`.
    fn kind_of(resource: &str) -> &'static dyn TrashedType {
        *REGISTRY
            .iter()
            .find(|kind| kind.resource() == resource)
            .unwrap_or_else(|| panic!("{resource} has a trash"))
    }

    /// The path of `kind`'s routes: its resource name, the table's, with
    /// hyphens for underscores, as the route table writes every resource
    /// (`diaktoll_issues` under `/api/admin/diaktoll-issues`).
    fn api_path(kind: &dyn TrashedType) -> String {
        format!("/api/admin/{}", kind.resource().replace('_', "-"))
    }

    /// Whether `route` serves `action` of `kind`'s resource.
    fn serves(route: &AdminRoute, kind: &dyn TrashedType, action: AccessAction) -> bool {
        route
            .serves()
            .iter()
            .any(|served| served.resource == kind.resource() && served.actions.contains(&action))
    }

    /// The paths and requirements of the routes that take the step `action`
    /// of `kind`'s resource, in the table's order: those that serve it, but
    /// for the [`QUESTION_READS`].
    fn routes_of(kind: &dyn TrashedType, action: AccessAction) -> Vec<(String, Requirement)> {
        table()
            .iter()
            .filter(|route| !is_question_read(route) && serves(route, kind, action))
            .map(|route| (route.path(), route.requirement()))
            .collect()
    }

    #[test]
    fn only_the_known_reads_serve_a_step_without_taking_it() {
        let steps = [
            AccessAction::Delete,
            AccessAction::Restore,
            AccessAction::Purge,
        ];
        // Every read that serves a step of a type with a trash is one of
        // them, so a new one is a decision of its own, not hidden here. A
        // `POST` that is not among them is taken for a step, whose routes the
        // next test holds to the table.
        let reads: Vec<(String, Requirement)> = table()
            .iter()
            .filter(|route| *route.method() == axum::http::Method::GET || is_question_read(route))
            .filter(|route| {
                REGISTRY
                    .iter()
                    .any(|kind| steps.iter().any(|action| serves(route, *kind, *action)))
            })
            .map(|route| (route.path(), route.requirement()))
            .collect();
        // Each asks what its type's delete asks, and serves the delete only.
        let expected: Vec<(String, Requirement)> = QUESTION_READS
            .iter()
            .map(|(_, path, resource)| {
                let delete_requires = routes_of(kind_of(resource), AccessAction::Delete)
                    .first()
                    .map_or_else(
                        || panic!("{resource} has a delete"),
                        |(_, requirement)| *requirement,
                    );
                ((*path).to_owned(), delete_requires)
            })
            .collect();
        assert_eq!(reads, expected);
        for (method, path, resource) in QUESTION_READS {
            let kind = kind_of(resource);
            let route = table()
                .into_iter()
                .find(|route| *route.method() == *method && route.path() == path)
                .unwrap_or_else(|| panic!("{path} is in the table"));
            assert!(serves(&route, kind, AccessAction::Delete), "{path}");
            assert!(!serves(&route, kind, AccessAction::Restore), "{path}");
            assert!(!serves(&route, kind, AccessAction::Purge), "{path}");
        }
    }

    #[test]
    fn every_type_deletes_and_restores_one_record_and_several_with_one_requirement() {
        for kind in REGISTRY {
            let path = api_path(*kind);
            let delete = routes_of(*kind, AccessAction::Delete);
            let Some((_, delete_requires)) = delete.first().cloned() else {
                panic!("{path} has no delete route");
            };
            if kind.deletes_by_id() {
                assert_eq!(
                    delete,
                    [
                        (format!("{path}/{{id}}"), delete_requires),
                        (format!("{path}/delete"), delete_requires),
                    ]
                );
            } else {
                // The media library's entries: one route, which takes their
                // paths, for a row and for the ticked rows (ADR 0110).
                assert_eq!(delete, [(format!("{path}/delete"), delete_requires)]);
            }
            // The global trash asks for it too.
            assert_eq!(
                routes_of(*kind, AccessAction::Restore),
                [
                    (format!("{path}/{{id}}/restore"), kind.restore_requires()),
                    (format!("{path}/restore"), kind.restore_requires()),
                ]
            );
        }
    }

    #[test]
    fn every_type_has_a_purge_route_of_its_own_for_the_admin_role() {
        // ADR 0007 §2, ADR 0011 §6: the global trash's purge takes each
        // record as its type's own route does, the accounts' anonymisation
        // included, so every type has that route.
        for kind in REGISTRY {
            let path = api_path(*kind);
            assert_eq!(
                routes_of(*kind, AccessAction::Purge),
                [(format!("{path}/{{id}}/purge"), PURGE)],
                "{path}"
            );
        }
    }

    #[test]
    fn every_type_gives_its_rows() {
        for kind in REGISTRY {
            assert!(kind.rows().is_ok(), "{}", kind.resource());
        }
    }
}
