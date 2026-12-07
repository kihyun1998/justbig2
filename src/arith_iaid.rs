//! Arithmetic IAID (symbol ID) decoder (ITU-T T.88 Annex A.3).

use alloc::vec;
use alloc::vec::Vec;

use crate::arith::{ArithCx, ArithState};
use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};

/// IAID (Index of A IDentifier) decoding context.
pub struct ArithIaidCtx {
    sbsymcodelen: u8,
    contexts: Vec<ArithCx>,
}

impl ArithIaidCtx {
    /// Create a new IAID context for the given symbol code length.
    /// `sbsymcodelen` must be <= 30.
    pub fn new(sbsymcodelen: u8) -> Result<Self> {
        Self::new_with_budget(sbsymcodelen, &mut Budget::unlimited())
    }

    pub(crate) fn new_with_budget(sbsymcodelen: u8, budget: &mut Budget) -> Result<Self> {
        if sbsymcodelen > 30 {
            return Err(Jbig2Error::InvalidData(
                "SBSYMCODELEN too large for IAID context".into(),
            ));
        }
        let size = 1usize << sbsymcodelen;
        budget.charge(size * core::mem::size_of::<ArithCx>())?;
        Ok(ArithIaidCtx {
            sbsymcodelen,
            contexts: vec![0; size],
        })
    }

    /// Decode a symbol ID. Returns a value in [0, 2^SBSYMCODELEN).
    pub fn decode(&mut self, state: &mut ArithState) -> Result<u32> {
        let mut prev = 1usize;
        for _ in 0..self.sbsymcodelen {
            let d = state.decode(&mut self.contexts[prev])?;
            prev = (prev << 1) | usize::from(d);
        }
        Ok((prev - (1 << self.sbsymcodelen)) as u32)
    }
}
