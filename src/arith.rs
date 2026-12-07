//! MQ arithmetic decoder (ITU-T T.88 Annex E.3).

use crate::error::{Jbig2Error, Result};

/// An arithmetic coding context: 7-bit index (low bits) + 1-bit MPS (high bit).
pub type ArithCx = u8;

pub(crate) struct QeRow {
    pub(crate) qe: u32,
    pub(crate) nmps: u8,
    pub(crate) nlps: u8,
    pub(crate) switch: bool,
}

const fn qe(qe: u32, nmps: u8, nlps: u8, switch: bool) -> QeRow {
    QeRow {
        qe,
        nmps,
        nlps,
        switch,
    }
}

pub(crate) static QE_TABLE: [QeRow; 47] = [
    qe(0x5601, 1, 1, true),
    qe(0x3401, 2, 6, false),
    qe(0x1801, 3, 9, false),
    qe(0x0AC1, 4, 12, false),
    qe(0x0521, 5, 29, false),
    qe(0x0221, 38, 33, false),
    qe(0x5601, 7, 6, true),
    qe(0x5401, 8, 14, false),
    qe(0x4801, 9, 14, false),
    qe(0x3801, 10, 14, false),
    qe(0x3001, 11, 17, false),
    qe(0x2401, 12, 18, false),
    qe(0x1C01, 13, 20, false),
    qe(0x1601, 29, 21, false),
    qe(0x5601, 15, 14, true),
    qe(0x5401, 16, 14, false),
    qe(0x5101, 17, 15, false),
    qe(0x4801, 18, 16, false),
    qe(0x3801, 19, 17, false),
    qe(0x3401, 20, 18, false),
    qe(0x3001, 21, 19, false),
    qe(0x2801, 22, 19, false),
    qe(0x2401, 23, 20, false),
    qe(0x2201, 24, 21, false),
    qe(0x1C01, 25, 22, false),
    qe(0x1801, 26, 23, false),
    qe(0x1601, 27, 24, false),
    qe(0x1401, 28, 25, false),
    qe(0x1201, 29, 26, false),
    qe(0x1101, 30, 27, false),
    qe(0x0AC1, 31, 28, false),
    qe(0x09C1, 32, 29, false),
    qe(0x08A1, 33, 30, false),
    qe(0x0521, 34, 31, false),
    qe(0x0441, 35, 32, false),
    qe(0x02A1, 36, 33, false),
    qe(0x0221, 37, 34, false),
    qe(0x0141, 38, 35, false),
    qe(0x0111, 39, 36, false),
    qe(0x0085, 40, 37, false),
    qe(0x0049, 41, 38, false),
    qe(0x0025, 42, 39, false),
    qe(0x0015, 43, 40, false),
    qe(0x0009, 44, 41, false),
    qe(0x0005, 45, 42, false),
    qe(0x0001, 45, 43, false),
    qe(0x5601, 46, 46, false),
];

const MPS_BIT: u8 = 0x80;
const INDEX_MASK: u8 = 0x7F;

/// MQ arithmetic decoder state over an in-memory byte slice: T.88's
/// registers C (Chigh in the upper 16 bits), A and CT, and the position BP of
/// the byte B last read.
///
/// Reads the data as T.88's BYTEIN does. Bytes past the end of the slice
/// read as 0xFF, so the end of the data acts as the marker code that
/// terminates arithmetically coded data, and 1-bits are fed from there on.
pub struct ArithState<'a> {
    data: &'a [u8],
    bp: usize,
    c: u32,
    a: u32,
    ct: u32,
}

impl<'a> ArithState<'a> {
    /// Create a new arithmetic decoder state from a byte slice (INITDEC).
    ///
    /// Fails with [`Jbig2Error::InvalidData`] when `data` is empty.
    pub fn new(data: &'a [u8]) -> Result<Self> {
        if data.is_empty() {
            return Err(Jbig2Error::InvalidData(
                "empty data for arithmetic decoder".into(),
            ));
        }
        let mut state = ArithState {
            data,
            bp: 0,
            c: u32::from(data[0]) << 16,
            a: 0,
            ct: 0,
        };
        state.bytein();
        state.c <<= 7;
        state.ct -= 7;
        state.a = 0x8000;
        Ok(state)
    }

    fn byte(&self, position: usize) -> u8 {
        self.data.get(position).copied().unwrap_or(0xFF)
    }

    fn bytein(&mut self) {
        if self.byte(self.bp) == 0xFF {
            let b1 = self.byte(self.bp + 1);
            if b1 > 0x8F {
                self.c = self.c.wrapping_add(0xFF00);
                self.ct = 8;
            } else {
                self.bp += 1;
                self.c = self.c.wrapping_add(u32::from(b1) << 9);
                self.ct = 7;
            }
        } else {
            self.bp += 1;
            self.c = self.c.wrapping_add(u32::from(self.byte(self.bp)) << 8);
            self.ct = 8;
        }
    }

    fn renormd(&mut self) {
        loop {
            if self.ct == 0 {
                self.bytein();
            }
            self.a <<= 1;
            self.c <<= 1;
            self.ct -= 1;
            if self.a & 0x8000 != 0 {
                break;
            }
        }
    }

    /// Decode one decision in context `cx` (DECODE), updating the context's
    /// probability estimate.
    ///
    /// Fails with [`Jbig2Error::InvalidData`] when the context's index is
    /// past the end of T.88 Table E.1.
    pub fn decode(&mut self, cx: &mut ArithCx) -> Result<u8> {
        let row = QE_TABLE.get(usize::from(*cx & INDEX_MASK)).ok_or_else(|| {
            Jbig2Error::InvalidData("arithmetic context index out of range".into())
        })?;
        self.a -= row.qe;
        if (self.c >> 16) < row.qe {
            let d = lps_exchange(cx, row, self.a);
            self.a = row.qe;
            self.renormd();
            Ok(d)
        } else {
            self.c -= row.qe << 16;
            if self.a & 0x8000 == 0 {
                let d = mps_exchange(cx, row, self.a);
                self.renormd();
                Ok(d)
            } else {
                Ok(*cx >> 7)
            }
        }
    }
}

fn mps_exchange(cx: &mut ArithCx, row: &QeRow, a: u32) -> u8 {
    if a < row.qe {
        lps_update(cx, row)
    } else {
        mps_update(cx, row)
    }
}

fn lps_exchange(cx: &mut ArithCx, row: &QeRow, a: u32) -> u8 {
    if a < row.qe {
        mps_update(cx, row)
    } else {
        lps_update(cx, row)
    }
}

fn mps_update(cx: &mut ArithCx, row: &QeRow) -> u8 {
    let mps = *cx & MPS_BIT;
    *cx = mps | row.nmps;
    mps >> 7
}

fn lps_update(cx: &mut ArithCx, row: &QeRow) -> u8 {
    let mps = *cx & MPS_BIT;
    let next_mps = if row.switch { mps ^ MPS_BIT } else { mps };
    *cx = next_mps | row.nlps;
    1 - (mps >> 7)
}
