//! The generated `media_storage_folders` entity: what one folder at the top of
//! the uploads volume's served tree holds, and the files beside them and the
//! media trash in rows of their own (ADR 0019 §6).
//!
//! [`super::media_storage`] reads the rows and replaces them all at once; the
//! migration `m20261226_050000_media_storage` says what each column holds.

use sea_orm::entity::prelude::*;

pub use super::_entities::media_storage_folders::{ActiveModel, Column, Entity, Model};

/// The `media_storage_folders` entity, under the name Loco's generated models
/// use.
pub type MediaStorageFolders = Entity;

/// No save hooks: a row is never edited, only replaced with the others.
impl ActiveModelBehavior for ActiveModel {}
