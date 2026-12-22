//! Wire types of the admin API under `/api/admin` (ADR 0005, ADR 0021 §4).
//!
//! Every type here derives `ts_rs::TS` with
//! `#[ts(export, export_to = "../admin/src/bindings/")]`, so the admin UI gets
//! a compile-checked TypeScript copy. 64-bit integer fields carry
//! `#[ts(type = "number")]` (ADR 0005 §3).

pub mod account;
pub mod auth;
pub mod authors;
pub mod authz;
pub mod banners;
pub mod canteen_days;
pub mod canteen_weeks;
pub mod colleagues;
pub mod content;
pub mod credentials;
pub mod dashboard;
pub mod diaktoll;
pub mod dishes;
pub mod error;
pub mod events;
pub mod history;
pub mod labels;
pub mod list;
pub mod media;
pub mod menu_items;
pub mod notices;
pub mod pages;
pub mod posts;
pub mod site_settings;
pub mod trash;
pub mod two_factor;
pub mod users;
pub mod write;
