//! Halftone Region decoder (ITU T.88 6.6, 6.7, 7.4.4, 7.4.5).
//!
//! Pattern dictionaries define tile patterns; halftone regions place them
//! on a grid using gray-scale index values decoded from bitplanes.

use alloc::vec::Vec;

use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::image::{ComposeOp, Jbig2Image};

/// A pattern dictionary — array of pattern tile images.
#[derive(Debug, Clone)]
pub struct PatternDict {
    pub patterns: Vec<Jbig2Image>,
    pub hpw: u32,
    pub hph: u32,
}

/// Pattern dictionary parameters.
#[derive(Debug, Clone)]
pub struct PatternDictParams {
    pub hdmmr: bool,
    pub hdtemplate: u8,
    pub hdpw: u32,
    pub hdph: u32,
    pub graymax: u32,
}

impl PatternDictParams {
    /// Parse from segment data (7 bytes after region info).
    pub fn parse(data: &[u8]) -> Option<(Self, usize)> {
        if data.len() < 7 {
            return None;
        }
        let flags = data[0];
        let hdmmr = flags & 1 != 0;
        let hdtemplate = (flags >> 1) & 3;
        let hdpw = data[1] as u32;
        let hdph = data[2] as u32;
        let graymax = u32::from_be_bytes([data[3], data[4], data[5], data[6]]);

        Some((
            PatternDictParams {
                hdmmr,
                hdtemplate,
                hdpw,
                hdph,
                graymax,
            },
            7,
        ))
    }
}

impl PatternDict {
    /// Extract individual patterns from a collective bitmap.
    /// The collective bitmap has all patterns laid out horizontally:
    /// `pattern[i]` occupies columns `[i*hpw, (i+1)*hpw)`.
    ///
    /// # Panics
    ///
    /// Panics where [`try_from_collective`](PatternDict::try_from_collective)
    /// with an unlimited budget would fail.
    pub fn from_collective(collective: &Jbig2Image, hpw: u32, hph: u32, n_patterns: u32) -> Self {
        Self::try_from_collective(collective, hpw, hph, n_patterns, &mut Budget::unlimited())
            .expect("pattern dictionary size overflows")
    }

    /// [`from_collective`](PatternDict::from_collective), charging the
    /// pattern slots and each pattern bitmap to `budget` before allocating.
    ///
    /// Fails with [`Jbig2Error::InvalidData`] if `n_patterns * hpw` or a
    /// size overflows, and with [`Jbig2Error::LimitExceeded`] when the
    /// budget runs out.
    pub fn try_from_collective(
        collective: &Jbig2Image,
        hpw: u32,
        hph: u32,
        n_patterns: u32,
        budget: &mut Budget,
    ) -> Result<Self> {
        let overflow = "pattern dictionary size overflows";
        n_patterns
            .checked_mul(hpw)
            .ok_or_else(|| Jbig2Error::InvalidData(overflow.into()))?;
        budget.charge_slots::<Jbig2Image>(n_patterns, overflow)?;
        let mut patterns = Vec::with_capacity(n_patterns as usize);
        for i in 0..n_patterns {
            let mut pat = Jbig2Image::try_new(hpw, hph, budget)?;
            for y in 0..hph {
                for x in 0..hpw {
                    let px = collective.get_pixel(i * hpw + x, y);
                    pat.set_pixel(x, y, px);
                }
            }
            patterns.push(pat);
        }
        Ok(PatternDict { patterns, hpw, hph })
    }
}

/// Halftone region parameters.
#[derive(Debug, Clone)]
pub struct HalftoneRegionParams {
    pub hmmr: bool,
    pub htemplate: u8,
    pub henableskip: bool,
    pub hcombop: ComposeOp,
    pub hdefpixel: bool,
    pub hgw: u32,
    pub hgh: u32,
    pub hgx: i32,
    pub hgy: i32,
    pub hrx: u16,
    pub hry: u16,
}

impl HalftoneRegionParams {
    /// Parse halftone region params from segment data (after region info, 21 bytes).
    pub fn parse(data: &[u8]) -> Result<(Self, usize)> {
        if data.len() < 21 {
            return Err(Jbig2Error::InvalidData(
                "halftone region segment too short".into(),
            ));
        }

        let flags = data[0];
        let hmmr = flags & 1 != 0;
        let htemplate = (flags >> 1) & 3;
        let henableskip = (flags >> 3) & 1 != 0;
        let hcombop = ComposeOp::from_u8((flags >> 4) & 7).ok_or_else(|| {
            Jbig2Error::InvalidData("halftone combination operator above 4".into())
        })?;
        let hdefpixel = (flags >> 7) & 1 != 0;

        let hgw = u32::from_be_bytes([data[1], data[2], data[3], data[4]]);
        let hgh = u32::from_be_bytes([data[5], data[6], data[7], data[8]]);
        let hgx = i32::from_be_bytes([data[9], data[10], data[11], data[12]]);
        let hgy = i32::from_be_bytes([data[13], data[14], data[15], data[16]]);
        let hrx = u16::from_be_bytes([data[17], data[18]]);
        let hry = u16::from_be_bytes([data[19], data[20]]);

        Ok((
            HalftoneRegionParams {
                hmmr,
                htemplate,
                henableskip,
                hcombop,
                hdefpixel,
                hgw,
                hgh,
                hgx,
                hgy,
                hrx,
                hry,
            },
            21,
        ))
    }
}

/// Decode a halftone region: place patterns on a grid using gray-scale indices.
///
/// `gray_vals[ng][mg]` is the gray-scale value of grid position (`ng`, `mg`).
///
/// Fails with [`Jbig2Error::InvalidData`] when `gray_vals` holds fewer than
/// HGW columns of HGH values, and when a gray-scale value is at or above the
/// number of patterns in `pdict`: ITU-T T.88 6.6.5.2 gives no pattern for it.
/// Both are checked before `image` is written, so a refused region leaves it
/// as it was.
pub fn decode_halftone_region(
    params: &HalftoneRegionParams,
    image: &mut Jbig2Image,
    pdict: &PatternDict,
    gray_vals: &[Vec<u32>],
) -> Result<()> {
    let too_few = || Jbig2Error::InvalidData("fewer gray-scale values than grid positions".into());
    let hgw = usize::try_from(params.hgw).map_err(|_| too_few())?;
    let hgh = usize::try_from(params.hgh).map_err(|_| too_few())?;
    let grid = gray_vals.get(..hgw).ok_or_else(too_few)?;
    if grid.iter().any(|column| column.len() < hgh) {
        return Err(too_few());
    }
    let past_the_last =
        |gv: &u32| usize::try_from(*gv).map_or(true, |index| index >= pdict.patterns.len());
    if grid
        .iter()
        .flat_map(|column| &column[..hgh])
        .any(past_the_last)
    {
        return Err(Jbig2Error::InvalidData(
            "gray-scale value past the last pattern".into(),
        ));
    }

    // Fill default pixel
    if params.hdefpixel {
        image.clear(1);
    }

    for mg in 0..hgh {
        for (ng, column) in grid.iter().enumerate() {
            // 8.8 fixed-point coordinate transform
            let x = ((params.hgx as i64)
                + (mg as i64) * (params.hry as i64)
                + (ng as i64) * (params.hrx as i64))
                >> 8;
            let y = ((params.hgy as i64) + (mg as i64) * (params.hrx as i64)
                - (ng as i64) * (params.hry as i64))
                >> 8;

            let pattern = &pdict.patterns[column[mg] as usize];
            image.compose(pattern, x, y, params.hcombop)?;
        }
    }

    Ok(())
}
