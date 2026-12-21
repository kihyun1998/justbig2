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
pub mod symbol_dict;
pub mod text;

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
    /// Returns `None` if no page is ready.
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
pub fn decode(data: &[u8]) -> Result<Vec<Page>> {
    decode_all(Decoder::new(), None, data)
}

/// [`decode`], failing with [`Jbig2Error::LimitExceeded`] before the decode
/// would allocate more than `limit` bytes in total for the page bitmap (the
/// growth of a page of unknown height included), every generic and text
/// region bitmap, symbol dictionary slots, every symbol bitmap a dictionary
/// decodes or copies, each refined symbol instance, the symbol ID (IAID)
/// context of each arithmetic-coded text region and
/// refinement/aggregate-coded dictionary, the symbol ID table of each
/// Huffman-coded text region, each pattern dictionary's collective bitmap,
/// pattern slots and patterns, and each halftone region's bitmap, skip mask,
/// gray-scale bitplanes and gray-scale values.
pub fn decode_with_limit(data: &[u8], limit: usize) -> Result<Vec<Page>> {
    decode_all(Decoder::new_with_limit(limit), None, data)
}

/// Convenience: decode an embedded (headerless) JBIG2 stream.
pub fn decode_embedded(data: &[u8]) -> Result<Vec<Page>> {
    decode_all(Decoder::new_embedded(), None, data)
}

/// [`decode_embedded`] with the limit of [`decode_with_limit`].
pub fn decode_embedded_with_limit(data: &[u8], limit: usize) -> Result<Vec<Page>> {
    decode_all(Decoder::new_embedded_with_limit(limit), None, data)
}

/// Convenience: decode an embedded JBIG2 stream with global segment data.
///
/// In PDF, JBIG2 images can share global segments (typically symbol
/// dictionaries) across multiple streams. Pass the global data from the
/// `JBIG2Globals` entry and the per-image stream data.
///
/// For decoding many images that share the same globals, use
/// [`Decoder::parse_globals()`] once and [`Decoder::set_global_segments()`]
/// on each decoder instead, to avoid re-parsing.
pub fn decode_embedded_with_globals(data: &[u8], globals: &[u8]) -> Result<Vec<Page>> {
    decode_all(Decoder::new_embedded(), Some(globals), data)
}

/// [`decode_embedded_with_globals`] with the limit of [`decode_with_limit`],
/// counted across the globals and the stream together.
pub fn decode_embedded_with_globals_and_limit(
    data: &[u8],
    globals: &[u8],
    limit: usize,
) -> Result<Vec<Page>> {
    decode_all(Decoder::new_embedded_with_limit(limit), Some(globals), data)
}

fn decode_all(mut decoder: Decoder, globals: Option<&[u8]>, data: &[u8]) -> Result<Vec<Page>> {
    if let Some(globals) = globals {
        decoder.set_globals(globals)?;
    }
    decoder.write(data)?;
    let mut pages = Vec::new();
    while let Some(page) = decoder.page() {
        pages.push(page);
    }
    Ok(pages)
}

#[cfg(test)]
mod tests;
