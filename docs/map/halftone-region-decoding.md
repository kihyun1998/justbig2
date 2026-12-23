# Halftone region decoding

How `src/halftone.rs` decodes a pattern dictionary segment (type 16) and an
immediate halftone region segment (types 22 and 23), and what it refuses.
`src/decoder.rs` dispatches them; the intermediate halftone region (type 20)
is `UnsupportedFeature` (`page-composition.md`). Written in #4 from ITU-T T.88
(08/2018) 6.6, 6.7, 7.3.1, 7.4.4, 7.4.5 and Annex C (where the text comes
from: `docs/agents/thegraph.md`). `pdftotext` drops the symbols of 6.6.5
and 6.6.5.1 (⌈ ⌉, ≤, ≥); they were read from the PDF's page 42 (index 53)
rendered with `pypdfium2`, as Table C.4 (page 104, index 115) was.

Each `InvalidData` below names the clause that forbids it, and what T.88
requires but the decoder does not check is under *Not checked*: the rule of
`page-composition.md` (#18).

## The pattern dictionary

- The header is `InvalidData` where 7.4.4.1 says "must": HDPW or HDPH of 0
  (7.4.4.1.2, 7.4.4.1.3: "must be greater than zero"), an HDTEMPLATE other
  than 0 with HDMMR 1, and a reserved flags bit 3 to 7 set (7.4.4.1.1),
  as is data shorter than its 7 bytes. A pattern dictionary that refers to
  another segment is `InvalidData` too (7.3.1: "must not refer to any other
  segment").
- The collective bitmap is (GRAYMAX + 1) × HDPW by HDPH pixels (6.7.5),
  decoded by MMR or by the generic region decoder with HDTEMPLATE, TPGDON 0
  and Table 27's AT pixels: A1 at (-HDPW, 0), and for template 0 A2 to A4 at
  (-3, -1), (2, -2) and (-2, -2). The arithmetic contexts start at zero for
  each dictionary (7.4.4.2 step 2). MMR data needs no EOFB here, since the
  segment's data length gives its byte count (6.2.6).
- -HDPW reaches -255, past Table 2's 8-bit GBATX; the generic decoder's
  crate-internal entry takes the AT pixels as `i16`
  (`generic-region-decoding.md`, *The AT pixels*).
- GRAYMAX of `u32::MAX`, whose GRAYMAX + 1 patterns do not fit `u32`, and a
  collective width past `u32::MAX`, are `InvalidData`.
- The decoded dictionary is kept on its stored segment
  (`StoredSegment::pattern_dict`), beside a symbol dictionary's
  `symbol_dict`, so a halftone region in the stream or in the globals finds
  it.

## Which dictionary a region uses

- A halftone region must refer to exactly one segment, a pattern dictionary
  (7.3.1: "must refer to exactly one segment, and this segment must be of
  type 16"). No reference, two (the same dictionary twice included), or one
  to a segment that holds no decoded pattern dictionary, or to a number no
  segment has, is `InvalidData`.
- The referred-to number is looked up in the stream's segments first, then
  in the globals, as for symbol dictionaries.

## The gray-scale image (Annex C)

- HBPP is ⌈log2 HNUMPATS⌉ (6.6.5 step 3): 0 for one pattern, where every
  gray-scale value is 0 and no bitplane is decoded.
- The bitplanes are decoded from the most significant down, each Gray-decoded
  by XOR with the one above (C.5); the top plane is XORed with an empty one,
  which changes nothing.
- Arithmetic bitplanes share one arithmetic decoder and one set of GB
  contexts across the region: 7.4.5.2 resets the contexts once, before the
  procedure, and Annex C does not reset them between planes. The template is
  HTEMPLATE, TPGDON 0, and Table C.4's AT pixels: A1 at (3, -1) for templates
  0 and 1 and (2, -1) for 2 and 3, A2 to A4 as for the pattern dictionary.
  `gray_scale_bitplanes_decode_with_the_at_pixels_of_table_c4` checks each
  template against the test encoder; Annex H.1 uses template 1 only.
- MMR bitplanes are decoded one after the other, each starting at the byte
  the previous one ended on (6.2.6). Each must end with an EOFB: 6.2.6 says
  the byte count is not known inside the gray-scale procedure, "In these
  cases, EOFB must be present". A bitplane without one is `InvalidData`, as
  #21 made an MMR generic region of unknown data length (`mmr-decoding.md`,
  *The end of the data*).
- The values are kept as one `u32` per grid position, row by row.

## HSKIP

- With HENABLESKIP 1, a grid position whose pattern lies wholly outside the
  region is skipped in every bitplane (6.6.5.1, 6.2.5.6): x + HPW ≤ 0,
  x ≥ HBW, y + HPH ≤ 0 or y ≥ HBH. Its pixels are 0, so its gray-scale value
  is 0, and its pattern is still drawn, clipped away (below).
  `grid_positions_drawing_nothing_are_skipped_in_the_bitplanes` puts a grid
  edge on each of the four bounds.
- HSKIP is made only for arithmetic coding: USESKIP is unused when MMR is 1
  (Table 2, note a). A region with HMMR 1 and HENABLESKIP 1, or HMMR 1 and
  an HTEMPLATE other than 0, is `InvalidData` (7.4.5.1.1: "If HMMR is 1,
  this field must contain the value 0", said of both fields).

## Drawing the patterns

- HGX, HGY, HRX and HRY hold 256 times their value (7.4.5.1.2.3 to
  7.4.5.1.3.2; 6.6.5: "a fractional part of 8 bits"). `grid_position`
  works out x and y of 6.6.5.2 in `i64` from them and shifts right by 8.
- The region is first filled with HDEFPIXEL, 0 or 1 (6.6.5 step 1).
- A combination operator (HCOMBOP) above 4 is `InvalidData`: 7.4.5.1.1 gives
  the field five values, 0 to 4, as 7.4.1.5 does for a region's external
  combination operator (`page-composition.md`). Data shorter than the 21 bytes
  of 7.4.5.1.1 to 7.4.5.1.3 is `InvalidData` too.
- Through the public `decode_halftone_region`, `gray_vals` holding fewer than
  HGW columns of HGH values is `InvalidData`: 6.6.5 step 4 decodes GI as an
  HGW by HGH image, and 6.6.5.2 reads GI[ng, mg] at every grid position. A
  grid position HENABLESKIP skips still needs its value.
- A gray-scale value at or above the number of patterns, at any grid
  position, is `InvalidData`: 6.6.5.2 ii) draws HPATS[GI[ng, mg]], and the
  dictionary holds HDPATS[0] to HDPATS[GRAYMAX] (6.7.5), so no pattern exists
  past the last. A pattern dictionary with no pattern refuses every grid
  this way; 7.4.4.1.4 makes GRAYMAX + 1 patterns, at least one. With HBPP
  bits, a decoded value can pass the last pattern when HNUMPATS is not a
  power of two.
- Both checks on the gray-scale values run before the region bitmap is
  written, so a refused region leaves the caller's bitmap as it was.
- Every grid position is drawn, HENABLESKIP or not: 6.6.5.2 does not read
  HSKIP. A pattern placed outside the region is clipped
  (`region-composition.md`).
- A grid of HGW 0 or HGH 0 has no position to draw or to skip, and costs
  nothing for the other dimension. The bytes the patterns draw are counted
  against the allowance of the segment; passing it is `ExcessiveWork`
  (`bounded-work.md`).
- The region is drawn on the page as other regions are: its external
  combination operator, checked before the region is decoded, and the
  striping rules (`page-composition.md`).

## What the budget counts

The pattern dictionary and halftone region items of `allocation-budget.md`,
*What the budget counts*, and the MMR decoder's lists of its *Lists built from
the input*. The bitplanes of a region share the two lists (`mmr-decoding.md`,
*Lines*), held by `mmr_bitplanes_after_the_first_charge_nothing_more`.
`a_halftone_page_charges_each_bitmap_and_the_gray_scale_values` decodes a
page under exactly the sum of those items and of the lists every stream is
charged for, and fails one byte short;
`a_halftone_region_allocates_what_it_charges` in
`tests/allocation_limit.rs` counts the bytes actually allocated for a
512-by-512 grid, and `an_mmr_pattern_dictionary_allocates_what_it_charges` and
`mmr_bitplanes_allocate_what_they_charge` do so for the two places that decode
MMR data here.
`a_pattern_dictionary_of_huge_or_many_patterns_exceeds_the_limit` gives #1's
halftone case through `decode_embedded_with_limit`: a dictionary of
patterns too large, and one of too many, each `LimitExceeded` under 1 MiB.

## Not checked

- That HGX and HGY put the grid's origin at its leftmost corner (6.6.5,
  NOTE 1: "HGX and HGY must be set so that the grid's origin is the leftmost
  corner"). The decoder draws the grid from wherever its origin is.

## Checked against

- Annex H.1, from `tests/fixtures/annex-h.jbig2` (`test-data.md`): the
  pattern dictionaries of segments 5 (MMR) and 12 (arithmetic) hold the 16
  patterns Figure H.11 draws; the gray-scale images of segments 6 (MMR) and
  13 (arithmetic) hold the values H.1 n) lists, GI[ng, mg] = ng + mg;
  pages 1 and 2 decode to Figure H.1, which holds Figure H.11.
- `vendor/t88-conformance/`, with a harness kept outside the repository
  (2026-12-09): the halftone regions of `codeStreamTest1_TT1` pages 1 and 2
  matched its BMPs (`_TT00.bmp`, `_TT01.bmp`). Since #23 that stream is
  `InvalidData` in page 1's text region (`symbol-dictionary-decoding.md`);
  the H.1 fixture, whose halftone regions are the same bytes, matches both
  BMPs whole (2026-12-22). No other stream there has a halftone region.
- Neither Annex H.1 nor a stream of `vendor/t88-conformance/` has an
  intermediate halftone region (type 20), the question #22 left for #4: H.1's
  halftone regions are type 23, segment 6 referring to 5 and segment 13 to
  12, as their segment headers give (read 2026-12-09).
