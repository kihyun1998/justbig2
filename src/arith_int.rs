//! Arithmetic integer decoder (ITU-T T.88 Annex A.2).

use crate::arith::{ArithCx, ArithState};
use crate::error::{Jbig2Error, Result};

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
    /// Fails with `InvalidData` where the value is outside -2^31 to 2^31 - 1.
    /// T.88 Tables 11 and 15 allow a larger one only for the number of symbol
    /// instances of an aggregate symbol (REFAGGNINST) and for an export run
    /// length (EXRUNLENGTH), which are unsigned 32-bit values. The value is
    /// read whole first, so the next call reads the one after it.
    pub fn decode(&mut self, state: &mut ArithState) -> Result<Option<i32>> {
        self.decode_wide(state)?
            .map(i32::try_from)
            .transpose()
            .map_err(|_| {
                Jbig2Error::InvalidData("arithmetic-coded integer outside -2^31 to 2^31 - 1".into())
            })
    }

    pub(crate) fn decode_wide(&mut self, state: &mut ArithState) -> Result<Option<i64>> {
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
        let mut v: i64 = 0;
        for _ in 0..bits {
            v = (v << 1) | i64::from(self.decode_bit(state, &mut prev)?);
        }
        Ok(match (s, v + offset) {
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
