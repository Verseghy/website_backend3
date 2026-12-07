//! The generated `login_throttle_accounts` entity: one counter of failed
//! sign-ins per typed e-mail address (ADR 0023 §3).
//!
//! [`super::login_throttle`] reads and writes the rows, with the rules of
//! `crate::domain::throttle`; the migration
//! `m20261207_090000_login_throttle_accounts` says what each column holds.

use sea_orm::entity::prelude::*;

pub use super::_entities::login_throttle_accounts::{ActiveModel, Column, Entity, Model};

/// The `login_throttle_accounts` entity, under the name Loco's generated
/// models use.
pub type LoginThrottleAccounts = Entity;

/// No save hooks: the rows are written with SQL of
/// [`super::login_throttle`]'s own, which lets PostgreSQL compute the key.
impl ActiveModelBehavior for ActiveModel {}
