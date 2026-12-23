//! Symbol Dictionary (ITU T.88 6.5, 7.4.2).
//!
//! A symbol dictionary contains an array of glyph bitmaps that can be
//! referenced by text region segments for character placement.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::arith::{ArithCx, ArithState};
use crate::arith_int::ArithIntCtx;
use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::generic::{self, GenericRegionParams};
use crate::huffman::{self, HuffmanState, HuffmanTable};
use crate::image::{ComposeOp, Jbig2Image};
use crate::mmr;
use crate::refinement::{self, Refinement};
use crate::text::{self, ArithmeticText, RefCorner, TextContexts, TextRegionParams};
use crate::work::{self, Limits};

/// A symbol dictionary — an array of glyph images.
#[derive(Debug, Clone)]
pub struct SymbolDict {
    pub glyphs: Vec<Option<Jbig2Image>>,
}

impl SymbolDict {
    /// Create a new empty symbol dictionary with `n` slots.
    pub fn new(n: u32) -> Self {
        SymbolDict {
            glyphs: vec![None; n as usize],
        }
    }

    /// Create a new empty symbol dictionary with `n` slots, charging the
    /// slots' bytes to `budget` before allocating.
    pub fn try_new(n: u32, budget: &mut Budget) -> Result<Self> {
        budget.charge_slots::<Option<Jbig2Image>>(n, "symbol dictionary size overflows")?;
        Ok(Self::new(n))
    }

    /// Number of symbols in this dictionary.
    pub fn n_symbols(&self) -> u32 {
        self.glyphs.len() as u32
    }

    /// Get a glyph by index.
    pub fn glyph(&self, id: u32) -> Option<&Jbig2Image> {
        self.glyphs.get(id as usize).and_then(|g| g.as_ref())
    }

    /// Set a glyph at the given index.
    pub fn set_glyph(&mut self, id: u32, image: Jbig2Image) {
        if (id as usize) < self.glyphs.len() {
            self.glyphs[id as usize] = Some(image);
        }
    }

    /// Concatenate multiple symbol dictionaries into one.
    pub fn cat(dicts: &[&SymbolDict]) -> Self {
        let total: usize = dicts.iter().map(|d| d.glyphs.len()).sum();
        let mut result = SymbolDict {
            glyphs: Vec::with_capacity(total),
        };
        for dict in dicts {
            for glyph in &dict.glyphs {
                result.glyphs.push(glyph.clone());
            }
        }
        result
    }

    /// Select exported symbols according to the JBIG2 export algorithm.
    ///
    /// Given the input symbols and new symbols, produces the export list
    /// by toggling an export flag for runs of symbols.
    /// `flags[i]` = true means symbol i is exported.
    pub fn export(input_syms: &SymbolDict, new_syms: &SymbolDict, export_flags: &[bool]) -> Self {
        let total = input_syms.n_symbols() + new_syms.n_symbols();
        let mut result = Vec::new();

        for i in 0..total as usize {
            if i < export_flags.len() && export_flags[i] {
                let glyph = if (i as u32) < input_syms.n_symbols() {
                    input_syms.glyph(i as u32).cloned()
                } else {
                    new_syms.glyph(i as u32 - input_syms.n_symbols()).cloned()
                };
                result.push(glyph);
            }
        }

        SymbolDict { glyphs: result }
    }
}

/// Symbol dictionary segment flags (Table 13).
#[derive(Debug, Clone)]
pub struct SymbolDictParams {
    pub sdhuff: bool,
    pub sdrefagg: bool,
    pub sdtemplate: u8,
    pub sdrtemplate: u8,
    pub sdat: [i8; 8],
    pub sdrat: [i8; 4],
    pub sdnuminsyms: u32,
    pub sdnumnewsyms: u32,
    pub sdnumexsyms: u32,
}

impl SymbolDictParams {
    /// Parse symbol dictionary flags from segment data.
    /// Returns (params, bytes consumed after region header).
    pub fn parse(data: &[u8]) -> Option<(Self, usize)> {
        Self::parse_with_flags(data).map(|(params, _, offset)| (params, offset))
    }

    fn parse_with_flags(data: &[u8]) -> Option<(Self, u16, usize)> {
        // Minimum: 2 bytes flags + 4 bytes SDNUMEXSYMS + 4 bytes SDNUMNEWSYMS = 10
        if data.len() < 10 {
            return None;
        }

        let flags = u16::from_be_bytes([data[0], data[1]]);
        let sdhuff = flags & 1 != 0;
        let sdrefagg = (flags >> 1) & 1 != 0;
        let sdtemplate = ((flags >> 10) & 3) as u8;
        let sdrtemplate = ((flags >> 12) & 1) as u8;

        let mut offset = 2;

        // SDAT (adaptive template)
        let mut sdat = [0i8; 8];
        if !sdhuff {
            let n = if sdtemplate == 0 { 8 } else { 2 };
            if data.len() < offset + n {
                return None;
            }
            for i in 0..n {
                sdat[i] = data[offset + i] as i8;
            }
            offset += n;
        }

        // SDRAT (refinement adaptive template)
        let mut sdrat = [0i8; 4];
        if sdrefagg && sdrtemplate == 0 {
            if data.len() < offset + 4 {
                return None;
            }
            for i in 0..4 {
                sdrat[i] = data[offset + i] as i8;
            }
            offset += 4;
        }

        // SDNUMEXSYMS and SDNUMNEWSYMS
        if data.len() < offset + 8 {
            return None;
        }
        let sdnumexsyms = u32::from_be_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]);
        offset += 4;
        let sdnumnewsyms = u32::from_be_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]);
        offset += 4;

        Some((
            SymbolDictParams {
                sdhuff,
                sdrefagg,
                sdtemplate,
                sdrtemplate,
                sdat,
                sdrat,
                sdnuminsyms: 0,
                sdnumnewsyms,
                sdnumexsyms,
            },
            flags,
            offset,
        ))
    }
}

pub(crate) fn decode_symbol_dictionary(
    segment: &[u8],
    input: &SymbolTable,
    limits: &mut Limits,
) -> Result<SymbolDict> {
    let (mut params, flags, offset) = SymbolDictParams::parse_with_flags(segment)
        .ok_or_else(|| Jbig2Error::InvalidData("symbol dictionary segment too short".into()))?;
    let context_used = flags & 0x0100 != 0;
    if context_used && params.sdhuff && !params.sdrefagg {
        return Err(Jbig2Error::InvalidData(
            "huffman-coded symbol dictionary using a bitmap coding context".into(),
        ));
    }
    if context_used {
        return Err(Jbig2Error::UnsupportedFeature(
            "symbol dictionary using the bitmap coding context of another".into(),
        ));
    }
    let tables = if params.sdhuff {
        if params.sdrefagg {
            return Err(Jbig2Error::UnsupportedFeature(
                "huffman-coded symbol dictionary with refinement/aggregate coding".into(),
            ));
        }
        Some(HuffmanTables::select(flags)?)
    } else {
        None
    };
    params.sdnuminsyms = input.total()?;
    let n_input = params.sdnuminsyms;
    let n_all = n_input.checked_add(params.sdnumnewsyms).ok_or_else(|| {
        Jbig2Error::InvalidData("SDNUMINSYMS + SDNUMNEWSYMS overflows u32".into())
    })?;
    limits.budget.charge_slots::<Option<Jbig2Image>>(
        params.sdnumnewsyms,
        "symbol dictionary size overflows",
    )?;
    let mut new: Vec<Option<Jbig2Image>> = Vec::with_capacity(params.sdnumnewsyms as usize);
    let mut exported = SymbolDict::try_new(params.sdnumexsyms, limits.budget)?;
    let data = &segment[offset..];

    let mut count: u32 = 0;
    let mut take = |i: u32, new_symbols: &mut [Option<Jbig2Image>], budget: &mut Budget| {
        if count == params.sdnumexsyms {
            return Err(Jbig2Error::InvalidData(
                "symbol dictionary exports more symbols than SDNUMEXSYMS".into(),
            ));
        }
        let symbol = match i.checked_sub(n_input) {
            None => {
                let symbol = input.glyph(i).ok_or_else(|| {
                    Jbig2Error::InvalidData("exported input symbol is empty".into())
                })?;
                let mut copy = Jbig2Image::try_new(symbol.width, symbol.height, budget)?;
                copy.data.copy_from_slice(&symbol.data);
                copy
            }
            Some(j) => new_symbols[j as usize]
                .take()
                .ok_or_else(|| Jbig2Error::InternalError("new symbol exported twice".into()))?,
        };
        exported.set_glyph(count, symbol);
        count += 1;
        Ok(())
    };
    match tables {
        Some(tables) => {
            let end = huffman_symbols(&params, data, &tables, &mut new, limits.budget)?;
            let mut reader = HuffmanState::new(data.get(end..).unwrap_or_default());
            export_runs(
                n_all,
                params.sdnumexsyms,
                || {
                    let run = reader.get_number(&tables.exrunlength, "export run length")?;
                    u32::try_from(run)
                        .map_err(|_| Jbig2Error::InvalidData("negative export run length".into()))
                },
                |i| take(i, &mut new, limits.budget),
            )?;
        }
        None if n_all == 0 => {}
        None => {
            let state = &mut ArithState::new(data)?;
            let mut contexts = Contexts::new(&params, n_all, limits.budget)?;
            arithmetic_symbols(
                &params,
                state,
                input,
                n_input,
                &mut contexts,
                &mut new,
                limits,
            )?;
            let iaex = &mut contexts.iaex;
            export_runs(
                n_all,
                params.sdnumexsyms,
                || text::unsigned_number(iaex, state, "export run length"),
                |i| take(i, &mut new, limits.budget),
            )?;
        }
    }
    if count != params.sdnumexsyms {
        return Err(Jbig2Error::InvalidData(
            "symbol dictionary exports fewer symbols than SDNUMEXSYMS".into(),
        ));
    }
    Ok(exported)
}

pub(crate) struct SymbolTable<'a> {
    dicts_by_end: Vec<(u64, &'a SymbolDict)>,
}

impl<'a> SymbolTable<'a> {
    pub(crate) fn new(dicts: &[&'a SymbolDict]) -> Self {
        let mut table = SymbolTable {
            dicts_by_end: Vec::with_capacity(dicts.len()),
        };
        dicts.iter().for_each(|dict| table.push(dict));
        table
    }

    pub(crate) fn with_room_for(dicts: usize, budget: &mut Budget) -> Result<Self> {
        Ok(SymbolTable {
            dicts_by_end: budget.list_of(dicts)?,
        })
    }

    pub(crate) fn push(&mut self, dict: &'a SymbolDict) {
        let end = self.end() + u64::from(dict.n_symbols());
        self.dicts_by_end.push((end, dict));
    }

    fn end(&self) -> u64 {
        self.dicts_by_end.last().map_or(0, |&(end, _)| end)
    }

    pub(crate) fn total(&self) -> Result<u32> {
        u32::try_from(self.end())
            .map_err(|_| Jbig2Error::InvalidData("symbol count overflows u32".into()))
    }

    pub(crate) fn glyph(&self, id: u32) -> Option<&'a Jbig2Image> {
        let id = u64::from(id);
        let at = self.dicts_by_end.partition_point(|&(end, _)| {
            work::step(1);
            end <= id
        });
        let &(end, dict) = self.dicts_by_end.get(at)?;
        let from_end = u32::try_from(end - id).ok()?;
        dict.glyph(dict.n_symbols().checked_sub(from_end)?)
    }
}

fn export_runs(
    n_all: u32,
    exported: u32,
    mut run: impl FnMut() -> Result<u32>,
    mut take: impl FnMut(u32) -> Result<()>,
) -> Result<()> {
    let mut index: u32 = 0;
    let mut exporting = false;
    let most_runs = u64::from(n_all).min(2 * u64::from(exported)) + 1;
    let mut runs: u64 = 0;
    while index < n_all {
        work::step(1);
        if runs == most_runs {
            return Err(Jbig2Error::InvalidData(
                "more export runs than exporting SDNUMEXSYMS symbols takes".into(),
            ));
        }
        runs += 1;
        let end = index
            .checked_add(run()?)
            .filter(|&end| end <= n_all)
            .ok_or_else(|| {
                Jbig2Error::InvalidData("export run outside the dictionary's symbols".into())
            })?;
        if exporting {
            (index..end).try_for_each(&mut take)?;
        }
        index = end;
        exporting = !exporting;
    }
    Ok(())
}

fn arithmetic_symbols(
    params: &SymbolDictParams,
    state: &mut ArithState,
    input: &SymbolTable,
    n_input: u32,
    contexts: &mut Contexts,
    new: &mut Vec<Option<Jbig2Image>>,
    limits: &mut Limits,
) -> Result<()> {
    let mut height: u32 = 0;
    let mut classes: u64 = 0;
    while new.len() < params.sdnumnewsyms as usize {
        another_height_class(params, &mut classes)?;
        let dh = text::number(&mut contexts.iadh, state, "height class delta height")?;
        height = text::size(height, dh, "height class")?;
        let mut width: u32 = 0;
        while let Some(dw) = contexts.iadw.decode(state)? {
            more_symbols(params, new.len())?;
            width = text::size(width, dw, "symbol")?;
            let bitmap = match &mut contexts.coding {
                Coding::Direct(gb) => direct(params, state, width, height, gb, limits.budget)?,
                Coding::RefinementAggregate(aggregate_contexts) => {
                    let (iaai, text_contexts) = &mut **aggregate_contexts;
                    let symbols = |id: u32| match id.checked_sub(n_input) {
                        None => input.glyph(id),
                        Some(j) => new.get(j as usize).and_then(Option::as_ref),
                    };
                    let dimensions = (width, height);
                    aggregate(
                        params,
                        state,
                        symbols,
                        dimensions,
                        (iaai, text_contexts),
                        limits,
                    )?
                }
            };
            new.push(Some(bitmap));
        }
    }
    Ok(())
}

fn huffman_symbols(
    params: &SymbolDictParams,
    data: &[u8],
    tables: &HuffmanTables,
    new: &mut Vec<Option<Jbig2Image>>,
    budget: &mut Budget,
) -> Result<usize> {
    let mut position = 0;
    let mut mmr_changes = mmr::ChangingElements::default();
    let mut height: u32 = 0;
    let mut classes: u64 = 0;
    while new.len() < params.sdnumnewsyms as usize {
        another_height_class(params, &mut classes)?;
        let mut reader = HuffmanState::new(data.get(position..).unwrap_or_default());
        let dh = reader.get_number(&tables.dh, "height class delta height")?;
        height = text::size(height, dh, "height class")?;
        let first = new.len();
        let mut width: u32 = 0;
        let mut total: u32 = 0;
        loop {
            let (dw, oob) = reader.get(&tables.dw)?;
            if oob {
                break;
            }
            more_symbols(params, new.len())?;
            width = text::size(width, dw, "symbol")?;
            total = total.checked_add(width).ok_or_else(|| {
                Jbig2Error::InvalidData("height class wider than u32::MAX".into())
            })?;
            new.push(Some(Jbig2Image::try_new(width, height, budget)?));
        }
        let bmsize = reader.get_number(&tables.bmsize, "height class bitmap size")?;
        reader.align();
        position += reader.offset();
        let mut collective = Jbig2Image::try_new(total, height, budget)?;
        let length = match bmsize {
            0 => collective.data.len(),
            n => usize::try_from(n)
                .map_err(|_| Jbig2Error::InvalidData("negative height class bitmap size".into()))?,
        };
        let bitmap = data
            .get(position..)
            .and_then(|rest| rest.get(..length))
            .ok_or_else(|| {
                Jbig2Error::InvalidData("height class bitmap past the end of the data".into())
            })?;
        if bmsize == 0 {
            collective.data.copy_from_slice(bitmap);
        } else {
            mmr::decode_mmr_bitmap(bitmap, &mut collective, &mut mmr_changes, budget)?;
        }
        position += length;
        let mut x: i64 = 0;
        for symbol in new[first..].iter_mut().flatten() {
            symbol.compose(&collective, -x, 0, ComposeOp::Replace)?;
            x += i64::from(symbol.width);
        }
    }
    Ok(position)
}

fn another_height_class(params: &SymbolDictParams, classes: &mut u64) -> Result<()> {
    if *classes > u64::from(params.sdnumnewsyms) {
        return Err(Jbig2Error::InvalidData(
            "more height classes than SDNUMNEWSYMS and one".into(),
        ));
    }
    *classes += 1;
    Ok(())
}

fn more_symbols(params: &SymbolDictParams, decoded: usize) -> Result<()> {
    if decoded == params.sdnumnewsyms as usize {
        return Err(Jbig2Error::InvalidData(
            "symbol dictionary holds more symbols than SDNUMNEWSYMS".into(),
        ));
    }
    Ok(())
}

struct HuffmanTables {
    dh: HuffmanTable,
    dw: HuffmanTable,
    bmsize: HuffmanTable,
    exrunlength: HuffmanTable,
}

impl HuffmanTables {
    fn select(flags: u16) -> Result<Self> {
        if flags >> 6 & 1 != 0 {
            return Err(huffman::user_supplied("SDHUFFBMSIZE"));
        }
        let table_b1 = huffman::build_standard_table(0)?;
        Ok(HuffmanTables {
            dh: huffman::select_table(flags >> 2 & 3, &[3, 4], "SDHUFFDH")?,
            dw: huffman::select_table(flags >> 4 & 3, &[1, 2], "SDHUFFDW")?,
            bmsize: table_b1.clone(),
            exrunlength: table_b1,
        })
    }
}

struct Contexts {
    iadh: ArithIntCtx,
    iadw: ArithIntCtx,
    iaex: ArithIntCtx,
    coding: Coding,
}

enum Coding {
    Direct(Vec<ArithCx>),
    RefinementAggregate(Box<(ArithIntCtx, TextContexts)>),
}

impl Contexts {
    fn new(params: &SymbolDictParams, n_all: u32, budget: &mut Budget) -> Result<Self> {
        let coding = if params.sdrefagg {
            let text = TextContexts::new(text::symbol_code_length(n_all), budget)?;
            Coding::RefinementAggregate(Box::new((ArithIntCtx::new(), text)))
        } else {
            Coding::Direct(vec![0; generic::stats_size(params.sdtemplate)])
        };
        Ok(Contexts {
            iadh: ArithIntCtx::new(),
            iadw: ArithIntCtx::new(),
            iaex: ArithIntCtx::new(),
            coding,
        })
    }
}

fn direct(
    params: &SymbolDictParams,
    state: &mut ArithState,
    width: u32,
    height: u32,
    gb: &mut [ArithCx],
    budget: &mut Budget,
) -> Result<Jbig2Image> {
    let generic = GenericRegionParams {
        mmr: false,
        gb_template: params.sdtemplate,
        tpgdon: false,
        use_skip: false,
        ext_template: false,
        gbat: params.sdat,
    };
    let mut bitmap = Jbig2Image::try_new(width, height, budget)?;
    generic::decode_generic_region(&generic, state, &mut bitmap, gb)?;
    Ok(bitmap)
}

fn aggregate<'s>(
    params: &SymbolDictParams,
    state: &mut ArithState,
    symbols: impl Fn(u32) -> Option<&'s Jbig2Image>,
    (width, height): (u32, u32),
    (iaai, contexts): (&mut ArithIntCtx, &mut TextContexts),
    limits: &mut Limits,
) -> Result<Jbig2Image> {
    let instances = text::unsigned_number(iaai, state, "number of symbol instances")?;
    let mut bitmap = Jbig2Image::try_new(width, height, limits.budget)?;
    match instances {
        0 => {
            return Err(Jbig2Error::InvalidData(
                "aggregation of no symbol instance".into(),
            ))
        }
        1 => {
            let id = contexts.iaid.decode(state)?;
            let symbol = symbols(id).ok_or_else(|| {
                Jbig2Error::InvalidData("symbol ID names no symbol decoded so far".into())
            })?;
            let dx = text::number(&mut contexts.iardx, state, "refinement X offset")?;
            let dy = text::number(&mut contexts.iardy, state, "refinement Y offset")?;
            let reference = Refinement {
                template: params.sdrtemplate,
                bitmap: symbol,
                dx: i64::from(dx),
                dy: i64::from(dy),
                tpgron: false,
                grat: params.sdrat,
            };
            let gr = contexts.gr(params.sdrtemplate);
            refinement::decode_refinement(&reference, state, &mut bitmap, gr)?;
        }
        _ => {
            let region = TextRegionParams {
                sbhuff: false,
                sbrefine: true,
                sbdefpixel: false,
                sbcombop: ComposeOp::Or,
                transposed: false,
                refcorner: RefCorner::TopLeft,
                sbdsoffset: 0,
                sbnuminstances: instances,
                logsbstrips: 0,
                sbstrips: 1,
                sbrtemplate: params.sdrtemplate,
                sbrat: params.sdrat,
            };
            let mut coding = ArithmeticText { state, contexts };
            text::decode_text(&region, &mut coding, &mut bitmap, symbols, limits)?;
        }
    }
    Ok(bitmap)
}
