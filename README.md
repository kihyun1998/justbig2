# justbig2

Pure Rust JBIG2 image decoder with `no_std` support.

Decodes JBIG2 (ITU T.88) compressed bi-level images used in PDF documents, fax transmissions, and document archival systems.

## Features

- **JBIG2 decoding** — Generic, Refinement, Text and Halftone regions; see [Supported Segment Types](#supported-segment-types) for what is not decoded yet
- **Arithmetic & MMR coding** — MQ arithmetic decoder + CCITT Group 4
- **Symbol dictionaries** — Glyph reuse across pages
- **Streaming API** — Feed data incrementally or all at once
- **`no_std` compatible** — Uses `alloc` only, no OS dependencies
- **Zero unsafe code** — Pure safe Rust

## Quick Start

Add to your `Cargo.toml`:

```toml
[dependencies]
justbig2 = "0.3"
```

Decode a JBIG2 file:

```rust
use justbig2::{decode, Page};

let data = std::fs::read("input.jb2").unwrap();
let pages = decode(&data).unwrap();

for page in &pages {
    println!("{}x{} pixels, {} bytes", page.width, page.height, page.data.len());
    // page.data is 1BPP, MSB-first, stride-aligned
    // page.get_pixel(x, y) returns 0 or 1
}
```

## API

### One-shot decoding

```rust
// Full JBIG2 file (with file header)
let pages = justbig2::decode(&data)?;

// Embedded stream (no file header, used in PDF)
let pages = justbig2::decode_embedded(&data)?;
```

### PDF with global segments

```rust
// One-shot with globals
let pages = justbig2::decode_embedded_with_globals(&stream, &globals)?;

// Or cache globals for reuse across many images
let mut cached = justbig2::Decoder::parse_globals(&globals)?;
let mut images = Vec::new();

for stream in &streams {
    let mut decoder = justbig2::Decoder::new_embedded();
    decoder.set_global_segments(cached);
    let decoded = decoder.write(stream).and_then(|()| decoder.finish());
    // Take the globals back before looking at the error
    cached = decoder.take_global_segments();
    match decoded {
        Ok(()) => images.extend(decoder.page()),
        Err(error) => eprintln!("image skipped: {error}"),
    }
}
```

`take_global_segments()` moves the cached globals out of the decoder without
copying them, also after `write()` or `finish()` has failed. An error returned
with `?` before that call drops them with the decoder. Decoders that run at the
same time need a cache each. For untrusted input, use
`parse_globals_with_limit()` and `new_embedded_with_limit()` in the same loop
(see [Untrusted input](#untrusted-input)).

### Untrusted input

The input declares the sizes the decoder allocates, so a stream of a few
hundred bytes can ask for gigabytes. The `*_with_limit` functions take a limit
in bytes for one decode and fail with `Jbig2Error::LimitExceeded` before an
allocation would pass it. The limit counts the page bitmap (the growth of a
page of unknown height included), every generic, text and refinement region
bitmap, the copy of the page area each refinement region refines, symbol
dictionary slots, every symbol bitmap a dictionary decodes or copies, each
refined symbol instance, the symbol ID (IAID) context of each arithmetic-coded text region and
refinement/aggregate-coded dictionary, the symbol ID table of each
Huffman-coded text region, each pattern dictionary's collective
bitmap, pattern slots and patterns, each halftone region's bitmap, skip mask,
gray-scale bitplanes and gray-scale values and, with globals, the globals
stream too. It also counts the lists the decoder builds from the input: its
segments and pages and what finds them by number, the segment numbers each
segment refers to, the symbol dictionaries a segment refers to, the changing
elements of the MMR-coded rows and the `Vec<Page>` a one-shot function returns.
A list that grows is counted again at its whole new size, so the count can be
more than is held at once.

The limit does not count:

- the input itself: the bytes not yet decoded and one copy of each segment's
  data, together at most about 3 bytes for each byte of input;
- the growth of a page of unknown height beyond its bitmap: while its buffer
  moves, the old and the new one together take up to 3 times the bitmap, of
  which the limit counts one;
- the arithmetic decoder's contexts, less than 70 KiB at a time;
- segments set with `set_global_segments()` and the index made for them.

So with a limit of L bytes and n bytes of input, a decode holds at most about
3 × L + 3 × n bytes at once, and about L + 3 × n where no page has an unknown
height.

```rust
const LIMIT: usize = 256 * 1024 * 1024;

let pages = justbig2::decode_with_limit(&data, LIMIT)?;
let pages = justbig2::decode_embedded_with_limit(&stream, LIMIT)?;
let pages = justbig2::decode_embedded_with_globals_and_limit(&stream, &globals, LIMIT)?;
```

A streaming decoder takes the limit when it is made, with
`Decoder::new_with_limit()` or `Decoder::new_embedded_with_limit()`, and the
limit covers the decoder's whole life: every `write()`, across pages. Cached
globals are limited once, when `Decoder::parse_globals_with_limit()` parses
them; segments set with `set_global_segments()` are not charged to the decoder
they are set on.

The functions without a limit still reject a bitmap of more than `u32::MAX`
bytes as `Jbig2Error::InvalidData`.

A few bytes can also ask for a lot of drawing: many symbols or patterns at one
place. With or without a limit, a text region, halftone region or symbol
dictionary segment fails with `Jbig2Error::ExcessiveWork` where it would draw
more than 64 bytes, or place more than 8 symbol instances, for each byte of the
segment and of the bitmaps it has drawn on so far. A region draws on one bitmap,
a symbol dictionary on one for each symbol made of several instances, in the
order it codes them. T.88 permits such a segment, so this refuses some valid
streams.

The limit is not a time limit. The time a decode can take grows with the limit
you set, and a decode without a limit has no practical bound on its time.

### Streaming decoder

```rust
use justbig2::Decoder;

let mut decoder = Decoder::new();
// For untrusted input: Decoder::new_with_limit(LIMIT), see above

// Feed data in chunks
decoder.write(&chunk1)?;
decoder.write(&chunk2)?;

// Say that the input has ended (see below)
decoder.finish()?;

// Retrieve completed pages
while let Some(page) = decoder.page() {
    // process page
}
```

A page is completed by its end of page segment, and can be taken as soon as
that has been written. A JBIG2 stream in a PDF has no such segment (ISO 32000-1
7.4.7), so call `finish()` after the last `write()`: it completes every page
still open. If a page is open and the input stops inside a segment, `finish()`
fails with `Jbig2Error::InvalidData`. The `decode_embedded*` functions call it
themselves; `decode()` and `decode_with_limit()` do not. In a file, a page
without its end of page segment is `Jbig2Error::InvalidData` once the end of
file segment is read, and is left out if the file stops before that segment.

Once `write()` or `finish()` returns an error, every later call to either
returns the same error and decodes nothing more; pages completed before it can
still be taken.

### Page struct

```rust
pub struct Page {
    pub width: u32,     // Image width in pixels
    pub height: u32,    // Image height in pixels
    pub stride: u32,    // Row stride in bytes (= ceil(width / 8))
    pub data: Vec<u8>,  // 1BPP pixel data, MSB-first
}

// Get individual pixel (0 = white, 1 = black)
let pixel = page.get_pixel(x, y);
```

## Supported Segment Types

| Type | Segment | Status |
|------|---------|--------|
| 0 | Symbol Dictionary | Supported (arithmetic; Huffman with the standard tables and no refinement/aggregate coding) |
| 4 | Intermediate Text Region | Not supported (`UnsupportedFeature`) |
| 6, 7 | Text Region | Supported (arithmetic; Huffman with the standard tables; refinement included) |
| 16 | Pattern Dictionary | Supported (arithmetic and MMR) |
| 20 | Intermediate Halftone Region | Not supported (`UnsupportedFeature`) |
| 22, 23 | Halftone Region | Supported (arithmetic and MMR) |
| 36 | Intermediate Generic Region | Not supported (`UnsupportedFeature`) |
| 38, 39 | Generic Region | Supported |
| 40 | Intermediate Refinement Region | Not supported (`UnsupportedFeature`) |
| 42, 43 | Refinement Region | Supported where it refers to no segment, and so refines the page; one that refers to a segment is not (`UnsupportedFeature`) |
| 48 | Page Information | Supported |
| 49, 50, 51 | End of Page/Stripe/File | Supported |
| 52 | Profile | Skipped |
| 53 | Code Table | Skipped; a segment that selects a user-supplied table is an error (see [Limitations](#limitations)) |
| 54 | Color Palette | Not supported (`UnsupportedFeature`) |
| 62 | Extension | Skipped; one marked necessary is an error (`docs/map/page-composition.md`) |
| Any other | Reserved by T.88 7.3 | `InvalidData` |

## Limitations

- **User-supplied Huffman tables in text regions** — Code table segments are not decoded, so a Huffman-coded text region that selects a user-supplied table fails with `Jbig2Error::UnsupportedFeature`.
- **Some symbol dictionaries** — An arithmetic-coded symbol dictionary that reuses the coding contexts of the one it refers to, a Huffman-coded one with refinement/aggregate coding, and one that selects a user-supplied Huffman table (code table segments are not decoded) fail with `Jbig2Error::UnsupportedFeature`.
- **12 adaptive template pixels (T.88 amendment 2)** — Not supported.
- **Colored region segments (T.88 amendment 3)** — Not supported.

## Minimum Supported Rust Version

The MSRV of the library is **1.78.0** (Rust edition 2021). Building the tests and benchmarks needs Rust 1.85 or newer, because the `clap_builder` 4.6.0 that criterion pulls in is an edition 2024 crate.

## `no_std` Usage

Disable the default `std` feature:

```toml
[dependencies]
justbig2 = { version = "0.3", default-features = false }
```

The library uses `alloc` for `Vec` and `String`. The `std::error::Error` impl is only available with the `std` feature.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
- MIT License ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.

Two pieces of test data are copied from ITU-T Recommendation T.88 (08/2018), which states "© ITU 2019 / All rights reserved. No part of this publication may be reproduced, by any means whatsoever, without the prior written permission of ITU.": `tests/fixtures/annex-h.jbig2` (the Annex H.1 datastream example) and the `TEST_STREAM` bytes in `src/tests/` (the Annex H.2 arithmetic coder test sequence). The licences above are not claimed for them.
