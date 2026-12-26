//! The generated `media_storage_scans` entity: when the last good scan of the
//! uploads volume began, and when the last failed one did (ADR 0019 §6).
//!
//! [`super::media_storage`] reads and writes the one row; the migration
//! `m20261226_050000_media_storage` says what each column holds.

use sea_orm::entity::prelude::*;

pub use super::_entities::media_storage_scans::{ActiveModel, Column, Entity, Model};

/// The `media_storage_scans` entity, under the name Loco's generated models
/// use.
pub type MediaStorageScans = Entity;

/// No save hooks: the row is written with SQL of [`super::media_storage`]'s
/// own, which compares the times of two scans as it writes.
impl ActiveModelBehavior for ActiveModel {}
