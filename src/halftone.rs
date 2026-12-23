//! Halftone Region decoder (ITU T.88 6.6, 6.7, 7.4.4, 7.4.5, Annex C).
//!
//! Pattern dictionaries define tile patterns; halftone regions place them
//! on a grid using gray-scale index values decoded from bitplanes.

use alloc::vec;
use alloc::vec::Vec;

use crate::arith::{ArithCx, ArithState};
use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::generic;
use crate::image::{ComposeOp, Jbig2Image};
use crate::mmr::{self, ChangingElements};
use crate::work::{self, Allowance, Limits};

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
    /// Parse the 7-byte pattern dictionary segment data header (ITU-T T.88
    /// 7.4.4.1).
    ///
    /// Fails with [`Jbig2Error::InvalidData`] when the data is shorter than
    /// the header, and where 7.4.4.1 says "must": an HDPW or HDPH of 0, an
    /// HDTEMPLATE other than 0 with HDMMR 1, or a reserved flags bit set.
    pub fn parse(data: &[u8]) -> Result<(Self, usize)> {
        if data.len() < 7 {
            return Err(Jbig2Error::InvalidData(
                "pattern dictionary segment too short".into(),
            ));
        }
        let flags = data[0];
        let hdmmr = flags & 1 != 0;
        let hdtemplate = (flags >> 1) & 3;
        let hdpw = data[1] as u32;
        let hdph = data[2] as u32;
        let graymax = u32::from_be_bytes([data[3], data[4], data[5], data[6]]);
        let forbidden = if flags >> 3 != 0 {
            Some("pattern dictionary flags with a reserved bit set (T.88 7.4.4.1.1)")
        } else if hdmmr && hdtemplate != 0 {
            Some("MMR pattern dictionary with an HDTEMPLATE (T.88 7.4.4.1.1)")
        } else if hdpw == 0 {
            Some("pattern dictionary with an HDPW of 0 (T.88 7.4.4.1.2)")
        } else if hdph == 0 {
            Some("pattern dictionary with an HDPH of 0 (T.88 7.4.4.1.3)")
        } else {
            None
        };
        if let Some(rule) = forbidden {
            return Err(Jbig2Error::InvalidData(rule.into()));
        }

        Ok((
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

fn at_pixels((a1x, a1y): (i16, i16)) -> [i16; 8] {
    [a1x, a1y, -3, -1, 2, -2, -2, -2]
}

pub(crate) fn decode_pattern_dictionary(data: &[u8], budget: &mut Budget) -> Result<PatternDict> {
    let (params, header) = PatternDictParams::parse(data)?;
    let overflow = || Jbig2Error::InvalidData("pattern dictionary size overflows".into());
    let patterns = params.graymax.checked_add(1).ok_or_else(overflow)?;
    let width = patterns.checked_mul(params.hdpw).ok_or_else(overflow)?;
    let mut collective = Jbig2Image::try_new(width, params.hdph, budget)?;
    let coded = &data[header..];
    if params.hdmmr {
        mmr::decode_mmr_bitmap(
            coded,
            &mut collective,
            &mut ChangingElements::default(),
            budget,
        )?;
    } else {
        let gbat = at_pixels((-(params.hdpw as i16), 0));
        let mut gb_stats = vec![0 as ArithCx; generic::stats_size(params.hdtemplate)];
        let mut state = ArithState::new(coded)?;
        generic::decode_bitmap(
            params.hdtemplate,
            &gbat,
            false,
            None,
            &mut state,
            &mut collective,
            &mut gb_stats,
        )?;
    }
    PatternDict::try_from_collective(&collective, params.hdpw, params.hdph, patterns, budget)
}

pub(crate) fn decode_gray_scale_image(
    params: &HalftoneRegionParams,
    bpp: u32,
    skip: Option<&Jbig2Image>,
    coded: &[u8],
    budget: &mut Budget,
) -> Result<Vec<u32>> {
    let size_overflows = "gray-scale image size overflows";
    let overflow = || Jbig2Error::InvalidData(size_overflows.into());
    let width = usize::try_from(params.hgw).map_err(|_| overflow())?;
    let height = usize::try_from(params.hgh).map_err(|_| overflow())?;
    let len = width.checked_mul(height).ok_or_else(overflow)?;
    budget.charge_items::<u32>(len, size_overflows)?;
    let mut gray = vec![0u32; len];
    if bpp == 0 || len == 0 {
        return Ok(gray);
    }

    let mut plane = Jbig2Image::try_new(params.hgw, params.hgh, budget)?;
    let mut upper = Jbig2Image::try_new(params.hgw, params.hgh, budget)?;
    let gbat = at_pixels((if params.htemplate <= 1 { 3 } else { 2 }, -1));
    let mut arithmetic = if params.hmmr {
        None
    } else {
        let gb_stats = vec![0 as ArithCx; generic::stats_size(params.htemplate)];
        Some((ArithState::new(coded)?, gb_stats))
    };
    let mut mmr_at = 0;
    let mut mmr_changes = ChangingElements::default();
    let stride = plane.stride as usize;
    for j in (0..bpp).rev() {
        match &mut arithmetic {
            Some((state, gb_stats)) => generic::decode_bitmap(
                params.htemplate,
                &gbat,
                false,
                skip,
                state,
                &mut plane,
                gb_stats,
            )?,
            None => {
                let decoded =
                    mmr::decode_mmr_bitmap(&coded[mmr_at..], &mut plane, &mut mmr_changes, budget)?;
                if !decoded.ended_by_eofb {
                    return Err(Jbig2Error::InvalidData(
                        "MMR gray-scale bitplane without an EOFB".into(),
                    ));
                }
                mmr_at += decoded.consumed_bytes;
            }
        }
        for (bit, upper_bit) in plane.data.iter_mut().zip(&upper.data) {
            *bit ^= upper_bit;
        }
        for (values, row) in gray.chunks_mut(width).zip(plane.data.chunks(stride)) {
            for (x, value) in values.iter_mut().enumerate() {
                *value |= u32::from(row[x / 8] >> (7 - x % 8) & 1) << j;
            }
        }
        core::mem::swap(&mut plane, &mut upper);
    }
    Ok(gray)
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
    ///
    /// Fails with [`Jbig2Error::InvalidData`] when the data is shorter than
    /// 21 bytes, when HCOMBOP is above 4, and when HMMR is 1 with an
    /// HTEMPLATE other than 0 or with HENABLESKIP 1 (ITU-T T.88 7.4.5.1.1).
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
        if hmmr && (htemplate != 0 || henableskip) {
            return Err(Jbig2Error::InvalidData(
                "MMR halftone region with an HTEMPLATE or HENABLESKIP (T.88 7.4.5.1.1)".into(),
            ));
        }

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
///
/// Never fails with [`Jbig2Error::ExcessiveWork`], which depends on the size
/// of a segment: what is drawn here is bounded only by HGW, HGH and the
/// patterns' size.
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
    let allowance = &mut Allowance::unlimited();
    render(params, image, pdict, allowance, |ng, mg| grid[ng][mg])
}

pub(crate) fn decode_halftone_bitmap(
    data: &[u8],
    width: u32,
    height: u32,
    pdict: &PatternDict,
    limits: &mut Limits,
) -> Result<Jbig2Image> {
    let (params, header) = HalftoneRegionParams::parse(data)?;
    let Limits { budget, allowance } = limits;
    let mut region = Jbig2Image::try_new(width, height, budget)?;
    let skip = if params.henableskip {
        Some(skip_mask(&params, &region, pdict, budget)?)
    } else {
        None
    };
    let patterns = pdict.patterns.len();
    let bpp = usize::BITS - patterns.saturating_sub(1).leading_zeros();
    let gray = decode_gray_scale_image(&params, bpp, skip.as_ref(), &data[header..], budget)?;
    let hgw = params.hgw as usize;
    allowance.extend(region.data.len());
    render(&params, &mut region, pdict, allowance, |ng, mg| {
        gray[mg * hgw + ng]
    })?;
    Ok(region)
}

fn skip_mask(
    params: &HalftoneRegionParams,
    region: &Jbig2Image,
    pdict: &PatternDict,
    budget: &mut Budget,
) -> Result<Jbig2Image> {
    let mut skip = Jbig2Image::try_new(params.hgw, params.hgh, budget)?;
    let (width, height) = (i64::from(region.width), i64::from(region.height));
    let (hpw, hph) = (i64::from(pdict.hpw), i64::from(pdict.hph));
    for (ng, mg) in grid_indices(params) {
        let (x, y) = grid_position(params, ng, mg);
        if x + hpw <= 0 || x >= width || y + hph <= 0 || y >= height {
            skip.set_pixel(ng, mg, 1);
        }
    }
    Ok(skip)
}

fn grid_indices(params: &HalftoneRegionParams) -> impl Iterator<Item = (u32, u32)> {
    let hgw = params.hgw;
    let rows = if hgw == 0 { 0 } else { params.hgh };
    (0..rows).flat_map(move |mg| {
        work::step(1);
        (0..hgw).map(move |ng| (ng, mg))
    })
}

fn grid_position(params: &HalftoneRegionParams, ng: u32, mg: u32) -> (i64, i64) {
    let (ng, mg) = (i64::from(ng), i64::from(mg));
    let (hrx, hry) = (i64::from(params.hrx), i64::from(params.hry));
    let x = (i64::from(params.hgx) + mg * hry + ng * hrx) >> 8;
    let y = (i64::from(params.hgy) + mg * hrx - ng * hry) >> 8;
    (x, y)
}

fn render(
    params: &HalftoneRegionParams,
    image: &mut Jbig2Image,
    pdict: &PatternDict,
    allowance: &mut Allowance,
    gray: impl Fn(usize, usize) -> u32,
) -> Result<()> {
    let pattern = |ng: u32, mg: u32| gray(ng as usize, mg as usize) as usize;
    if grid_indices(params).any(|(ng, mg)| pattern(ng, mg) >= pdict.patterns.len()) {
        return Err(Jbig2Error::InvalidData(
            "gray-scale value past the last pattern".into(),
        ));
    }

    image.clear(u8::from(params.hdefpixel));
    for (ng, mg) in grid_indices(params) {
        let (x, y) = grid_position(params, ng, mg);
        let pattern = &pdict.patterns[pattern(ng, mg)];
        image.compose_within(pattern, x, y, params.hcombop, allowance)?;
    }
    Ok(())
}
