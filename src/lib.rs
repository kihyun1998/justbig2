//! justbig2 — Pure Rust JBIG2 decoder.
//!
//! # Quick Start
//!
//! ```rust
//! use justbig2::{Decoder, Page};
//!
//! let data = include_bytes!("../tests/fixtures/annex-h.jbig2");
//! let mut decoder = Decoder::new();
//! decoder.write(data).unwrap();
//!
//! if let Some(page) = decoder.page() {
//!     println!("{}x{} image, {} bytes", page.width, page.height, page.data.len());
//! }
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

use alloc::vec::Vec;

// Internal modules
pub mod arith;
pub mod arith_iaid;
pub mod arith_int;
pub mod bitreader;
pub mod budget;
pub mod decoder;
pub mod error;
pub mod generic;
pub mod halftone;
pub mod header;
pub mod huffman;
pub mod image;
pub mod mmr;
pub mod page;
pub mod refinement;
pub mod segment;
mod store;
pub mod symbol_dict;
pub mod text;
mod work;

// --- Public API re-exports ---

pub use decoder::{Decoder, StoredSegment};
pub use error::{Jbig2Error, Result};

/// A decoded JBIG2 page image.
#[derive(Debug, Clone)]
pub struct Page {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Row stride in bytes (= ceil(width / 8)).
    pub stride: u32,
    /// 1BPP pixel data, MSB-first, stride-aligned rows.
    pub data: Vec<u8>,
}

impl Page {
    /// Get a single pixel value (0 or 1). Returns 0 for out-of-bounds.
    pub fn get_pixel(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let byte_idx = (y * self.stride + x / 8) as usize;
        let bit_idx = 7 - (x % 8);
        (self.data[byte_idx] >> bit_idx) & 1
    }
}

impl Decoder {
    /// Get the next completed page as a [`Page`] struct.
    /// Returns `None` if no page is ready. A page is ready once its end of page
    /// segment has been read or [`finish`](Decoder::finish) has been called.
    pub fn page(&mut self) -> Option<Page> {
        self.page_out().map(|img| Page {
            width: img.width,
            height: img.height,
            stride: img.stride,
            data: img.data,
        })
    }
}

/// Convenience: decode a complete JBIG2 byte stream in one call.
///
/// A JBIG2 file must end each page with an end of page segment. In a file that
/// has an end of file segment, a page without one is `InvalidData`; in a file
/// that stops before both, the page is left out, and if the file is sequential
/// [`Decoder::finish`] gives it.
pub fn decode(data: &[u8]) -> Result<Vec<Page>> {
    decode_file(Decoder::new(), data)
}

/// [`decode`], failing with [`Jbig2Error::LimitExceeded`] before the decode
/// would allocate more than `limit` bytes in total for the page bitmap (the
/// growth of a page of unknown height included), every generic, text and
/// refinement region bitmap, the copy of the page area each refinement region
/// refines, symbol dictionary slots, every symbol bitmap a dictionary
/// decodes or copies, each refined symbol instance, the symbol ID (IAID)
/// context of each arithmetic-coded text region and
/// refinement/aggregate-coded dictionary, the symbol ID table of each
/// Huffman-coded text region, each pattern dictionary's collective bitmap,
/// pattern slots and patterns, and each halftone region's bitmap, skip mask,
/// gray-scale bitplanes and gray-scale values, and the lists built from the
/// input: the segments and pages and what finds them by number, the segment
/// numbers each segment refers to, the symbol dictionaries a segment refers to,
/// the changing elements of the MMR-coded rows and the returned `Vec`.
///
/// Not counted: the input not yet decoded and one copy of each segment's data
/// (together at most about 3 bytes for each byte of input), what the buffer of
/// a page of unknown height takes beyond its bitmap while it grows (up to 2
/// more times the bitmap), the arithmetic decoder's contexts (less than 70 KiB
/// at a time), and the segments given to [`Decoder::set_global_segments`] with
/// the index made for them.
pub fn decode_with_limit(data: &[u8], limit: usize) -> Result<Vec<Page>> {
    decode_file(Decoder::new_with_limit(limit), data)
}

/// Convenience: decode an embedded (headerless) JBIG2 stream.
///
/// The end of `data` ends every page still open, as [`Decoder::finish`] does:
/// a JBIG2 stream in a PDF has no end of page segment.
pub fn decode_embedded(data: &[u8]) -> Result<Vec<Page>> {
    decode_stream(Decoder::new_embedded(), None, data)
}

/// [`decode_embedded`] with the limit of [`decode_with_limit`].
pub fn decode_embedded_with_limit(data: &[u8], limit: usize) -> Result<Vec<Page>> {
    decode_stream(Decoder::new_embedded_with_limit(limit), None, data)
}

/// Convenience: decode an embedded JBIG2 stream with global segment data.
///
/// In PDF, JBIG2 images can share global segments (typically symbol
/// dictionaries) across multiple streams. Pass the global data from the
/// `JBIG2Globals` entry and the per-image stream data, whose end ends the page
/// as in [`decode_embedded`].
///
/// For decoding many images that share the same globals, use
/// [`Decoder::parse_globals()`] once instead, then
/// [`Decoder::set_global_segments()`] and [`Decoder::take_global_segments()`]
/// on each decoder in turn, to avoid re-parsing or copying them.
pub fn decode_embedded_with_globals(data: &[u8], globals: &[u8]) -> Result<Vec<Page>> {
    decode_stream(Decoder::new_embedded(), Some(globals), data)
}

/// [`decode_embedded_with_globals`] with the limit of [`decode_with_limit`],
/// counted across the globals and the stream together.
pub fn decode_embedded_with_globals_and_limit(
    data: &[u8],
    globals: &[u8],
    limit: usize,
) -> Result<Vec<Page>> {
    decode_stream(Decoder::new_embedded_with_limit(limit), Some(globals), data)
}

fn decode_file(mut decoder: Decoder, data: &[u8]) -> Result<Vec<Page>> {
    decoder.write(data)?;
    completed_pages(decoder)
}

fn decode_stream(mut decoder: Decoder, globals: Option<&[u8]>, data: &[u8]) -> Result<Vec<Page>> {
    if let Some(globals) = globals {
        decoder.set_globals(globals)?;
    }
    decoder.write(data)?;
    decoder.finish()?;
    completed_pages(decoder)
}

fn completed_pages(mut decoder: Decoder) -> Result<Vec<Page>> {
    let mut pages = decoder.budget.list_of(decoder.pages.completed())?;
    pages.extend(core::iter::from_fn(|| decoder.page()));
    Ok(pages)
}

#[cfg(test)]
mod tests;
