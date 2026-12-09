//! Text Region decoder (ITU T.88 6.4, 7.4.3).
//!
//! Places glyph instances from symbol dictionaries onto an output image.

use alloc::vec;
use alloc::vec::Vec;

use crate::arith::{ArithCx, ArithState};
use crate::arith_iaid::ArithIaidCtx;
use crate::arith_int::ArithIntCtx;
use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::image::{ComposeOp, Jbig2Image};
use crate::refinement::{self, Refinement};
use crate::symbol_dict::SymbolDict;

/// Reference corner for glyph placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RefCorner {
    BottomLeft = 0,
    TopLeft = 1,
    BottomRight = 2,
    TopRight = 3,
}

impl RefCorner {
    pub fn from_u8(v: u8) -> Self {
        match v & 3 {
            0 => Self::BottomLeft,
            1 => Self::TopLeft,
            2 => Self::BottomRight,
            3 => Self::TopRight,
            _ => unreachable!(),
        }
    }
}

/// Text region parameters (Table 9).
#[derive(Debug, Clone)]
pub struct TextRegionParams {
    pub sbhuff: bool,
    pub sbrefine: bool,
    pub sbdefpixel: bool,
    pub sbcombop: ComposeOp,
    pub transposed: bool,
    pub refcorner: RefCorner,
    pub sbdsoffset: i32,
    pub sbnuminstances: u32,
    pub logsbstrips: u8,
    pub sbstrips: u32,
    pub sbrtemplate: u8,
    pub sbrat: [i8; 4],
}

impl TextRegionParams {
    /// Parse text region flags from segment data at the given offset (after region info).
    /// Returns (params, bytes consumed).
    pub fn parse(data: &[u8]) -> Option<(Self, usize)> {
        if data.len() < 2 {
            return None;
        }

        let flags = u16::from_be_bytes([data[0], data[1]]);
        let sbhuff = flags & 0x0001 != 0;
        let sbrefine = (flags & 0x0002) != 0;
        let logsbstrips = ((flags & 0x000C) >> 2) as u8;
        let sbstrips = 1u32 << logsbstrips;
        let refcorner = RefCorner::from_u8(((flags >> 4) & 3) as u8);
        let transposed = (flags & 0x0040) != 0;
        let sbcombop = match (flags >> 7) & 3 {
            0 => ComposeOp::Or,
            1 => ComposeOp::And,
            2 => ComposeOp::Xor,
            3 => ComposeOp::Xnor,
            _ => ComposeOp::Or,
        };
        let sbdefpixel = (flags & 0x0200) != 0;
        // SBDSOFFSET is a signed 5-bit value
        let raw_offset = ((flags >> 10) & 0x1F) as i32;
        let sbdsoffset = if raw_offset > 15 {
            raw_offset - 32
        } else {
            raw_offset
        };
        let sbrtemplate = ((flags >> 15) & 1) as u8;

        let mut offset = 2;

        // If huffman, skip huffman flags (2 bytes)
        if sbhuff {
            if data.len() < offset + 2 {
                return None;
            }
            // TODO: parse huffman table selections
            offset += 2;
        }

        // If arithmetic + refinement + template 0, read SBRAT (4 bytes)
        let mut sbrat = [0i8; 4];
        if !sbhuff && sbrefine && sbrtemplate == 0 {
            if data.len() < offset + 4 {
                return None;
            }
            for i in 0..4 {
                sbrat[i] = data[offset + i] as i8;
            }
            offset += 4;
        }

        // SBNUMINSTANCES (4 bytes)
        if data.len() < offset + 4 {
            return None;
        }
        let sbnuminstances = u32::from_be_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]);
        offset += 4;

        Some((
            TextRegionParams {
                sbhuff,
                sbrefine,
                sbdefpixel,
                sbcombop,
                transposed,
                refcorner,
                sbdsoffset,
                sbnuminstances,
                logsbstrips,
                sbstrips,
                sbrtemplate,
                sbrat,
            },
            offset,
        ))
    }
}

/// Decodes an arithmetic-coded text region as T.88 6.4.5 does, into
/// `image`, whose width and height are SBW and SBH. SBSYMS is the
/// concatenation of `dicts`, of which the first `sbnumsyms` symbols are
/// SBNUMSYMS, and SBSYMCODELEN is ⌈log2 SBNUMSYMS⌉ (T.88 Table 34). Every
/// arithmetic context starts at zero (7.4.3.2 step 3).
///
/// Fails with [`Jbig2Error::UnsupportedFeature`] when `params.sbhuff` is
/// set, and with [`Jbig2Error::InvalidData`] where the data is not a text
/// region T.88 6.4 can decode: an out-of-band value where a number is
/// coded, a symbol ID that names no symbol of SBSYMS (an empty slot of a
/// dictionary included), more symbol instances than SBNUMINSTANCES, a
/// negative CURT (Table 11 makes it unsigned), a refinement indicator other
/// than 0 or 1, a refined bitmap of negative
/// size, or a refinement that `refinement::decode_refinement_region`
/// refuses.
pub fn decode_text_region(
    params: &TextRegionParams,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    dicts: &[&SymbolDict],
    sbnumsyms: u32,
) -> Result<()> {
    decode_text_region_with_budget(
        params,
        state,
        image,
        dicts,
        sbnumsyms,
        &mut Budget::unlimited(),
    )
}

pub(crate) fn decode_text_region_with_budget(
    params: &TextRegionParams,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    dicts: &[&SymbolDict],
    sbnumsyms: u32,
    budget: &mut Budget,
) -> Result<()> {
    if params.sbhuff {
        return Err(Jbig2Error::UnsupportedFeature(
            "huffman text region decoding".into(),
        ));
    }
    let mut contexts = TextContexts::new(symbol_code_length(sbnumsyms), budget)?;
    let symbols = |id: u32| {
        if id >= sbnumsyms {
            return None;
        }
        concatenated(dicts, id)
    };
    decode_text(params, state, image, symbols, &mut contexts, budget)
}

pub(crate) fn symbol_code_length(sbnumsyms: u32) -> u8 {
    match sbnumsyms {
        0 | 1 => 0,
        n => (32 - (n - 1).leading_zeros()) as u8,
    }
}

pub(crate) fn concatenated<'a>(dicts: &[&'a SymbolDict], mut id: u32) -> Option<&'a Jbig2Image> {
    for dict in dicts {
        match id.checked_sub(dict.n_symbols()) {
            Some(rest) => id = rest,
            None => return dict.glyph(id),
        }
    }
    None
}

pub(crate) struct TextContexts {
    pub(crate) iadt: ArithIntCtx,
    pub(crate) iafs: ArithIntCtx,
    pub(crate) iads: ArithIntCtx,
    pub(crate) iait: ArithIntCtx,
    pub(crate) iari: ArithIntCtx,
    pub(crate) iardw: ArithIntCtx,
    pub(crate) iardh: ArithIntCtx,
    pub(crate) iardx: ArithIntCtx,
    pub(crate) iardy: ArithIntCtx,
    pub(crate) iaid: ArithIaidCtx,
    pub(crate) gr: Vec<ArithCx>,
}

impl TextContexts {
    pub(crate) fn new(sbsymcodelen: u8, budget: &mut Budget) -> Result<Self> {
        Ok(TextContexts {
            iadt: ArithIntCtx::new(),
            iafs: ArithIntCtx::new(),
            iads: ArithIntCtx::new(),
            iait: ArithIntCtx::new(),
            iari: ArithIntCtx::new(),
            iardw: ArithIntCtx::new(),
            iardh: ArithIntCtx::new(),
            iardx: ArithIntCtx::new(),
            iardy: ArithIntCtx::new(),
            iaid: ArithIaidCtx::new_with_budget(sbsymcodelen, budget)?,
            gr: Vec::new(),
        })
    }

    pub(crate) fn gr(&mut self, template: u8) -> &mut [ArithCx] {
        let size = refinement::refinement_stats_size(template);
        if self.gr.len() < size {
            self.gr = vec![0; size];
        }
        &mut self.gr
    }
}

pub(crate) fn number(decoder: &mut ArithIntCtx, state: &mut ArithState, what: &str) -> Result<i32> {
    decoder
        .decode(state)?
        .ok_or_else(|| Jbig2Error::InvalidData(alloc::format!("out-of-band value for {what}")))
}

pub(crate) fn decode_text<'s>(
    params: &TextRegionParams,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    symbols: impl Fn(u32) -> Option<&'s Jbig2Image>,
    contexts: &mut TextContexts,
    budget: &mut Budget,
) -> Result<()> {
    image.clear(u8::from(params.sbdefpixel));
    let right = matches!(
        params.refcorner,
        RefCorner::TopRight | RefCorner::BottomRight
    );
    let bottom = matches!(
        params.refcorner,
        RefCorner::BottomLeft | RefCorner::BottomRight
    );
    let strips = i128::from(params.sbstrips);
    let mut stript = -i128::from(number(&mut contexts.iadt, state, "initial STRIPT")?) * strips;
    let mut firsts: i128 = 0;
    let mut instances: u32 = 0;
    while instances != params.sbnuminstances {
        stript += i128::from(number(&mut contexts.iadt, state, "strip delta T")?) * strips;
        let mut curs = 0;
        let mut first = true;
        loop {
            if first {
                firsts += i128::from(number(&mut contexts.iafs, state, "first S")?);
                curs = firsts;
                first = false;
            } else {
                match contexts.iads.decode(state)? {
                    Some(ids) => curs += i128::from(ids) + i128::from(params.sbdsoffset),
                    None => break,
                }
            }
            if instances == params.sbnuminstances {
                return Err(Jbig2Error::InvalidData(
                    "text region holds more symbol instances than SBNUMINSTANCES".into(),
                ));
            }
            let curt = if params.sbstrips == 1 {
                0
            } else {
                number(&mut contexts.iait, state, "symbol instance T")?
            };
            if curt < 0 {
                return Err(Jbig2Error::InvalidData(
                    "negative symbol instance T (CURT)".into(),
                ));
            }
            let ti = stript + i128::from(curt);
            let id = contexts.iaid.decode(state)?;
            let symbol = symbols(id).ok_or_else(|| {
                Jbig2Error::InvalidData("symbol ID names no symbol of the text region".into())
            })?;
            let refine = params.sbrefine
                && match number(&mut contexts.iari, state, "refinement indicator")? {
                    0 => false,
                    1 => true,
                    _ => {
                        return Err(Jbig2Error::InvalidData(
                            "refinement indicator other than 0 or 1".into(),
                        ))
                    }
                };
            let refined;
            let bitmap = if refine {
                refined = refine_instance(params, state, symbol, contexts, budget)?;
                &refined
            } else {
                symbol
            };
            let (w, h) = (i128::from(bitmap.width), i128::from(bitmap.height));
            if !params.transposed && right {
                curs += w - 1;
            } else if params.transposed && bottom {
                curs += h - 1;
            }
            let si = curs;
            let (x, y) = if params.transposed {
                (ti, si)
            } else {
                (si, ti)
            };
            let x = if right { x - (w - 1) } else { x };
            let y = if bottom { y - (h - 1) } else { y };
            image.compose(bitmap, clamp(x), clamp(y), params.sbcombop)?;
            if !params.transposed && !right {
                curs += w - 1;
            } else if params.transposed && !bottom {
                curs += h - 1;
            }
            instances += 1;
        }
    }
    Ok(())
}

fn refine_instance(
    params: &TextRegionParams,
    state: &mut ArithState,
    symbol: &Jbig2Image,
    contexts: &mut TextContexts,
    budget: &mut Budget,
) -> Result<Jbig2Image> {
    let rdw = number(&mut contexts.iardw, state, "refinement delta width")?;
    let rdh = number(&mut contexts.iardh, state, "refinement delta height")?;
    let rdx = number(&mut contexts.iardx, state, "refinement X offset")?;
    let rdy = number(&mut contexts.iardy, state, "refinement Y offset")?;
    let what = "refined symbol instance";
    let mut bitmap = Jbig2Image::try_new(
        size(symbol.width, rdw, what)?,
        size(symbol.height, rdh, what)?,
        budget,
    )?;
    let reference = Refinement {
        template: params.sbrtemplate,
        bitmap: symbol,
        dx: i64::from(rdw).div_euclid(2) + i64::from(rdx),
        dy: i64::from(rdh).div_euclid(2) + i64::from(rdy),
        tpgron: false,
        grat: params.sbrat,
    };
    let gr = contexts.gr(params.sbrtemplate);
    refinement::decode_refinement(&reference, state, &mut bitmap, gr)?;
    Ok(bitmap)
}

pub(crate) fn size(base: u32, delta: i32, what: &str) -> Result<u32> {
    u32::try_from(i64::from(base) + i64::from(delta)).map_err(|_| {
        Jbig2Error::InvalidData(alloc::format!("{what} of negative or too large size"))
    })
}

fn clamp(value: i128) -> i64 {
    i64::try_from(value).unwrap_or(if value < 0 { i64::MIN } else { i64::MAX })
}
