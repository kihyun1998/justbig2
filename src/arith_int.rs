//! Arithmetic integer decoder (ITU-T T.88 Annex A.2).

use crate::arith::{ArithCx, ArithState};
use crate::error::Result;

/// The contexts of one arithmetic integer decoding procedure (IADH, IADW,
/// IAEX and the others but IAID): one per value of the 9-bit PREV.
pub struct ArithIntCtx {
    contexts: [ArithCx; 512],
}

impl Default for ArithIntCtx {
    fn default() -> Self {
        Self::new()
    }
}

impl ArithIntCtx {
    /// Contexts with every I(CX) and MPS(CX) at zero.
    pub fn new() -> Self {
        ArithIntCtx { contexts: [0; 512] }
    }

    /// Decode an integer value. Returns `None` for OOB (Out of Bounds).
    ///
    /// A value whose magnitude does not fit in `i32` comes back as
    /// `i32::MAX` or `-i32::MAX`.
    pub fn decode(&mut self, state: &mut ArithState) -> Result<Option<i32>> {
        let mut prev = 1;
        let s = self.decode_bit(state, &mut prev)?;
        let (bits, offset) = if self.decode_bit(state, &mut prev)? == 0 {
            (2, 0)
        } else if self.decode_bit(state, &mut prev)? == 0 {
            (4, 4)
        } else if self.decode_bit(state, &mut prev)? == 0 {
            (6, 20)
        } else if self.decode_bit(state, &mut prev)? == 0 {
            (8, 84)
        } else if self.decode_bit(state, &mut prev)? == 0 {
            (12, 340)
        } else {
            (32, 4436)
        };
        let mut v: u64 = 0;
        for _ in 0..bits {
            v = (v << 1) | u64::from(self.decode_bit(state, &mut prev)?);
        }
        let v = i32::try_from(v + offset).unwrap_or(i32::MAX);
        Ok(match (s, v) {
            (0, v) => Some(v),
            (_, 0) => None,
            (_, v) => Some(-v),
        })
    }

    fn decode_bit(&mut self, state: &mut ArithState, prev: &mut usize) -> Result<u8> {
        let d = state.decode(&mut self.contexts[*prev])?;
        *prev = if *prev < 256 {
            (*prev << 1) | usize::from(d)
        } else {
            (((*prev << 1) | usize::from(d)) & 511) | 256
        };
        Ok(d)
    }
}
