//! The checks of the password hashing that a path spends, in CPU time, for
//! the tests that no answer's time tells whether a password was right or an
//! account exists (ADR 0023 §3; research: DECISIONS R39 (D171)).
//!
//! [`assert_same_hashing_cost`] measures paths against each other, so it
//! holds only for paths of a few hashes. Its tolerance is half of one hash,
//! while the CPU time of a path varies under load by an amount that grows
//! with the path: on a busy machine, a path of ten Argon2id verifications
//! varies from one run to the next by about one of them, so no number of
//! rounds that a test can afford tells nine from ten, and on a busy CI runner
//! even paths of three hashes, a password check and the hash of a new
//! password, differed by more than half of an Argon2id verification. A test
//! therefore times paths of one hash, or of a password check alone (one
//! bcrypt and one Argon2id hash), and proves every hash beyond that by
//! counting it instead. The code that spends more hashes takes the hashing
//! as an argument for that: the comparison of a typed recovery code its
//! verification (`users::find_open_recovery_code`,
//! `users::check_password_and_recovery_code`), the new codes' check their
//! hashing (`users::check_password_for_new_codes`), and the own password
//! change the hashing of the new password
//! (`users::Model::check_password_change_with`, below). A test gives it the
//! real hashing with a counter around it, and times one hash, or the
//! password's check, alone. Counting, unlike timing, gives the same answer
//! on every machine.
//!
//! The count is taken on the blocking helper, not on the model method that
//! runs it in a hashing permit. [`assert_hashing_cost_floor`] covers that
//! method: it checks that each of its paths costs, beyond its password
//! check, at least half of the hashes that the count proved. Load cannot
//! make that fail, and a method that skips the counted hashes, or stops
//! after a few of them, does not pass it. What the two leave out is a model
//! method that does not run its helper and still spends at least half of
//! the hashes.
//!
//! A single counted hash, the new password's of an own password change, has
//! no floor, which needs two. So that count is taken on the model method
//! that holds the permit, `users::Model::check_password_change_with`, which
//! takes the hashing, and `users::Model::check_password_change` only gives
//! it the real one. What that leaves out is a `check_password_change` that
//! no longer calls `check_password_change_with`: its answer shows that a
//! right current password gets a real hash of the new one, but nothing shows
//! that a wrong one still costs the new password's hash.

use std::time::Duration;

use backend3::models::users;
use rustix::time::{ClockId, clock_gettime};

/// What the dummy checks below hash.
const PASSWORD: &str = "any password";

/// An [`Instant`](std::time::Instant) of another clock: the CPU time that this
/// process has used, on all of its threads. The clock stands still while the
/// process waits for a CPU, so other work on the machine hardly changes what a
/// computation costs by it. `cargo nextest` runs each test in a process of its
/// own, so no other test adds to it.
struct CpuInstant(Duration);

impl CpuInstant {
    /// The CPU time used so far.
    fn now() -> Self {
        let used = clock_gettime(ClockId::ProcessCPUTime);
        Self(used.try_into().expect("CPU time is never negative"))
    }

    /// The CPU time used since this instant.
    fn elapsed(&self) -> Duration {
        let used = Self::now().0.checked_sub(self.0);
        used.expect("CPU time never goes back")
    }
}

/// Asserts that every one of `paths` costs the same, up to half of one hash.
///
/// - `paths`: the paths to compare, each of one hash or of a password check
///   alone, two hashes, at most (the module documentation says why).
/// - `run`: takes one of them once.
///
/// A path that skipped a bcrypt or an Argon2id hash which the others compute
/// would be cheaper by at least the cheaper of the two, so the dearest path may
/// cost at most half of that more than the cheapest. The cost is CPU time,
/// because the time that passes depends on how busy the machine is. A hash is
/// computation, so it shows a skipped one; it does not show a path that only
/// waits longer, for example for the database.
///
/// What counts is the cheapest run of each path: what load still does to a run
/// (a shared cache, a busy sibling of the CPU core) only ever makes it dearer.
pub async fn assert_same_hashing_cost<P: Copy>(paths: &[P], run: impl AsyncFn(P)) {
    let mut fastest = vec![Duration::MAX; paths.len()];
    let mut cheaper_check = Duration::MAX;
    // Even in CPU time, a busy machine can make every run of one path dearer
    // in the first rounds, which can hide a skipped check as well as look like
    // one: such a phase can last for several rounds. So no result counts before
    // the eighth. A path that skips a check then stays apart, but for a rare
    // run on a busy machine.
    for round in 1..=30 {
        for (path, fastest) in paths.iter().zip(&mut fastest) {
            let start = CpuInstant::now();
            run(*path).await;
            *fastest = start.elapsed().min(*fastest);
        }
        for dummy in [
            users::verify_dummy_password,
            users::verify_dummy_legacy_password,
        ] {
            let start = CpuInstant::now();
            dummy(PASSWORD);
            cheaper_check = cheaper_check.min(start.elapsed());
        }
        let spread = fastest
            .iter()
            .max()
            .expect("paths")
            .abs_diff(*fastest.iter().min().expect("paths"));
        if round >= 8 && spread < cheaper_check / 2 {
            return;
        }
    }
    panic!("the paths differ by more than half of {cheaper_check:?}: {fastest:?}");
}

/// How many times [`assert_hashing_cost_floor`] runs each path.
///
/// Only the cheapest run of a path counts, and load only makes a run dearer,
/// so more rounds cannot make a path that spends all its hashes fail. They
/// make a path that skipped most of them fail more surely: it passes only if
/// every one of its runs is several hashes dearer than it should be. Four
/// keep the cost of a path of ten hashes at a few seconds on a slow machine.
const FLOOR_ROUNDS: usize = 4;

/// Asserts that every one of `paths` costs at least what `beside` costs for
/// it and half of `hashes` Argon2id hashes or verifications (the two cost
/// the same).
///
/// - `paths`: the paths to check, each of many hashes.
/// - `hashes`: how many Argon2id hashes or verifications each path makes
///   besides what `beside` does, as a test has proven by counting them in
///   the blocking helper that the path runs (the module documentation says
///   why).
/// - `beside`: takes, for one of `paths`, what the path spends besides those
///   hashes, such as the password's check, once; `async |_| {}` when it
///   spends nothing else. The floor is above it, so that a path that skipped
///   the counted hashes fails whatever its password check costs: a bcrypt
///   hash costs several Argon2id verifications on some machines and about
///   one on others.
/// - `run`: takes one of them once.
///
/// The unit is the cheapest of the single Argon2id verifications that the
/// check measures, one after each run of a path, so that both see the same
/// load. A path that makes all of its hashes costs at least what `beside`
/// costs and that many units, because load only makes a run dearer, so it
/// passes with a margin of half of its hashes, far more than the noise of a
/// busy machine. A path that spends less than half of them beside `beside`,
/// for example one that skipped them, or stopped at the first, fails, but for
/// a run in which every one of its [`FLOOR_ROUNDS`] runs was dearer than it
/// should be by half of its hashes. It cannot tell a path that skipped a few
/// hashes: that is the count's part.
///
/// # Panics
///
/// When a path costs less than its floor, naming it by its index in
/// `paths`, and when `hashes` is less than two, which gives no floor.
pub async fn assert_hashing_cost_floor<P: Copy>(
    paths: &[P],
    hashes: usize,
    beside: impl AsyncFn(P),
    run: impl AsyncFn(P),
) {
    assert!(
        hashes >= 2,
        "a floor of half of {hashes} hashes checks nothing; time the path with \
         assert_same_hashing_cost"
    );
    let half = u32::try_from(hashes / 2).expect("a test counts fewer hashes than u32 holds");
    let mut fastest = vec![Duration::MAX; paths.len()];
    let mut fastest_beside = vec![Duration::MAX; paths.len()];
    let mut one = Duration::MAX;
    for _ in 0..FLOOR_ROUNDS {
        for (index, path) in paths.iter().enumerate() {
            let start = CpuInstant::now();
            run(*path).await;
            fastest[index] = start.elapsed().min(fastest[index]);
            let start = CpuInstant::now();
            beside(*path).await;
            fastest_beside[index] = start.elapsed().min(fastest_beside[index]);
            let start = CpuInstant::now();
            users::verify_dummy_password(PASSWORD);
            one = one.min(start.elapsed());
        }
    }
    for (index, (fastest, beside)) in fastest.iter().zip(&fastest_beside).enumerate() {
        // Half of `hashes` units, rounded down for an odd number, above what
        // the path spends besides them.
        let floor = *beside + one * half;
        assert!(
            *fastest >= floor,
            "path {index} cost {fastest:?}, below its floor of {floor:?} ({beside:?} beside the \
             hashes, and half of {hashes} hashes of {one:?} each): it skips most of them, or \
             does not run what the count proved"
        );
    }
}
