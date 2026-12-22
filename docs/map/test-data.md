# Test data

What the tests decode, where it comes from, and how it reaches the published
crate.

## `tests/fixtures/annex-h.jbig2`

- It is the datastream printed in ITU-T T.88 (08/2018) Annex H.1, "Datastream
  example": 860 bytes, sha256
  `72f995d9ca340913d0558ce49ea61226c6c6e423b28a63111d537455e944fdcb`.
- Checked on 2026-12-07 against the T.88 text at `vendor/t88.pdf` (where it
  comes from: `docs/agents/thegraph.md`): the hex listing of H.1, which starts
  on the Recommendation's page 129, was rebuilt into bytes with
  `pdftotext -layout`. Every offset from 0 to 859 is listed, the listing's
  repeated rows agree with each other, and the result equals the file byte for
  byte. The one row left out is H.1's format illustration
  (`0023: 01 23 45 67 89 AB CD EF`), which is not part of the datastream.
- jbig2dec carries a copy of the same bytes; it is not the source.
- The size and black-pixel checks look at page 1: its size, that some pixel is
  black, that decoding twice or under a sufficient limit gives the same
  pixels, and that feeding it one byte at a time gives a page.
- `annex_h1_pages_1_and_2_are_figure_h1` in `src/tests/api.rs` compares the
  whole of pages 1 and 2 with Figure H.1, built as H.1 17) says from Figures
  H.5, H.6 and H.11. H.1 says the two pages are identical; page 1's text
  region (segment 3) is Huffman-coded and page 2's arithmetic-coded.
- `FIGURE_H11` in `src/tests/halftone.rs` holds Figure H.11, an image in the
  PDF, from two sources that agree pixel for pixel (2026-12-09): the figure
  on the PDF's page 142 (index 153) rendered with `pypdfium2` and read cell
  by cell, and the 32x36 pixels at (16, 15) of
  `vendor/t88-conformance/codeStreamTest1_TT1_TT00.bmp`. The pattern
  dictionary tests read Figure H.8's patterns from it: H.1 n) and o) draw
  pattern ng + mg at (4 ng, 4 mg).
- `codeStreamTest1_TT1.jb2` is not the same bytes as this fixture: the two
  differ at offsets 0x9B and 0x9C, `11 00` there against `01 10` here and in
  H.1 39) i), the symbol ID Huffman decoding table of page 1's text region
  (`cmp`, 2026-12-09). H.1 39) i) and j) walk the fixture's bytes, and the
  fixture, not that stream, decodes to its three BMPs (2026-12-22, #23;
  `symbol-dictionary-decoding.md`).
- `annex_h1_pages_2_and_3_carry_the_text_region_of_figure_h5` in
  `src/tests/api.rs` compares page 3, and the text region's place on page
  2, with Figure H.5 built from the figures Annex H.1 39) xxi) names
  (`symbol-dictionary-decoding.md`).
- `src/tests/symbol_dict.rs` decodes the symbol dictionaries (segments 0,
  2, 9, 16 and 17) through the same `annex_h_segment_data` and compares
  their symbols with Figures H.2, H.4 and H.12.
- `annex_h1_mmr_generic_region_matches_its_arithmetic_twin` in
  `src/tests/mmr.rs` finds segment 4 (MMR) and segment 11 (arithmetic) with
  the crate's file and segment header parsers, decodes each generic region
  straight from its data, and compares the two bitmaps
  (`mmr-decoding.md`).
- `src/tests/decoder.rs` moves segments 4 (MMR) and 11 (arithmetic) to the
  page's origin, gives them an unknown data length and compares each with
  its known-length twin; segment 4 is given the EOFB it lacks
  (`generic-region-decoding.md`, *Unknown data length*).
- `src/tests/decoder.rs` also takes the file apart as ISO 32000-1:2008 7.4.7
  has a PDF store it: no file header, end of page or end of file segments, the
  segments of page association 0 as the globals and each page's segments as a
  stream of its own. Each stream has to decode to the file's page. The page
  associations are left as the file has them, where 7.4.7 would write 1. The
  worked example of 7.4.7 itself is not used: its text is under "All rights
  reserved", and the maintainer chose this file instead (2026-12-22, #28).
- `src/tests/generic.rs` takes the generic regions and the segments that
  decode generic region bitmaps through the same `annex_h_segment_data`
  (which segments, and what they decode to: `generic-region-decoding.md`).
- `annex_h1_huffman_decodes_as_the_worked_example_states` in
  `src/tests/huffman.rs` takes segments 0, 2 and 3 through the same
  `annex_h_segment_data` and decodes the Huffman-coded values H.1 walks
  through (`huffman-decoding.md`).
- The tests, the bench and the Quick Start example in `src/lib.rs` read it with
  `include_bytes!`; a search for `annex-h.jbig2` finds each use.

## `TEST_STREAM` in the unit tests

- `src/tests/arith.rs` defines `TEST_STREAM` once, and the other test
  modules import it (a search for `TEST_STREAM` finds each use): the 30 bytes of encoded data printed in T.88
  (08/2018) Annex H.2, "Test sequence for arithmetic coder" (`84 C7 3B FC …
  FF AC`), followed by `00 00`. Checked on 2026-12-07 against `vendor/t88.pdf`:
  the 30 bytes equal the annex's listing. Decoding them from one context
  gives the annex's 32 bytes of decisions, which
  `decodes_the_t88_annex_h2_decisions` in `src/tests/arith.rs` checks.
- jbig2dec carries the same bytes in `jbig2_arith.c`; it is not the source.

## Streams built in the tests

- `src/tests/halftone.rs` builds pattern dictionaries and halftone regions,
  their bitmaps coded with the test encoder of `src/tests/generic.rs`
  (`encode_skipping`), whose template is gathered from strings drawn after
  T.88's figures, not from the decoder.
- `src/tests/budget.rs` builds segments, page information and generic
  regions byte by byte, and the other unit test modules take them through
  `pub(super)`. `tests/allocation_limit.rs` builds the same bytes again with
  its own `segment`, `page_info` and `generic_region`: it counts every
  allocation with a `#[global_allocator]`, so it is a crate of its own,
  where that allocator does not reach the unit tests, and a separate crate
  cannot see the library's `#[cfg(test)]` modules. With one integration test
  building segments, the copy is kept; a second one is where the builders
  go to one file both crates take in with `#[path]`.

## In the published crate

- `tests/fixtures/` is not in `Cargo.toml`'s `exclude`: the tests and the doc
  example that read the fixture ship in the `.crate`, and without it they do
  not compile there. Measured on 2026-12-07 with `cargo package`, unpacking the
  `.crate` and running `cargo test` in it: with `tests/fixtures/` excluded the
  library tests and `tests/integration.rs` fail with *couldn't read
  `tests/fixtures/annex-h.jbig2`*; shipped, the library tests, the integration
  tests and the doctests pass.
- `benches/` stays excluded. Cargo then drops the `[[bench]]` entry from the
  packaged manifest, warns *ignoring benchmark `decode` as `benches\decode.rs`
  is not included in the published package*, and sets `autobenches = false`.
- T.88 carries this notice on its page ii (the fourth page of
  `vendor/t88.pdf`): "© ITU 2019 / All rights reserved. No part of this
  publication may be reproduced, by any means whatsoever, without the prior
  written permission of ITU." The © there is a Symbol-font glyph, which
  `pdftotext` gives as U+F0E3.
- On 2026-12-07 the maintainer decided, with that notice in view, to ship the
  860 bytes in this `MIT OR Apache-2.0` repository and in the crate, and the
  same day extended it to Annex H.2's 30 bytes in `TEST_STREAM`.
