//! Request tests through Loco's test server, so every response passes the
//! whole middleware stack exactly as in production.

mod admin_authors;
mod admin_authz;
mod admin_labels;
mod admin_labels_trash;
mod admin_labels_write;
mod admin_media;
mod admin_origin;
mod admin_routes;
mod admin_ui;
mod admin_users;
mod auth_activity;
mod auth_legacy_password;
mod auth_login;
mod auth_logout;
mod auth_refresh;
mod auth_session;
mod auth_throttle;
mod auth_token;
mod authz_matrix;
mod media_upload;
mod metrics;
mod not_found;
mod openapi;
mod public_caching;
mod public_fixtures;
mod public_global;
mod public_harness;
mod public_router;
mod request_id;
mod retired_routes;
mod security_headers;
mod site;
mod starter_auth;
mod storage;
mod trailing_slash;
