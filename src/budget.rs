//! Allocation budget for one decoder.

use alloc::vec::Vec;

use crate::error::{Jbig2Error, Result};

const FIRST_ROOM: usize = 4;
const LIST_OVERFLOW: &str = "list size overflows";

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
        let n = usize::try_from(n).map_err(|_| Jbig2Error::InvalidData(overflow.into()))?;
        self.charge_items::<T>(n, overflow)
    }

    pub(crate) fn charge_items<T>(&mut self, n: usize, overflow: &'static str) -> Result<()> {
        let bytes = n
            .checked_mul(core::mem::size_of::<T>())
            .filter(|&bytes| bytes <= isize::MAX as usize)
            .ok_or_else(|| Jbig2Error::InvalidData(overflow.into()))?;
        self.charge(bytes)
    }

    pub(crate) fn list_of<T>(&mut self, n: usize) -> Result<Vec<T>> {
        self.charge_items::<T>(n, LIST_OVERFLOW)?;
        Ok(Vec::with_capacity(n))
    }

    pub(crate) fn make_room<T>(&mut self, list: &mut Vec<T>) -> Result<()> {
        if list.len() < list.capacity() {
            return Ok(());
        }
        let room = list.capacity().saturating_mul(2).max(FIRST_ROOM);
        self.charge_items::<T>(room, LIST_OVERFLOW)?;
        list.reserve_exact(room - list.len());
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn remaining(&self) -> Option<usize> {
        self.remaining
    }
}
