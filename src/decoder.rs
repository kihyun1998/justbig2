//! JBIG2 decoder context — top-level state machine.

use alloc::format;
use alloc::vec;
use alloc::vec::Vec;

use crate::arith::{ArithCx, ArithState};
use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::generic::{self, GenericRegionParams};
use crate::halftone::{self, PatternDict};
use crate::header::{FileHeader, Organization};
use crate::image::{ComposeOp, Jbig2Image};
use crate::mmr;
use crate::page::{Page, UNKNOWN_HEIGHT};
use crate::refinement::{self, Refinement};
use crate::segment::{RegionSegmentInfo, SegmentHeader, SegmentType, UNKNOWN_DATA_LENGTH};
use crate::store::{Pages, Segments, Unread};
use crate::symbol_dict::{self, SymbolDict, SymbolTable};
use crate::text::{self, TextRegionParams};
use crate::work::{Allowance, Limits};

#[cfg(test)]
std::thread_local! {
    pub(crate) static PANIC_ON_DISPATCH: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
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
    /// Decoded pattern dictionary result, if any.
    pub pattern_dict: Option<PatternDict>,
}

/// Top-level JBIG2 decoder context.
pub struct Decoder {
    pub(crate) state: DecoderState,
    pub(crate) buf: Unread,
    pub(crate) segments: Segments,
    pub(crate) segment_index: usize,
    pub(crate) pages: Pages,
    pub(crate) error: Option<Jbig2Error>,
    pub(crate) file_header: Option<FileHeader>,
    pub(crate) global_segments: Segments,
    pub(crate) budget: Budget,
    pub(crate) end_scanned_to: usize,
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
        Decoder {
            state,
            buf: Unread::default(),
            segments: Segments::default(),
            segment_index: 0,
            pages: Pages::default(),
            error: None,
            file_header: None,
            global_segments: Segments::default(),
            budget,
            end_scanned_to: 0,
        }
    }

    /// Submit data for decoding.
    ///
    /// Once a call has failed, every later call returns that error and
    /// decodes nothing more; pages completed before it can still be taken.
    ///
    /// A page is completed by its end of page segment. Where the input may
    /// leave that out, as a JBIG2 stream in a PDF does, call
    /// [`finish`](Decoder::finish) after the last `write`.
    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.buf.push(data);
        let processed = self.process();
        self.keep_error(processed)
    }

    /// Say that the input has ended, completing every page still open as its
    /// end of page segment would. Take the pages with [`page`](Decoder::page)
    /// or [`page_out`](Decoder::page_out).
    ///
    /// Fails with `InvalidData` when a page is open and the input ended
    /// inside a segment whose header had been read, or when a page of unknown
    /// height has no end of stripe segment after its last region, and with
    /// [`Jbig2Error::LimitExceeded`] when completing such a page would pass
    /// the decoder's limit. Trailing bytes too few for a segment header are
    /// ignored. With no page open, input cut short is not an error.
    ///
    /// Data written after a successful `finish` is ignored, and calling
    /// `finish` again does nothing. An error, from here or from an earlier
    /// [`write`](Decoder::write), is returned by every later call to either;
    /// pages completed before it can still be taken.
    ///
    /// # Example
    /// ```ignore
    /// let mut decoder = Decoder::new_embedded();
    /// decoder.write(stream_data)?;
    /// decoder.finish()?;
    /// let page = decoder.page();
    /// ```
    pub fn finish(&mut self) -> Result<()> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        let ended = self.end_input();
        self.keep_error(ended)
    }

    fn keep_error(&mut self, result: Result<()>) -> Result<()> {
        if let Err(error) = &result {
            self.buf.clear();
            self.error = Some(error.clone());
        }
        result
    }

    /// Get the next completed page, if any.
    pub fn page_out(&mut self) -> Option<Jbig2Image> {
        self.pages.hand_out()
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
    /// decoder.finish()?;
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
    /// Useful when the same globals are shared across many images: parse once
    /// with [`parse_globals()`](Decoder::parse_globals), then hand the segments
    /// from one decoder to the next, taking them back with
    /// [`take_global_segments()`](Decoder::take_global_segments). The segments
    /// are not charged to this decoder's limit.
    pub fn set_global_segments(&mut self, segments: Vec<StoredSegment>) {
        self.global_segments = Segments::already_decoded(segments);
    }

    /// Take the global segments back out of the decoder, to give them to the
    /// next one with [`set_global_segments()`](Decoder::set_global_segments).
    ///
    /// Returns the segments set with
    /// [`set_global_segments()`](Decoder::set_global_segments) or loaded with
    /// [`set_globals()`](Decoder::set_globals), without copying them, or an
    /// empty `Vec` where the decoder has none. Decoding does not change them,
    /// and they can be taken after [`write()`](Decoder::write) or
    /// [`finish()`](Decoder::finish) has failed: take them before returning the
    /// error with `?`, which would drop them with the decoder.
    ///
    /// The decoder is left without global segments. A text region, halftone
    /// region or symbol dictionary it decodes after that and that refers to one
    /// of them is an `InvalidData` error. Pages already completed can still be
    /// taken.
    ///
    /// The segments are in one decoder at a time, so decoders that run at the
    /// same time need a cache each: a clone, or a parse of their own.
    ///
    /// # Example
    /// ```ignore
    /// let mut cached = Decoder::parse_globals(globals_data)?;
    /// let mut images = Vec::new();
    /// for stream_data in streams {
    ///     let mut decoder = Decoder::new_embedded();
    ///     decoder.set_global_segments(cached);
    ///     let decoded = decoder.write(stream_data).and_then(|()| decoder.finish());
    ///     cached = decoder.take_global_segments();
    ///     match decoded {
    ///         Ok(()) => images.extend(decoder.page()),
    ///         Err(error) => eprintln!("image skipped: {error}"),
    ///     }
    /// }
    /// ```
    pub fn take_global_segments(&mut self) -> Vec<StoredSegment> {
        core::mem::take(&mut self.global_segments).into_list()
    }

    /// Parse global data and return the resulting segments for caching.
    ///
    /// Use with [`set_global_segments()`](Decoder::set_global_segments) and
    /// [`take_global_segments()`](Decoder::take_global_segments) to avoid
    /// re-parsing or copying the same globals for every image.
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
        Ok(self.segments.into_list())
    }

    fn end_input(&mut self) -> Result<()> {
        let inside_a_segment = matches!(
            self.state,
            DecoderState::SequentialBody | DecoderState::RandomBodies
        );
        if inside_a_segment && self.pages.first_open().is_some() {
            return Err(Jbig2Error::InvalidData(
                "input ends inside a segment while a page is open".into(),
            ));
        }
        while let Some(index) = self.pages.first_open() {
            self.end_page(index)?;
        }
        self.buf.clear();
        self.state = DecoderState::Eof;
        Ok(())
    }

    fn process(&mut self) -> Result<()> {
        while self.step()? {}
        Ok(())
    }

    fn step(&mut self) -> Result<bool> {
        match self.state {
            DecoderState::FileHeader => self.read_file_header(),
            DecoderState::SequentialHeader | DecoderState::RandomHeaders => {
                self.read_segment_header()
            }
            DecoderState::SequentialBody | DecoderState::RandomBodies => self.read_segment_data(),
            DecoderState::Eof => {
                self.buf.clear();
                Ok(false)
            }
        }
    }

    fn read_file_header(&mut self) -> Result<bool> {
        let Some((header, used)) = FileHeader::parse(self.buf.unread())? else {
            return Ok(false);
        };
        self.buf.skip(used);
        self.state = match header.organization {
            Organization::Sequential => DecoderState::SequentialHeader,
            Organization::RandomAccess => DecoderState::RandomHeaders,
        };
        self.file_header = Some(header);
        Ok(true)
    }

    fn read_segment_header(&mut self) -> Result<bool> {
        let Some((header, used)) =
            SegmentHeader::parse_with_budget(self.buf.unread(), &mut self.budget)?
        else {
            return Ok(false);
        };
        self.buf.skip(used);
        let end_of_file = header.seg_type == Some(SegmentType::EndOfFile);
        let segment = StoredSegment {
            header,
            data: Vec::new(),
            symbol_dict: None,
            pattern_dict: None,
        };
        self.segments.push(segment, used, &mut self.budget)?;
        if self.state == DecoderState::SequentialHeader {
            self.state = DecoderState::SequentialBody;
        } else if end_of_file {
            self.state = DecoderState::RandomBodies;
        }
        Ok(true)
    }

    fn read_segment_data(&mut self) -> Result<bool> {
        let Some(segment) = self.segments.get(self.segment_index) else {
            self.state = DecoderState::Eof;
            return Ok(true);
        };
        let length = match segment.header.data_length {
            UNKNOWN_DATA_LENGTH => match self.scan_for_end_sequence() {
                Some(length) => length,
                None => return Ok(false),
            },
            length => length as usize,
        };
        if self.buf.unread().len() < length {
            return Ok(false);
        }
        self.end_scanned_to = 0;
        self.segments[self.segment_index].data = self.buf.take(length);
        let index = self.segment_index;
        self.segment_index += 1;
        self.dispatch_segment(index)?;
        if self.state == DecoderState::SequentialBody {
            self.state = DecoderState::SequentialHeader;
        }
        Ok(true)
    }

    fn scan_for_end_sequence(&mut self) -> Option<usize> {
        let unread = self.buf.unread();
        let (params, at_flags) = GenericRegionParams::parse(*unread.get(17)?);
        let end_sequence = if params.mmr {
            [0x00, 0x00]
        } else {
            [0xFF, 0xAC]
        };
        let from = self.end_scanned_to.max(18 + at_flags);
        let found = unread
            .get(from..)
            .and_then(|rest| rest.windows(2).position(|pair| pair == end_sequence));
        match found {
            Some(at) => {
                self.end_scanned_to = from + at;
                Some(self.end_scanned_to + END_BYTES)
            }
            None => {
                self.end_scanned_to = from.max(unread.len().saturating_sub(1));
                None
            }
        }
    }

    fn dispatch_segment(&mut self, seg_idx: usize) -> Result<()> {
        #[cfg(test)]
        assert!(!PANIC_ON_DISPATCH.with(|armed| armed.get()));

        let header = &self.segments[seg_idx].header;
        let page_number = header.page_association;
        let Some(seg_type) = header.seg_type else {
            return Err(Jbig2Error::InvalidData(format!(
                "reserved segment type {} (T.88 7.3)",
                header.type_number()
            )));
        };

        match seg_type {
            SegmentType::PageInformation => self.begin_page(seg_idx),
            SegmentType::EndOfFile => self.end_file(),
            SegmentType::EndOfPage => {
                let page = self.open_page(page_number)?;
                self.end_page(page)
            }
            SegmentType::EndOfStripe => {
                let page = self.open_page(page_number)?;
                self.end_stripe(page, seg_idx)
            }
            SegmentType::SymbolDictionary => self.decode_symbol_dictionary(seg_idx),
            SegmentType::PatternDictionary => self.decode_pattern_dictionary(seg_idx),
            SegmentType::ColorPalette => Err(Jbig2Error::UnsupportedFeature(
                "color palette (type 54)".into(),
            )),
            SegmentType::Extension => check_extension(&self.segments[seg_idx].data),
            SegmentType::Profile | SegmentType::CodeTable => Ok(()),
            SegmentType::ImmediateGenericRegion | SegmentType::ImmediateLosslessGenericRegion => {
                let page = self.open_page_for_region(page_number)?;
                self.decode_immediate_generic(seg_idx, page)
            }
            SegmentType::ImmediateTextRegion | SegmentType::ImmediateLosslessTextRegion => {
                let page = self.open_page_for_region(page_number)?;
                self.decode_immediate_text(seg_idx, page)
            }
            SegmentType::ImmediateHalftoneRegion | SegmentType::ImmediateLosslessHalftoneRegion => {
                let page = self.open_page_for_region(page_number)?;
                self.decode_immediate_halftone(seg_idx, page)
            }
            SegmentType::ImmediateGenericRefinementRegion
            | SegmentType::ImmediateLosslessGenericRefinementRegion
                if header.referred_to_segments.is_empty() =>
            {
                let page = self.open_page_for_region(page_number)?;
                self.decode_immediate_refinement(seg_idx, page)
            }
            SegmentType::IntermediateTextRegion => {
                self.refuse_region(page_number, "intermediate text region (type 4)")
            }
            SegmentType::IntermediateHalftoneRegion => {
                self.refuse_region(page_number, "intermediate halftone region (type 20)")
            }
            SegmentType::IntermediateGenericRegion => {
                self.refuse_region(page_number, "intermediate generic region (type 36)")
            }
            SegmentType::IntermediateGenericRefinementRegion => self.refuse_region(
                page_number,
                "intermediate generic refinement region (type 40)",
            ),
            SegmentType::ImmediateGenericRefinementRegion => self.refuse_region(
                page_number,
                "immediate generic refinement region (type 42) referring to a segment",
            ),
            SegmentType::ImmediateLosslessGenericRefinementRegion => self.refuse_region(
                page_number,
                "immediate lossless generic refinement region (type 43) referring to a segment",
            ),
        }
    }

    fn open_page_for_region(&mut self, number: u32) -> Result<usize> {
        let page = self.open_page(number)?;
        self.pages[page].region_since_end_row = true;
        Ok(page)
    }

    fn refuse_region(&self, page_number: u32, name: &str) -> Result<()> {
        self.open_page(page_number)?;
        Err(Jbig2Error::UnsupportedFeature(name.into()))
    }

    fn begin_page(&mut self, seg_idx: usize) -> Result<()> {
        let number = self.segments[seg_idx].header.page_association;
        if number == 0 {
            return Err(Jbig2Error::InvalidData(
                "page information segment not associated with a page".into(),
            ));
        }
        match self.pages.find(number) {
            Some(index) if self.pages.is_open(index) => return Ok(()),
            Some(_) => {
                return Err(Jbig2Error::InvalidData(
                    "page information segment for a page after its end of page".into(),
                ))
            }
            None => {}
        }
        let mut page = Page::new();
        page.parse_info_with_budget(number, &self.segments[seg_idx].data, &mut self.budget)?;
        self.pages.begin(page, &mut self.budget)
    }

    fn open_page(&self, number: u32) -> Result<usize> {
        if number == 0 {
            return Err(Jbig2Error::InvalidData(
                "region, end of page or end of stripe segment not associated with a page".into(),
            ));
        }
        self.pages
            .find(number)
            .filter(|&index| self.pages.is_open(index))
            .ok_or_else(|| {
                Jbig2Error::InvalidData(
                    "segment associated with a page outside its page information and end of page"
                        .into(),
                )
            })
    }

    fn end_stripe(&mut self, index: usize, seg_idx: usize) -> Result<()> {
        let end_row = match self.segments[seg_idx].data[..] {
            [a, b, c, d] => u32::from_be_bytes([a, b, c, d]),
            _ => {
                return Err(Jbig2Error::InvalidData(
                    "end of stripe segment data is not one four-byte value".into(),
                ))
            }
        };
        let entry = &mut self.pages[index];
        let page = &mut entry.page;
        if !page.striped {
            return Err(Jbig2Error::InvalidData(
                "end of stripe segment on a page that is not striped".into(),
            ));
        }
        if page.end_row.is_some_and(|previous| end_row <= previous) {
            return Err(Jbig2Error::InvalidData(
                "end row not below the previous end row".into(),
            ));
        }
        if u64::from(end_row) > page.last_row_of_next_stripe() {
            return Err(Jbig2Error::InvalidData(
                "stripe larger than the page's maximum stripe size".into(),
            ));
        }
        if page.height != UNKNOWN_HEIGHT && end_row >= page.height {
            return Err(Jbig2Error::InvalidData("end row outside the page".into()));
        }
        if entry
            .last_row_modified
            .is_some_and(|last| last > u64::from(end_row))
        {
            return Err(Jbig2Error::InvalidData(
                "region before an end of stripe modifies rows below its end row".into(),
            ));
        }
        page.set_end_row(end_row);
        entry.last_row_modified = None;
        entry.region_since_end_row = false;
        Ok(())
    }

    fn end_page(&mut self, index: usize) -> Result<()> {
        let entry = &self.pages[index];
        if entry.page.height == UNKNOWN_HEIGHT
            && entry.page.end_row.is_some()
            && entry.region_since_end_row
        {
            return Err(Jbig2Error::InvalidData(
                "region segment between the last end of stripe and the end of page".into(),
            ));
        }
        self.pages.complete(index, &mut self.budget)
    }

    fn end_file(&mut self) -> Result<()> {
        if self.pages.first_open().is_some() {
            return Err(Jbig2Error::InvalidData(
                "end of file segment before a page's end of page".into(),
            ));
        }
        self.state = DecoderState::Eof;
        Ok(())
    }

    fn draw_region(
        &mut self,
        index: usize,
        image: &Jbig2Image,
        rsi: &RegionSegmentInfo,
        op: ComposeOp,
    ) -> Result<()> {
        let entry = &mut self.pages[index];
        let page = &mut entry.page;
        let rows = page.rows_modified(rsi.x, rsi.y, image.width, image.height);
        if let Some((first, last)) = rows {
            if page
                .end_row
                .is_some_and(|end_row| first <= u64::from(end_row))
            {
                return Err(Jbig2Error::InvalidData(
                    "region after an end of stripe modifies rows on or above its end row".into(),
                ));
            }
            if page.height == UNKNOWN_HEIGHT && last > page.last_row_of_next_stripe() {
                return Err(Jbig2Error::InvalidData(
                    "region reaches below the page's maximum stripe size".into(),
                ));
            }
            entry.last_row_modified = Some(entry.last_row_modified.map_or(last, |l| l.max(last)));
        }
        page.compose_rows(image, rsi.x, rsi.y, op, rows, &mut self.budget)
    }

    /// Decode an immediate generic region segment (type 38/39).
    fn decode_immediate_generic(&mut self, seg_idx: usize, page: usize) -> Result<()> {
        let data = &self.segments[seg_idx].data;
        if data.len() < 18 {
            return Err(Jbig2Error::InvalidData(
                "generic region segment too short".into(),
            ));
        }

        let rsi = RegionSegmentInfo::parse(&data[..17])?;
        let op = compose_op(rsi.op)?;
        let seg_flags = data[17];
        let (mut params, gbat_size) = GenericRegionParams::parse(seg_flags);

        let offset = 18 + gbat_size;
        if data.len() < offset {
            return Err(Jbig2Error::InvalidData(
                "generic region segment too short".into(),
            ));
        }
        params.set_gbat(&data[18..offset]);
        params.tpgdon &= rsi.width != 0;
        let unknown_length = self.segments[seg_idx].header.data_length == UNKNOWN_DATA_LENGTH;
        let (region_data, height) = if unknown_length {
            let after_coded = if params.mmr {
                END_BYTES
            } else {
                ROW_COUNT_BYTES
            };
            let Some(coded_length) = (data.len() - offset).checked_sub(after_coded) else {
                return Err(Jbig2Error::InvalidData(
                    "generic region segment too short".into(),
                ));
            };
            let coded = &data[offset..offset + coded_length];
            let row_count = &data[data.len() - ROW_COUNT_BYTES..];
            let row_count =
                u32::from_be_bytes([row_count[0], row_count[1], row_count[2], row_count[3]]);
            if row_count > rsi.height {
                return Err(Jbig2Error::InvalidData(
                    "row count above the generic region's height".into(),
                ));
            }
            (coded, row_count)
        } else {
            (&data[offset..], rsi.height)
        };

        let mut image = Jbig2Image::try_new(rsi.width, height, &mut self.budget)?;

        if params.mmr {
            let decoded = mmr::decode_mmr_bitmap(
                region_data,
                &mut image,
                &mut mmr::ChangingElements::default(),
                &mut self.budget,
            )?;
            if unknown_length && !decoded.ended_by_eofb {
                return Err(Jbig2Error::InvalidData(
                    "MMR generic region of unknown data length without an EOFB".into(),
                ));
            }
        } else {
            let stats_size = generic::stats_size(params.gb_template);
            let mut gb_stats = vec![0u8 as ArithCx; stats_size];
            let mut state = ArithState::new(region_data)?;
            generic::decode_generic_region(&params, &mut state, &mut image, &mut gb_stats)?;
        }

        self.draw_region(page, &image, &rsi, op)
    }

    fn decode_immediate_refinement(&mut self, seg_idx: usize, page: usize) -> Result<()> {
        let too_short =
            || Jbig2Error::InvalidData("generic refinement region segment too short".into());
        let data = &self.segments[seg_idx].data;
        if data.len() < 18 {
            return Err(too_short());
        }
        let rsi = RegionSegmentInfo::parse(&data[..17])?;
        let op = compose_op(rsi.op)?;
        if op != ComposeOp::Replace {
            return Err(Jbig2Error::InvalidData(
                "generic refinement region of the page not combined by REPLACE (T.88 7.4.7.5)"
                    .into(),
            ));
        }
        let flags = data[17];
        if flags & 0xFC != 0 {
            return Err(Jbig2Error::InvalidData(
                "reserved generic refinement region flags set (T.88 7.4.7.2)".into(),
            ));
        }
        let template = flags & 1;
        let (grat, coded) = if template == 0 {
            let grat = data.get(18..22).ok_or_else(too_short)?;
            ([grat[0], grat[1], grat[2], grat[3]], &data[22..])
        } else {
            ([0; 4], &data[18..])
        };

        let reference = self.pages[page].page.contents_of(
            rsi.x,
            rsi.y,
            rsi.width,
            rsi.height,
            &mut self.budget,
        )?;
        let refinement = Refinement {
            template,
            bitmap: &reference,
            dx: 0,
            dy: 0,
            tpgron: flags & 2 != 0 && rsi.width != 0,
            grat: grat.map(|at| at as i8),
        };
        let mut image = Jbig2Image::try_new(rsi.width, rsi.height, &mut self.budget)?;
        let mut gr_stats = vec![0 as ArithCx; refinement::refinement_stats_size(template)];
        let mut state = ArithState::new(coded)?;
        refinement::decode_refinement(&refinement, &mut state, &mut image, &mut gr_stats)?;

        self.draw_region(page, &image, &rsi, op)
    }

    fn allowance(&self, seg_idx: usize) -> Allowance {
        Allowance::for_segment(self.segments.length(seg_idx))
    }

    fn decode_symbol_dictionary(&mut self, seg_idx: usize) -> Result<()> {
        let allowance = self.allowance(seg_idx);
        let segment = &self.segments[seg_idx];
        let input = referred_symbols(
            &self.segments,
            &self.global_segments,
            &segment.header.referred_to_segments,
            &mut self.budget,
        )?;
        let limits = &mut Limits {
            budget: &mut self.budget,
            allowance,
        };
        let dict = symbol_dict::decode_symbol_dictionary(&segment.data, &input, limits)?;
        self.segments[seg_idx].symbol_dict = Some(dict);
        Ok(())
    }

    fn decode_pattern_dictionary(&mut self, seg_idx: usize) -> Result<()> {
        let segment = &self.segments[seg_idx];
        if !segment.header.referred_to_segments.is_empty() {
            return Err(Jbig2Error::InvalidData(
                "pattern dictionary referring to another segment (T.88 7.3.1)".into(),
            ));
        }
        let dict = halftone::decode_pattern_dictionary(&segment.data, &mut self.budget)?;
        self.segments[seg_idx].pattern_dict = Some(dict);
        Ok(())
    }

    fn decode_immediate_halftone(&mut self, seg_idx: usize, page: usize) -> Result<()> {
        let allowance = self.allowance(seg_idx);
        let segment = &self.segments[seg_idx];
        let data = &segment.data;
        if data.len() < 17 {
            return Err(Jbig2Error::InvalidData(
                "halftone region segment too short".into(),
            ));
        }
        let rsi = RegionSegmentInfo::parse(&data[..17])?;
        let op = compose_op(rsi.op)?;
        let pdict = match segment.header.referred_to_segments[..] {
            [number] => referred_segment(&self.segments, &self.global_segments, number)
                .and_then(|referred| referred.pattern_dict.as_ref()),
            _ => None,
        }
        .ok_or_else(|| {
            Jbig2Error::InvalidData(
                "halftone region not referring to exactly one pattern dictionary".into(),
            )
        })?;
        let limits = &mut Limits {
            budget: &mut self.budget,
            allowance,
        };
        let image =
            halftone::decode_halftone_bitmap(&data[17..], rsi.width, rsi.height, pdict, limits)?;
        self.draw_region(page, &image, &rsi, op)
    }

    fn decode_immediate_text(&mut self, seg_idx: usize, page: usize) -> Result<()> {
        let allowance = self.allowance(seg_idx);
        let data = &self.segments[seg_idx].data;
        if data.len() < 17 {
            return Err(Jbig2Error::InvalidData(
                "text region segment too short".into(),
            ));
        }

        let rsi = RegionSegmentInfo::parse(&data[..17])?;
        let op = compose_op(rsi.op)?;

        // Collect referred-to symbol dictionaries (local + global)
        let referred = &self.segments[seg_idx].header.referred_to_segments;
        let symbols = referred_symbols(
            &self.segments,
            &self.global_segments,
            referred,
            &mut self.budget,
        )?;

        let (params, huffman_flags, offset) = TextRegionParams::parse_with_flags(&data[17..])
            .ok_or_else(|| Jbig2Error::InvalidData("text region segment too short".into()))?;
        let region_data = &data[17 + offset..];
        let sbnumsyms = symbols.total()?;

        let limits = &mut Limits {
            budget: &mut self.budget,
            allowance,
        };
        let mut image = Jbig2Image::try_new(rsi.width, rsi.height, limits.budget)?;

        if params.sbhuff {
            text::decode_huffman_text_region(
                &params,
                huffman_flags,
                region_data,
                &mut image,
                &symbols,
                sbnumsyms,
                limits,
            )?;
        } else {
            let mut state = ArithState::new(region_data)?;
            text::decode_text_region_within(
                &params, &mut state, &mut image, &symbols, sbnumsyms, limits,
            )?;
        }

        self.draw_region(page, &image, &rsi, op)
    }
}

const END_SEQUENCE_BYTES: usize = 2;
const ROW_COUNT_BYTES: usize = 4;
const END_BYTES: usize = END_SEQUENCE_BYTES + ROW_COUNT_BYTES;

fn referred_symbols<'a>(
    segments: &'a Segments,
    global_segments: &'a Segments,
    referred: &[u32],
    budget: &mut Budget,
) -> Result<SymbolTable<'a>> {
    let mut symbols = SymbolTable::with_room_for(referred.len(), budget)?;
    for &number in referred {
        let segment = referred_segment(segments, global_segments, number);
        if let Some(dict) = segment.and_then(|s| s.symbol_dict.as_ref()) {
            symbols.push(dict);
        } else if segment.and_then(|s| s.header.seg_type) != Some(SegmentType::CodeTable) {
            return Err(Jbig2Error::InvalidData(
                "reference to neither a decoded symbol dictionary nor a tables segment (T.88 7.3.1)"
                    .into(),
            ));
        }
    }
    Ok(symbols)
}

fn referred_segment<'a>(
    segments: &'a Segments,
    global_segments: &'a Segments,
    number: u32,
) -> Option<&'a StoredSegment> {
    segments
        .find(number)
        .or_else(|| global_segments.find(number))
}

fn compose_op(op: u8) -> Result<ComposeOp> {
    ComposeOp::from_u8(op)
        .ok_or_else(|| Jbig2Error::InvalidData("external combination operator above 4".into()))
}

fn check_extension(data: &[u8]) -> Result<()> {
    let extension_type = data
        .get(..4)
        .ok_or_else(|| Jbig2Error::InvalidData("extension segment too short".into()))?;
    let necessary = extension_type[0] & 0x80 != 0;
    let reserved = extension_type[0] & 0x20 != 0;
    if necessary && !reserved {
        return Err(Jbig2Error::InvalidData(
            "necessary extension without the reserved bit (T.88 7.4.14)".into(),
        ));
    }
    if necessary {
        return Err(Jbig2Error::UnsupportedFeature(
            "extension segment marked necessary (T.88 7.4.14)".into(),
        ));
    }
    Ok(())
}
