//! The bound on what N5b's table and structure rules may add to a body
//! (data-migration.md §7.4, N5b).
//!
//! Most rules of the normaliser only take away or rename. A few of N5b's
//! write more than they read, because the editor stores a table and its
//! marks that way: a short row gets the cells it lacks, a mark around blocks
//! goes into each of them, and an outer mark is split where the order of the
//! marks asks for it. A small body can so ask for a huge one: a link of 2,000
//! characters around 100,000 paragraphs, or 1,000 cells over 100,000 empty
//! rows. N7's sanitiser refuses such a body, but only once it is built. So
//! the rules ask here first, and a body that would grow past the sanitiser's
//! output limit is refused as N7 refuses it, before the memory is taken.
//!
//! The same budget pays for the one piece of work that does not grow with
//! the body: a row of a table passes every cell that reaches it from above
//! (`table_grid.rs`, "Cost"), one step each.
//!
//! The limit, 8 MiB, is four times the largest body that the sanitiser takes,
//! and every legacy body is below that size (editor.md §7.2), so only a shape
//! like the ones above meets it.

use super::NormaliseError;
use crate::domain::rich_text::SanitizeError;

/// How much the rules of one pass may still write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Growth {
    /// The sanitiser's `max_output_bytes`.
    limit: usize,
    /// What the rules of this pass wrote so far.
    used: usize,
}

impl Growth {
    /// The budget of one pass.
    ///
    /// - `limit`: the policy's `max_output_bytes`.
    pub(super) const fn new(limit: usize) -> Self {
        Self { limit, used: 0 }
    }

    /// Takes `bytes` out of the budget, before they are written.
    ///
    /// - `bytes`: what a rule is about to write, or its steps over the rows
    ///   that a cell reaches.
    ///
    /// # Errors
    ///
    /// [`NormaliseError::SanitiseRefused`] with
    /// [`SanitizeError::OutputTooLarge`] when the budget is spent.
    pub(super) fn take(&mut self, bytes: usize) -> Result<(), NormaliseError> {
        self.used = self.used.saturating_add(bytes);
        if self.used > self.limit {
            return Err(NormaliseError::SanitiseRefused(
                SanitizeError::OutputTooLarge {
                    limit: self.limit,
                    actual: self.used,
                },
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_limit_itself_still_fits_and_nothing_wraps_around() {
        let mut growth = Growth::new(10);
        assert_eq!(growth.take(10), Ok(()));
        assert_eq!(growth.take(0), Ok(()));
        let refused = growth.take(1).expect_err("the budget is spent");
        assert_eq!(
            refused,
            NormaliseError::SanitiseRefused(SanitizeError::OutputTooLarge {
                limit: 10,
                actual: 11,
            })
        );
        assert!(growth.take(usize::MAX).is_err());
        assert!(growth.take(1).is_err(), "a spent budget stays spent");
    }

    proptest! {
        /// The budget refuses exactly from the step that passes the limit.
        #[test]
        fn a_step_is_refused_once_the_sum_passes_the_limit(
            limit in 0_usize..500,
            steps in prop::collection::vec(0_usize..100, 0..20),
        ) {
            let mut growth = Growth::new(limit);
            let mut sum = 0;
            for step in steps {
                sum += step;
                prop_assert_eq!(growth.take(step).is_ok(), sum <= limit);
            }
        }
    }
}
