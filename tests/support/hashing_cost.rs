//! The check that several paths spend the same password hashing, for the
//! tests that no answer's time tells whether a password was right or an
//! account exists (ADR 0023 §3; research: DECISIONS R39 (D171)).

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
/// - `paths`: the paths to compare.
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
