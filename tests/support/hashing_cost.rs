//! A count of the password hashes that a path computes, for the tests that
//! no answer's time tells whether a password was right or an account exists
//! (ADR 0006 §4, "Same answer for every failure"; ADR 0023 §3; research:
//! DECISIONS R39 (D171)).
//!
//! Every function that hashes takes the hasher as an argument
//! (`backend3::models::password_hashing::PasswordHasher`), and the hashing
//! permits hold the one that a request hashes with. [`counted_hashing`]
//! gives a model test permits whose hasher makes the real computations and
//! writes each of them down, with the parameters that decide its cost, and
//! [`count_hashes_of`] does the same for the permits of a test's server.
//! A test then compares what a path computed with what every path must:
//! [`password_check`], or [`password_check_and`] some Argon2id hashes more.
//!
//! A count is exact, so a path that skips a single one of ten verifications
//! fails, and it is the same on an idle and on a busy machine. The time that
//! the hashes take is not: it varies under load by more than one of them.
//! What a count cannot see is a hash that is made past the hasher, which
//! `tests/architecture/password_hashing.rs` refuses in `src/`, and what a
//! path does besides hashing.

use std::sync::{Arc, Mutex};

use backend3::{
    domain::password_hash::{DUMMY_BCRYPT_HASH, DUMMY_PASSWORD_HASH},
    models::password_hashing::{Argon2idAndBcrypt, PasswordHasher, PasswordHashing},
};
use loco_rs::{app::AppContext, model::ModelResult};

/// One computed hash: its algorithm, with the parameters that decide what it
/// costs. Two equal ones cost the same, whatever the password and the hash
/// and whether they match.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hash {
    /// Argon2id, with the version and the `m`, `t` and `p` of its PHC string,
    /// such as `v=19$m=19456,t=2,p=1`. Making and verifying a hash is the same
    /// computation.
    Argon2id(String),
    /// bcrypt, with its cost, such as `10`.
    Bcrypt(String),
}

impl Hash {
    /// The computation that makes or verifies the PHC string `phc`, or `None`
    /// for a string that is none, for which nothing is computed.
    fn argon2id(phc: &str) -> Option<Self> {
        match phc.split('$').collect::<Vec<_>>()[..] {
            ["", "argon2id", version, parameters, _salt, _hash] => {
                Some(Self::Argon2id(format!("{version}${parameters}")))
            }
            _ => None,
        }
    }

    /// The computation that verifies the bcrypt hash `hash`, which the bcrypt
    /// crate could read.
    fn bcrypt(hash: &str) -> Self {
        let cost = hash.split('$').nth(2).expect("a bcrypt hash has a cost");
        Self::Bcrypt(cost.to_owned())
    }
}

/// What a counted hasher has computed. A clone reads the same count.
#[derive(Debug, Clone, Default)]
pub struct HashCount(Arc<Mutex<Vec<Hash>>>);

impl HashCount {
    /// The hashes computed since the last call, sorted, because the order
    /// says nothing about the cost.
    pub fn take(&self) -> Vec<Hash> {
        let mut hashes = std::mem::take(&mut *self.0.lock().expect("the count"));
        hashes.sort();
        hashes
    }

    /// Writes `hash` down.
    fn add(&self, hash: Hash) {
        self.0.lock().expect("the count").push(hash);
    }
}

/// The application's hasher, [`Argon2idAndBcrypt`], which also writes every
/// hash that it computes into its count.
impl PasswordHasher for HashCount {
    fn hash_argon2id(&self, password: &str) -> ModelResult<String> {
        let made = Argon2idAndBcrypt.hash_argon2id(password)?;
        self.add(Hash::argon2id(&made).expect("a PHC string"));
        Ok(made)
    }

    fn verify_argon2id(&self, password: &str, hash: &str) -> bool {
        if let Some(hash) = Hash::argon2id(hash) {
            self.add(hash);
        }
        Argon2idAndBcrypt.verify_argon2id(password, hash)
    }

    fn verify_bcrypt(&self, password: &str, hash: &str) -> Option<bool> {
        let matches = Argon2idAndBcrypt.verify_bcrypt(password, hash)?;
        self.add(Hash::bcrypt(hash));
        Some(matches)
    }
}

/// Hashing permits for a model test, those of [`super::hashing`], with the
/// count of what is hashed under them.
pub fn counted_hashing() -> (PasswordHashing, HashCount) {
    let count = HashCount::default();
    let hashing = super::hashing().with_hasher(Arc::new(count.clone()));
    (hashing, count)
}

/// Counts from now on what the test server with the context `ctx` hashes.
/// Its permits stay as many as they were.
///
/// - `ctx`: the server's context, whose permits `App::after_context` made and
///   every request takes from the shared store.
pub fn count_hashes_of(ctx: &AppContext) -> HashCount {
    let hashing = ctx.shared_store.get::<PasswordHashing>();
    let hashing = hashing.expect("App::after_context stores the permits");
    let count = HashCount::default();
    let hashing = hashing.with_hasher(Arc::new(count.clone()));
    ctx.shared_store.insert(hashing);
    count
}

/// `hashes` Argon2id hashes or verifications with the parameters of every
/// hash that backend3 stores, as [`HashCount::take`] gives them.
pub fn argon2id_hashes(hashes: usize) -> Vec<Hash> {
    let one = Hash::argon2id(DUMMY_PASSWORD_HASH).expect("a PHC string");
    vec![one; hashes]
}

/// What every check of a password costs, whatever it finds, as
/// [`HashCount::take`] gives it: one Argon2id hash with the parameters of
/// every hash that backend3 stores and one bcrypt hash with the cost of every
/// imported one.
pub fn password_check() -> Vec<Hash> {
    password_check_and(0)
}

/// [`password_check`] and `hashes` more Argon2id hashes, such as those of the
/// new codes of a set.
pub fn password_check_and(hashes: usize) -> Vec<Hash> {
    let mut all = argon2id_hashes(1 + hashes);
    all.push(Hash::bcrypt(DUMMY_BCRYPT_HASH));
    all
}
