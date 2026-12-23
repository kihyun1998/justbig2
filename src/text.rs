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
use crate::huffman::{self, HuffmanState, HuffmanTable, PrefixCodes};
use crate::image::{ComposeOp, Jbig2Image};
use crate::refinement::{self, Refinement};
use crate::symbol_dict::{SymbolDict, SymbolTable};
use crate::work::{Allowance, Limits};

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
        Self::parse_with_flags(data).map(|(params, _, offset)| (params, offset))
    }

    pub(crate) fn parse_with_flags(data: &[u8]) -> Option<(Self, u16, usize)> {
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

        let mut huffman_flags = 0;
        if sbhuff {
            let field = data.get(offset..offset + 2)?;
            huffman_flags = u16::from_be_bytes([field[0], field[1]]);
            offset += 2;
        }

        let mut sbrat = [0i8; 4];
        if sbrefine && sbrtemplate == 0 {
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
            huffman_flags,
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
/// set, since a Huffman-coded region has no arithmetic decoder state to read
/// from ([`Decoder`](crate::Decoder) decodes one from its segment), and
/// with [`Jbig2Error::InvalidData`] where the data is not a text region
/// T.88 6.4 can decode: an out-of-band value where a number is coded, a value
/// outside the size Table 11 gives it (signed 32 bits, for DT once multiplied
/// by SBSTRIPS; 0 to 7 for CURT; 0 or 1 for a refinement indicator), a symbol
/// ID that names no symbol of SBSYMS (an empty slot of a dictionary included),
/// more symbol instances than SBNUMINSTANCES, a refined bitmap of negative
/// size, or a refinement that `refinement::decode_refinement_region` refuses.
///
/// Never fails with [`Jbig2Error::ExcessiveWork`], which depends on the size
/// of a segment: what is drawn here is bounded only by SBNUMINSTANCES and the
/// symbols' sizes.
pub fn decode_text_region(
    params: &TextRegionParams,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    dicts: &[&SymbolDict],
    sbnumsyms: u32,
) -> Result<()> {
    let limits = &mut Limits {
        budget: &mut Budget::unlimited(),
        allowance: Allowance::unlimited(),
    };
    let table = &SymbolTable::new(dicts);
    decode_text_region_within(params, state, image, table, sbnumsyms, limits)
}

pub(crate) fn decode_text_region_within(
    params: &TextRegionParams,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    table: &SymbolTable,
    sbnumsyms: u32,
    limits: &mut Limits,
) -> Result<()> {
    if params.sbhuff {
        return Err(Jbig2Error::UnsupportedFeature(
            "huffman-coded text region from an arithmetic decoder state".into(),
        ));
    }
    let contexts = &mut TextContexts::new(symbol_code_length(sbnumsyms), limits.budget)?;
    let mut coding = ArithmeticText { state, contexts };
    let symbols = |id| symbol(table, sbnumsyms, id);
    decode_text(params, &mut coding, image, symbols, limits)
}

pub(crate) fn decode_huffman_text_region(
    params: &TextRegionParams,
    huffman_flags: u16,
    data: &[u8],
    image: &mut Jbig2Image,
    table: &SymbolTable,
    sbnumsyms: u32,
    limits: &mut Limits,
) -> Result<()> {
    let tables = TextTables::select(huffman_flags, params.sbrefine)?;
    let mut reader = HuffmanState::new(data);
    let code_lengths = symbol_id_code_lengths(&mut reader, sbnumsyms, limits.budget)?;
    let mut coding = HuffmanText {
        reader,
        tables,
        symbol_ids: PrefixCodes::assign_with_budget(code_lengths.iter().copied(), limits.budget)?,
        gr: Vec::new(),
    };
    let symbols = |id| symbol(table, sbnumsyms, id);
    decode_text(params, &mut coding, image, symbols, limits)
}

const RUNCODES: usize = 35;

pub(crate) fn symbol_id_code_lengths(
    reader: &mut HuffmanState,
    sbnumsyms: u32,
    budget: &mut Budget,
) -> Result<Vec<u8>> {
    let runcode_lengths = [(); RUNCODES].map(|()| reader.get_bits(4) as u8);
    let runcodes = PrefixCodes::assign(runcode_lengths.iter().copied())?;
    budget.charge_slots::<u8>(sbnumsyms, "symbol ID code lengths overflow")?;
    let n = sbnumsyms as usize;
    let mut lengths: Vec<u8> = Vec::with_capacity(n);
    while lengths.len() < n {
        let (length, run) = match reader.get_code(&runcodes)? {
            32 => {
                let previous = lengths.last().copied().ok_or_else(|| {
                    Jbig2Error::InvalidData("symbol ID code length repeated before any".into())
                })?;
                (previous, reader.get_bits(2) + 3)
            }
            33 => (0, reader.get_bits(3) + 3),
            34 => (0, reader.get_bits(7) + 11),
            length => (length as u8, 1),
        };
        within_data(reader)?;
        let end = lengths.len() + run as usize;
        if end > n {
            return Err(Jbig2Error::InvalidData(
                "more symbol ID code lengths than SBNUMSYMS".into(),
            ));
        }
        lengths.resize(end, length);
    }
    reader.align();
    Ok(lengths)
}

const PAST_END: &str = "huffman-coded text region past the end of its data";

fn within_data(reader: &HuffmanState) -> Result<()> {
    if reader.past_end() {
        return Err(Jbig2Error::InvalidData(PAST_END.into()));
    }
    Ok(())
}

fn symbol<'a>(table: &SymbolTable<'a>, sbnumsyms: u32, id: u32) -> Option<&'a Jbig2Image> {
    if id >= sbnumsyms {
        return None;
    }
    table.glyph(id)
}

pub(crate) fn symbol_code_length(sbnumsyms: u32) -> u8 {
    match sbnumsyms {
        0 | 1 => 0,
        n => (32 - (n - 1).leading_zeros()) as u8,
    }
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
        refinement_contexts(&mut self.gr, template)
    }
}

fn refinement_contexts(gr: &mut Vec<ArithCx>, template: u8) -> &mut [ArithCx] {
    let size = refinement::refinement_stats_size(template);
    if gr.len() < size {
        *gr = vec![0; size];
    }
    gr
}

pub(crate) fn number(decoder: &mut ArithIntCtx, state: &mut ArithState, what: &str) -> Result<i32> {
    decoder
        .decode(state)?
        .ok_or_else(|| huffman::out_of_band(what))
}

pub(crate) fn unsigned_number(
    decoder: &mut ArithIntCtx,
    state: &mut ArithState,
    what: &str,
) -> Result<u32> {
    let value = decoder
        .decode_wide(state)?
        .ok_or_else(|| huffman::out_of_band(what))?;
    u32::try_from(value)
        .map_err(|_| Jbig2Error::InvalidData(alloc::format!("{what} outside 0 to 2^32 - 1")))
}

pub(crate) struct RefinementDeltas {
    width: i32,
    height: i32,
    x: i32,
    y: i32,
}

pub(crate) trait TextCoding {
    fn delta_t(&mut self) -> Result<i32>;
    fn first_s(&mut self) -> Result<i32>;
    fn delta_s(&mut self) -> Result<Option<i32>>;
    fn cur_t(&mut self, logsbstrips: u8) -> Result<i32>;
    fn symbol_id(&mut self) -> Result<u32>;
    fn refinement_indicator(&mut self) -> Result<i32>;
    fn refinement_deltas(&mut self) -> Result<RefinementDeltas>;
    fn refine(&mut self, reference: &Refinement, bitmap: &mut Jbig2Image) -> Result<()>;
}

pub(crate) struct ArithmeticText<'a, 'd> {
    pub(crate) state: &'a mut ArithState<'d>,
    pub(crate) contexts: &'a mut TextContexts,
}

impl TextCoding for ArithmeticText<'_, '_> {
    fn delta_t(&mut self) -> Result<i32> {
        number(&mut self.contexts.iadt, self.state, "strip delta T")
    }

    fn first_s(&mut self) -> Result<i32> {
        number(&mut self.contexts.iafs, self.state, "first S")
    }

    fn delta_s(&mut self) -> Result<Option<i32>> {
        self.contexts.iads.decode(self.state)
    }

    fn cur_t(&mut self, _logsbstrips: u8) -> Result<i32> {
        number(&mut self.contexts.iait, self.state, "symbol instance T")
    }

    fn symbol_id(&mut self) -> Result<u32> {
        self.contexts.iaid.decode(self.state)
    }

    fn refinement_indicator(&mut self) -> Result<i32> {
        number(&mut self.contexts.iari, self.state, "refinement indicator")
    }

    fn refinement_deltas(&mut self) -> Result<RefinementDeltas> {
        let (state, contexts) = (&mut *self.state, &mut *self.contexts);
        Ok(RefinementDeltas {
            width: number(&mut contexts.iardw, state, "refinement delta width")?,
            height: number(&mut contexts.iardh, state, "refinement delta height")?,
            x: number(&mut contexts.iardx, state, "refinement X offset")?,
            y: number(&mut contexts.iardy, state, "refinement Y offset")?,
        })
    }

    fn refine(&mut self, reference: &Refinement, bitmap: &mut Jbig2Image) -> Result<()> {
        let gr = self.contexts.gr(reference.template);
        refinement::decode_refinement(reference, self.state, bitmap, gr)
    }
}

struct TextTables {
    fs: HuffmanTable,
    ds: HuffmanTable,
    dt: HuffmanTable,
    rdw: HuffmanTable,
    rdh: HuffmanTable,
    rdx: HuffmanTable,
    rdy: HuffmanTable,
    rsize: HuffmanTable,
}

impl TextTables {
    fn select(flags: u16, sbrefine: bool) -> Result<Self> {
        let refinement_selections = 0x7FC0;
        if !sbrefine && flags & refinement_selections != 0 {
            return Err(Jbig2Error::InvalidData(
                "refinement Huffman table selected with SBREFINE 0".into(),
            ));
        }
        if flags >> 14 & 1 != 0 {
            return Err(huffman::user_supplied("SBHUFFRSIZE"));
        }
        let select = |shift: u32, standard: &[usize], field: &str| {
            huffman::select_table(flags >> shift & 3, standard, field)
        };
        Ok(TextTables {
            fs: select(0, &[5, 6], "SBHUFFFS")?,
            ds: select(2, &[7, 8, 9], "SBHUFFDS")?,
            dt: select(4, &[10, 11, 12], "SBHUFFDT")?,
            rdw: select(6, &[13, 14], "SBHUFFRDW")?,
            rdh: select(8, &[13, 14], "SBHUFFRDH")?,
            rdx: select(10, &[13, 14], "SBHUFFRDX")?,
            rdy: select(12, &[13, 14], "SBHUFFRDY")?,
            rsize: huffman::build_standard_table(0)?,
        })
    }
}

struct HuffmanText<'d> {
    reader: HuffmanState<'d>,
    tables: TextTables,
    symbol_ids: PrefixCodes,
    gr: Vec<ArithCx>,
}

fn number_within_data(reader: &mut HuffmanState, table: &HuffmanTable, what: &str) -> Result<i32> {
    let value = reader.get_number(table, what)?;
    within_data(reader)?;
    Ok(value)
}

impl TextCoding for HuffmanText<'_> {
    fn delta_t(&mut self) -> Result<i32> {
        number_within_data(&mut self.reader, &self.tables.dt, "strip delta T")
    }

    fn first_s(&mut self) -> Result<i32> {
        number_within_data(&mut self.reader, &self.tables.fs, "first S")
    }

    fn delta_s(&mut self) -> Result<Option<i32>> {
        let (value, oob) = self.reader.get(&self.tables.ds)?;
        within_data(&self.reader)?;
        Ok((!oob).then_some(value))
    }

    fn cur_t(&mut self, logsbstrips: u8) -> Result<i32> {
        Ok(self.reader.get_bits_within(logsbstrips, PAST_END)? as i32)
    }

    fn symbol_id(&mut self) -> Result<u32> {
        let id = self.reader.get_code(&self.symbol_ids)?;
        within_data(&self.reader)?;
        Ok(id as u32)
    }

    fn refinement_indicator(&mut self) -> Result<i32> {
        Ok(self.reader.get_bits_within(1, PAST_END)? as i32)
    }

    fn refinement_deltas(&mut self) -> Result<RefinementDeltas> {
        let (reader, tables) = (&mut self.reader, &self.tables);
        Ok(RefinementDeltas {
            width: number_within_data(reader, &tables.rdw, "refinement delta width")?,
            height: number_within_data(reader, &tables.rdh, "refinement delta height")?,
            x: number_within_data(reader, &tables.rdx, "refinement X offset")?,
            y: number_within_data(reader, &tables.rdy, "refinement Y offset")?,
        })
    }

    fn refine(&mut self, reference: &Refinement, bitmap: &mut Jbig2Image) -> Result<()> {
        let what = "refinement bitmap data size";
        let size = number_within_data(&mut self.reader, &self.tables.rsize, what)?;
        let data = usize::try_from(size)
            .ok()
            .and_then(|size| self.reader.take_bytes(size))
            .ok_or_else(|| {
                Jbig2Error::InvalidData("refinement bitmap past the end of the data".into())
            })?;
        if data.is_empty() && bitmap.data.is_empty() {
            return Ok(());
        }
        let gr = refinement_contexts(&mut self.gr, reference.template);
        refinement::decode_refinement(reference, &mut ArithState::new(data)?, bitmap, gr)
    }
}

pub(crate) fn decode_text<'s>(
    params: &TextRegionParams,
    coding: &mut impl TextCoding,
    image: &mut Jbig2Image,
    symbols: impl Fn(u32) -> Option<&'s Jbig2Image>,
    limits: &mut Limits,
) -> Result<()> {
    limits.allowance.extend(image.data.len());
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
    let mut stript = -i128::from(coding.delta_t()?) * strips;
    let mut firsts: i128 = 0;
    let mut instances: u32 = 0;
    while instances != params.sbnuminstances {
        stript += i128::from(strip_dt(params, coding)?);
        let mut curs = 0;
        let mut first = true;
        loop {
            if first {
                firsts += i128::from(coding.first_s()?);
                curs = firsts;
                first = false;
            } else {
                match coding.delta_s()? {
                    Some(ids) => curs += i128::from(ids) + i128::from(params.sbdsoffset),
                    None => break,
                }
            }
            if instances == params.sbnuminstances {
                return Err(Jbig2Error::InvalidData(
                    "text region holds more symbol instances than SBNUMINSTANCES".into(),
                ));
            }
            limits.allowance.place_instance()?;
            let curt = if params.sbstrips == 1 {
                0
            } else {
                coding.cur_t(params.logsbstrips)?
            };
            if !(0..=7).contains(&curt) {
                return Err(Jbig2Error::InvalidData(
                    "symbol instance T (CURT) outside 0 to 7".into(),
                ));
            }
            let ti = stript + i128::from(curt);
            let id = coding.symbol_id()?;
            let symbol = symbols(id).ok_or_else(|| {
                Jbig2Error::InvalidData("symbol ID names no symbol of the text region".into())
            })?;
            let refine = params.sbrefine
                && match coding.refinement_indicator()? {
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
                refined = refine_instance(params, coding, symbol, limits.budget)?;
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
            let (x, y) = (clamp(x), clamp(y));
            image.compose_within(bitmap, x, y, params.sbcombop, &mut limits.allowance)?;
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

fn strip_dt(params: &TextRegionParams, coding: &mut impl TextCoding) -> Result<i32> {
    let dt = i64::from(coding.delta_t()?) * i64::from(params.sbstrips);
    i32::try_from(dt)
        .map_err(|_| Jbig2Error::InvalidData("strip delta T (DT) outside -2^31 to 2^31 - 1".into()))
}

fn refine_instance(
    params: &TextRegionParams,
    coding: &mut impl TextCoding,
    symbol: &Jbig2Image,
    budget: &mut Budget,
) -> Result<Jbig2Image> {
    let deltas = coding.refinement_deltas()?;
    let what = "refined symbol instance";
    let mut bitmap = Jbig2Image::try_new(
        size(symbol.width, deltas.width, what)?,
        size(symbol.height, deltas.height, what)?,
        budget,
    )?;
    let reference = Refinement {
        template: params.sbrtemplate,
        bitmap: symbol,
        dx: i64::from(deltas.width).div_euclid(2) + i64::from(deltas.x),
        dy: i64::from(deltas.height).div_euclid(2) + i64::from(deltas.y),
        tpgron: false,
        grat: params.sbrat,
    };
    coding.refine(&reference, &mut bitmap)?;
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
