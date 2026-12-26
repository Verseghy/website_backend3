//! The shared form and validation rules on every write of the admin API
//! (parity SHR-07, SHR-09, SHR-10 and SHR-13; ADR 0004, ADR 0005,
//! ADR 0009).
//!
//! `support::form_rules` sends the requests and reads the live schema;
//! [`registry`] says how each write is made and which fields it has; and
//! `tests/fixtures/form_fields.json` says which of them the server requires,
//! for this test and for the admin's. A new resource, route, member, column
//! or CHECK that nobody registered fails here with its name. [`proof`] shows
//! that each check finds what it is for.

mod proof;
mod registry;

use axum::http::Method;
use backend3::{
    controllers::admin::routes::table,
    domain::{authz::Role, origin::is_write_method},
    models::users::hash_password,
};
use sea_orm::ActiveValue;

use super::admin_media_upload::use_volume;
use crate::support::{
    admin_probe::account_with,
    form_rules::{Bench, deviations, listed_inputs, unregistered},
    with_server,
};

/// The address of the account that calls every write.
const EMAIL: &str = "admin@example.test";

/// Every route of the application that writes, by method and path.
fn writing_routes() -> Vec<(Method, String)> {
    table()
        .iter()
        .filter(|route| is_write_method(route.method().as_str()))
        .map(|route| (route.method().clone(), route.path()))
        .collect()
}

/// One pass over every resource, on one database: a second test would only
/// create the same records again.
#[tokio::test]
async fn every_admin_write_keeps_the_shared_form_rules() {
    with_server(|server, ctx| async move {
        let volume = use_volume(&ctx, 0);
        let hash = hash_password(registry::PASSWORD).expect("hash the password");
        let admin = account_with(&ctx, EMAIL, &[Role::Admin], &[], |user| {
            user.password_hash = ActiveValue::Set(Some(hash));
        })
        .await;
        let bench = Bench {
            server: &server,
            ctx: &ctx,
            user_id: admin.id,
        };
        let registry = registry::registry(&bench, &volume, EMAIL).await;
        let lines = listed_inputs();

        let mut found = unregistered(&bench, &registry, &writing_routes(), &lines).await;
        found.extend(deviations(&bench, &registry, &lines).await);
        assert!(
            found.is_empty(),
            "{} deviations from the shared form rules (register a new write, field or column in \
             tests/requests/admin_form_rules/registry.rs):\n{}",
            found.len(),
            found.join("\n")
        );
    })
    .await;
}
