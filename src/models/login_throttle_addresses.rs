//! The generated `login_throttle_addresses` entity: the recent failed
//! sign-ins of one client address, or of one /64 network for IPv6 (ADR 0023
//! §3, ADR 0050 §3).
//!
//! [`super::login_throttle`] reads and writes the rows, with the rules of
//! `crate::domain::throttle`; the migration
//! `m20261208_000000_login_throttle_addresses` says what each column holds.

use sea_orm::entity::prelude::*;

pub use super::_entities::login_throttle_addresses::{ActiveModel, Column, Entity, Model};

/// The `login_throttle_addresses` entity, under the name Loco's generated
/// models use.
pub type LoginThrottleAddresses = Entity;

/// No save hooks: the rows are written with SQL of
/// [`super::login_throttle`]'s own, which locks a row as it reads it.
impl ActiveModelBehavior for ActiveModel {}
