//! The random source of the credentials that backend3 issues: the token of a
//! one-time reset link and a temporary password (ADR 0006 §5). A model module
//! without an entity (ADR 0008 rule 5): the operating system's random source
//! is an external system, which `src/domain/` may not read (rule 1), and two
//! callers share it, the credentials of `controllers::admin::credentials`
//! and the temporary password of the `create_account` task
//! (`crate::tasks::create_account`, parity AUTH-09). Tasks may depend on
//! models but not on controllers (ADR 0008, "Allowed dependencies"), so the
//! one generator of each credential lives here.
//!
//! What a credential looks like is pure and lives in
//! [`crate::domain::credentials`], which takes the random bytes as an
//! argument; this module only reads them. Neither function writes the
//! credential anywhere: the caller shows it once and stores only its hash.

use loco_rs::model::{ModelError, ModelResult};

use crate::domain::credentials::{
    RESET_TOKEN_BYTES, ResetToken, TEMPORARY_PASSWORD_LENGTH, TemporaryPassword,
};

/// The token of a new reset link, from the operating system's random source.
///
/// # Errors
///
/// [`ModelError::Message`] when the random source fails. The message names
/// the credential and the source's own error, never any random byte.
pub fn new_reset_token() -> ModelResult<ResetToken> {
    let mut random = [0; RESET_TOKEN_BYTES];
    getrandom::fill(&mut random).map_err(|error| {
        ModelError::Message(format!("no random bytes for a reset link: {error}"))
    })?;
    Ok(ResetToken::from_random(random))
}

/// A new temporary password, from the operating system's random source: the
/// one generator of every temporary password, the one that an `edit users`
/// holder issues in the admin and the one that the `create_account` task
/// issues.
///
/// # Errors
///
/// [`ModelError::Message`] when the random source fails. The message names
/// the credential and the source's own error, never any random byte.
pub fn new_temporary_password() -> ModelResult<TemporaryPassword> {
    let mut random = [0; TEMPORARY_PASSWORD_LENGTH];
    getrandom::fill(&mut random).map_err(|error| {
        ModelError::Message(format!("no random bytes for a temporary password: {error}"))
    })?;
    Ok(TemporaryPassword::from_random(random))
}
