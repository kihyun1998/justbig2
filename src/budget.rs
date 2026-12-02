//! Allocation budget for one decoder.

use crate::error::{Jbig2Error, Result};

/// The bytes that may still be allocated. A decoder holds one for its whole
/// life and charges what [`decode_with_limit`](crate::decode_with_limit)
/// lists; a budget-taking function charges what it allocates.
///
/// Every charge is cumulative: memory freed during the decode is not given
/// back. A charge that would pass the limit fails with
/// [`Jbig2Error::LimitExceeded`] and leaves the budget unchanged.
#[derive(Debug, PartialEq, Eq, Default)]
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

    pub(crate) fn charge_slots<T>(&mut self, n: u32, overflow: &'static str) -> Result<()> {
        let bytes = usize::try_from(n)
            .ok()
            .and_then(|n| n.checked_mul(core::mem::size_of::<T>()))
            .filter(|&bytes| bytes <= isize::MAX as usize)
            .ok_or_else(|| Jbig2Error::InvalidData(overflow.into()))?;
        self.charge(bytes)
    }

    #[cfg(test)]
    pub(crate) fn remaining(&self) -> Option<usize> {
        self.remaining
    }
}
