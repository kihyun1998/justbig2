//! JBIG2 decoder context — top-level state machine.

use alloc::vec;
use alloc::vec::Vec;

use crate::arith::{ArithCx, ArithState};
use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::generic::{self, GenericRegionParams};
use crate::header::{FileHeader, Organization};
use crate::image::{ComposeOp, Jbig2Image};
use crate::mmr;
use crate::page::{Page, PageState};
use crate::segment::{RegionSegmentInfo, SegmentHeader, SegmentType};
use crate::symbol_dict::{SymbolDict, SymbolDictParams};

#[cfg(test)]
std::thread_local! {
    pub(crate) static PANIC_ON_DISPATCH: core::cell::Cell<bool> = core::cell::Cell::new(false);
}

/// Decoder state machine states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecoderState {
    FileHeader,
    SequentialHeader,
    SequentialBody,
    RandomHeaders,
    RandomBodies,
    Eof,
}

/// A stored segment (header + data + optional result).
#[derive(Debug, Clone)]
pub struct StoredSegment {
    pub header: SegmentHeader,
    pub data: Vec<u8>,
    /// Decoded symbol dictionary result, if any.
    pub symbol_dict: Option<SymbolDict>,
}

/// Top-level JBIG2 decoder context.
pub struct Decoder {
    pub(crate) state: DecoderState,
    pub(crate) buf: Vec<u8>,
    pub(crate) segments: Vec<StoredSegment>,
    pub(crate) segment_index: usize,
    pub(crate) pages: Vec<Page>,
    pub(crate) current_page: usize,
    pub(crate) file_header: Option<FileHeader>,
    pub(crate) global_segments: Vec<StoredSegment>,
    pub(crate) budget: Budget,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Create a new decoder for a full JBIG2 file stream.
    pub fn new() -> Self {
        Self::start(DecoderState::FileHeader, Budget::unlimited())
    }

    /// [`new`](Decoder::new), failing with [`Jbig2Error::LimitExceeded`]
    /// before the decoder would allocate more than `limit` bytes in total,
    /// counted as [`decode_with_limit`](crate::decode_with_limit) counts
    /// them, over the decoder's whole life and every page it decodes.
    pub fn new_with_limit(limit: usize) -> Self {
        Self::start(DecoderState::FileHeader, Budget::new(limit))
    }

    /// Create a new decoder for an embedded (headerless) stream.
    pub fn new_embedded() -> Self {
        Self::start(DecoderState::SequentialHeader, Budget::unlimited())
    }

    /// [`new_embedded`](Decoder::new_embedded) with the limit of
    /// [`new_with_limit`](Decoder::new_with_limit).
    pub fn new_embedded_with_limit(limit: usize) -> Self {
        Self::start(DecoderState::SequentialHeader, Budget::new(limit))
    }

    fn start(state: DecoderState, budget: Budget) -> Self {
        let mut pages = Vec::with_capacity(4);
        pages.push(Page::new());
        Decoder {
            state,
            buf: Vec::new(),
            segments: Vec::new(),
            segment_index: 0,
            pages,
            current_page: 0,
            file_header: None,
            global_segments: Vec::new(),
            budget,
        }
    }

    /// Submit data for decoding.
    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        self.buf.extend_from_slice(data);
        self.process()
    }

    /// Get the next completed page, if any.
    pub fn page_out(&mut self) -> Option<Jbig2Image> {
        for page in &mut self.pages {
            if page.state == PageState::Complete {
                page.state = PageState::Returned;
                return page.image.clone();
            }
        }
        None
    }

    /// Load global segment data (e.g., from a PDF JBIG2Globals stream).
    ///
    /// In PDF, JBIG2 images can share global segments (typically symbol
    /// dictionaries) across multiple embedded streams. Call this before
    /// [`write()`](Decoder::write) on the embedded stream.
    ///
    /// # Example
    /// ```ignore
    /// let mut decoder = Decoder::new_embedded();
    /// decoder.set_globals(globals_data)?;
    /// decoder.write(stream_data)?;
    /// ```
    pub fn set_globals(&mut self, globals_data: &[u8]) -> Result<()> {
        let budget = core::mem::replace(&mut self.budget, Budget::new(0));
        let mut tmp = Decoder::start(DecoderState::SequentialHeader, budget);
        let written = tmp.write(globals_data);
        self.budget = tmp.budget;
        written?;
        self.global_segments = tmp.segments;
        Ok(())
    }

    /// Set pre-parsed global segments directly.
    ///
    /// Useful when the same globals are shared across many images —
    /// parse once with [`parse_globals()`](Decoder::parse_globals),
    /// then reuse with each decoder. The segments are not charged to this
    /// decoder's limit.
    pub fn set_global_segments(&mut self, segments: Vec<StoredSegment>) {
        self.global_segments = segments;
    }

    /// Parse global data and return the resulting segments for caching.
    ///
    /// Use with [`set_global_segments()`](Decoder::set_global_segments)
    /// to avoid re-parsing the same globals for every image.
    pub fn parse_globals(globals_data: &[u8]) -> Result<Vec<StoredSegment>> {
        Decoder::new_embedded().into_segments(globals_data)
    }

    /// [`parse_globals`](Decoder::parse_globals), failing with
    /// [`Jbig2Error::LimitExceeded`] before the parse would allocate more
    /// than `limit` bytes, counted as
    /// [`new_with_limit`](Decoder::new_with_limit) counts them.
    pub fn parse_globals_with_limit(
        globals_data: &[u8],
        limit: usize,
    ) -> Result<Vec<StoredSegment>> {
        Decoder::new_embedded_with_limit(limit).into_segments(globals_data)
    }

    fn into_segments(mut self, globals_data: &[u8]) -> Result<Vec<StoredSegment>> {
        self.write(globals_data)?;
        Ok(self.segments)
    }

    /// Internal: process buffered data through the state machine.
    fn process(&mut self) -> Result<()> {
        loop {
            match self.state {
                DecoderState::FileHeader => {
                    let Some((header, consumed)) = FileHeader::parse(&self.buf)? else {
                        return Ok(());
                    };
                    let next_state = match header.organization {
                        Organization::Sequential => DecoderState::SequentialHeader,
                        Organization::RandomAccess => DecoderState::RandomHeaders,
                    };
                    self.file_header = Some(header);
                    self.buf.drain(..consumed);
                    self.state = next_state;
                }
                DecoderState::SequentialHeader | DecoderState::RandomHeaders => {
                    match SegmentHeader::parse(&self.buf)? {
                        None => return Ok(()),
                        Some((header, consumed)) => {
                            self.buf.drain(..consumed);
                            let is_eof = header.seg_type == Some(SegmentType::EndOfFile);
                            self.segments.push(StoredSegment {
                                header,
                                data: Vec::new(),
                                symbol_dict: None,
                            });
                            if self.state == DecoderState::RandomHeaders {
                                if is_eof {
                                    self.state = DecoderState::RandomBodies;
                                }
                            } else {
                                self.state = DecoderState::SequentialBody;
                            }
                        }
                    }
                }
                DecoderState::SequentialBody | DecoderState::RandomBodies => {
                    if self.segment_index >= self.segments.len() {
                        self.state = DecoderState::Eof;
                        return Ok(());
                    }

                    let data_length = self.segments[self.segment_index].header.data_length;
                    let need = if data_length == 0xFFFFFFFF {
                        self.buf.len()
                    } else {
                        data_length as usize
                    };

                    if self.buf.len() < need {
                        return Ok(());
                    }

                    let seg_data: Vec<u8> = self.buf.drain(..need).collect();
                    self.segments[self.segment_index].data = seg_data;

                    self.dispatch_segment(self.segment_index)?;
                    self.segment_index += 1;

                    if self.state != DecoderState::Eof {
                        if self.state == DecoderState::RandomBodies {
                            if self.segment_index >= self.segments.len() {
                                self.state = DecoderState::Eof;
                            }
                        } else {
                            self.state = DecoderState::SequentialHeader;
                        }
                    }
                }
                DecoderState::Eof => {
                    return Ok(());
                }
            }
        }
    }

    /// Dispatch a single segment by index.
    fn dispatch_segment(&mut self, seg_idx: usize) -> Result<()> {
        #[cfg(test)]
        assert!(!PANIC_ON_DISPATCH.with(|armed| armed.get()));

        let seg_type = self.segments[seg_idx].header.seg_type;
        let page_assoc = self.segments[seg_idx].header.page_association;

        match seg_type {
            Some(SegmentType::PageInformation) => {
                let data = self.segments[seg_idx].data.clone();
                self.ensure_page(page_assoc);
                self.pages[self.current_page].parse_info_with_budget(
                    page_assoc,
                    &data,
                    &mut self.budget,
                )?;
            }
            Some(SegmentType::EndOfPage) => {
                self.pages[self.current_page].complete();
            }
            Some(SegmentType::EndOfStripe) => {
                let data = &self.segments[seg_idx].data;
                if data.len() >= 4 {
                    let end_row = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                    self.pages[self.current_page].set_end_row(end_row);
                }
            }
            Some(SegmentType::EndOfFile) => {
                self.state = DecoderState::Eof;
            }
            Some(SegmentType::ImmediateGenericRegion)
            | Some(SegmentType::ImmediateLosslessGenericRegion) => {
                self.decode_immediate_generic(seg_idx)?;
            }
            Some(SegmentType::SymbolDictionary) => {
                self.decode_symbol_dictionary(seg_idx)?;
            }
            Some(SegmentType::ImmediateTextRegion)
            | Some(SegmentType::ImmediateLosslessTextRegion) => {
                self.decode_immediate_text(seg_idx)?;
            }
            Some(SegmentType::Profile) | Some(SegmentType::Extension) => {}
            Some(SegmentType::IntermediateGenericRegion) => {
                return Err(Jbig2Error::UnsupportedFeature(
                    "intermediate generic region (type 36)".into(),
                ));
            }
            Some(SegmentType::ColorPalette) => {
                return Err(Jbig2Error::UnsupportedFeature(
                    "color palette (type 54)".into(),
                ));
            }
            None => {}
            _ => {
                // Other segment types: skip for now
            }
        }

        Ok(())
    }

    /// Decode an immediate generic region segment (type 38/39).
    fn decode_immediate_generic(&mut self, seg_idx: usize) -> Result<()> {
        let data = &self.segments[seg_idx].data;
        if data.len() < 18 {
            return Err(Jbig2Error::InvalidData(
                "generic region segment too short".into(),
            ));
        }

        let rsi = RegionSegmentInfo::parse(&data[..17])?;
        let seg_flags = data[17];
        let (mut params, gbat_size) = GenericRegionParams::parse(seg_flags);

        let offset = 18 + gbat_size;
        if data.len() < offset {
            return Err(Jbig2Error::InvalidData(
                "generic region segment too short".into(),
            ));
        }
        params.set_gbat(&data[18..offset]);
        let region_data = &data[offset..];

        let mut image = Jbig2Image::try_new(rsi.width, rsi.height, &mut self.budget)?;

        if params.mmr {
            mmr::decode_generic_mmr(region_data, &mut image)?;
        } else {
            let stats_size = generic::stats_size(params.gb_template);
            let mut gb_stats = vec![0u8 as ArithCx; stats_size];
            let mut as_ = ArithState::new(region_data)?;
            generic::decode_generic_region(&params, &mut as_, &mut image, &mut gb_stats)?;
        }

        let op = compose_op_from_u8(rsi.op);
        self.pages[self.current_page].add_result_with_budget(
            &image,
            rsi.x,
            rsi.y,
            op,
            &mut self.budget,
        )?;

        Ok(())
    }

    /// Decode a symbol dictionary segment (type 0) — simplified.
    fn decode_symbol_dictionary(&mut self, seg_idx: usize) -> Result<()> {
        let data = self.segments[seg_idx].data.clone();
        let referred = &self.segments[seg_idx].header.referred_to_segments;

        // Collect input symbol dictionaries from referred segments (local + global)
        let input_dicts = referred_symbol_dicts(&self.segments, &self.global_segments, referred);
        let sdnuminsyms = total_symbols(&input_dicts)?;

        if let Some((mut params, _offset)) = SymbolDictParams::parse(&data) {
            params.sdnuminsyms = sdnuminsyms;
            let dict = SymbolDict::try_new(params.sdnumnewsyms, &mut self.budget)?;
            self.segments[seg_idx].symbol_dict = Some(dict);
        }
        Ok(())
    }

    /// Decode an immediate text region segment (type 6/7) — simplified.
    fn decode_immediate_text(&mut self, seg_idx: usize) -> Result<()> {
        let data = &self.segments[seg_idx].data;
        if data.len() < 17 {
            return Err(Jbig2Error::InvalidData(
                "text region segment too short".into(),
            ));
        }

        let rsi = RegionSegmentInfo::parse(&data[..17])?;

        // Collect referred-to symbol dictionaries (local + global)
        let referred = &self.segments[seg_idx].header.referred_to_segments;
        let dict_refs = referred_symbol_dicts(&self.segments, &self.global_segments, referred);

        // Parse text region params from data[17..]
        if let Some((params, offset)) = crate::text::TextRegionParams::parse(&data[17..]) {
            let region_data = &data[17 + offset..];
            let sbnumsyms = total_symbols(&dict_refs)?;

            let mut image = Jbig2Image::try_new(rsi.width, rsi.height, &mut self.budget)?;

            if !params.sbhuff && sbnumsyms > 0 {
                let mut as_ = ArithState::new(region_data)?;
                crate::text::decode_text_region_with_budget(
                    &params,
                    &mut as_,
                    &mut image,
                    &dict_refs,
                    sbnumsyms,
                    &mut self.budget,
                )?;
            }

            let op = compose_op_from_u8(rsi.op);
            self.pages[self.current_page].add_result_with_budget(
                &image,
                rsi.x,
                rsi.y,
                op,
                &mut self.budget,
            )?;
        }

        Ok(())
    }

    fn ensure_page(&mut self, _page_number: u32) {
        for (i, page) in self.pages.iter().enumerate() {
            if page.state == PageState::Free {
                self.current_page = i;
                return;
            }
        }
        self.current_page = self.pages.len();
        self.pages.push(Page::new());
    }
}

fn referred_symbol_dicts<'a>(
    segments: &'a [StoredSegment],
    global_segments: &'a [StoredSegment],
    referred: &[u32],
) -> Vec<&'a SymbolDict> {
    referred
        .iter()
        .filter_map(|&number| {
            segments
                .iter()
                .chain(global_segments)
                .find(|s| s.header.number == number)
        })
        .filter_map(|s| s.symbol_dict.as_ref())
        .collect()
}

fn total_symbols(dicts: &[&SymbolDict]) -> Result<u32> {
    dicts.iter().try_fold(0u32, |total, d| {
        total
            .checked_add(d.n_symbols())
            .ok_or_else(|| Jbig2Error::InvalidData("symbol count overflows u32".into()))
    })
}

fn compose_op_from_u8(v: u8) -> ComposeOp {
    match v & 7 {
        0 => ComposeOp::Or,
        1 => ComposeOp::And,
        2 => ComposeOp::Xor,
        3 => ComposeOp::Xnor,
        4 => ComposeOp::Replace,
        _ => ComposeOp::Or,
    }
}
