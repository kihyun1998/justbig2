//! Allocation budget for one decode.

use crate::error::{Jbig2Error, Result};

/// The bytes one decode may still allocate for bitmaps and symbol
/// dictionary slots.
///
/// Every charge is cumulative: memory freed during the decode is not given
/// back. A charge that would pass the limit fails with
/// [`Jbig2Error::LimitExceeded`] and leaves the budget unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Budget {
    remaining: Option<usize>,
}

impl Budget {
    /// A budget with no limit.
    pub fn unlimited() -> Self {
        Budget { remaining: None }
    }

    /// A budget of `limit` bytes.
    pub fn new(limit: usize) -> Self {
        Budget {
            remaining: Some(limit),
        }
    }

    /// Take `bytes` from the budget, or fail with
    /// [`Jbig2Error::LimitExceeded`] if fewer remain.
    pub fn charge(&mut self, bytes: usize) -> Result<()> {
        if let Some(remaining) = self.remaining {
            if bytes > remaining {
                return Err(Jbig2Error::LimitExceeded);
            }
            self.remaining = Some(remaining - bytes);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn remaining(&self) -> Option<usize> {
        self.remaining
    }
}
