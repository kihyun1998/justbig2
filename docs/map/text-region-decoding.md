# Text region decoding

How `src/text.rs` decodes a text region (`decode_text_region`, and
`decode_text`, which symbol dictionaries also call for aggregate symbols). It
was written in #19 from ITU-T T.88 (08/2018) 6.4 and 7.4.3 (where the text
comes from: `docs/agents/thegraph.md`). Only the arithmetic coding variant
is decoded: a Huffman-coded text region (SBHUFF 1) is `UnsupportedFeature`
from `decode_text_region`, and the decoder leaves one blank on the page
(README, "Limitations").

## The procedure

- The region is first filled with SBDEFPIXEL (6.4.5 step 1).
- STRIPT starts at the first value IADT decodes, times −SBSTRIPS (6.4.5
  step 2), before the first strip. Each strip adds its delta T times
  SBSTRIPS; FIRSTS carries over from strip to strip, and CURS starts each
  strip at FIRSTS.
- A strip ends when IADS decodes OOB (Figure 19), including the strip that
  holds the last instance; the region ends when SBNUMINSTANCES instances
  are drawn and the strip is closed. An instance past SBNUMINSTANCES is
  `InvalidData`.
- CURT comes from IAIT only when SBSTRIPS is above 1; otherwise it is 0
  (6.4.9). Table 11 makes CURT unsigned, so a negative one is
  `InvalidData`.
- CURS moves before and after each instance as 6.4.5 vi) and xi) say: by
  the width less one for a non-transposed region whose REFCORNER is on the
  right (before) or the left (after), and by the height less one for a
  transposed one whose REFCORNER is at the bottom (before) or the top
  (after). With IDS + SBDSOFFSET of 0 two symbols therefore share a column.
- REFCORNER names the corner of the symbol that is put at (SI, TI), or at
  (TI, SI) when TRANSPOSED is 1.
- Coordinates are computed in `i128` and clamped to `i64` for
  `Jbig2Image::compose`, which clips what falls outside the region.

## Values past `i32`

- STRIPT, FIRSTS, CURS and TI are sums of `i32` values times SBSTRIPS, which
  can pass `i32`. They are computed exactly in `i128` and clamped to `i64`,
  so a sum past `i64` places the symbol at the far edge, outside the region.
  Whether such a sum should be `InvalidData`, wrap, or be clipped as now is
  #12's open question (#10 asks it of the text region); this note records
  what the code does and does not decide it.

## Refinement

- With SBREFINE 1, IARI decodes R for each instance; a value other than 0
  or 1 is `InvalidData`. With R 1 the instance bitmap is the refinement of
  the symbol (6.4.11): RDW, RDH, RDX and RDY, then the refinement procedure
  with Table 12's parameters: width and height the symbol's plus RDW and
  RDH, GRREFERENCEDX ⌊RDW/2⌋ + RDX and GRREFERENCEDY ⌊RDH/2⌋ + RDY (floor
  division, so −1/2 is −1), TPGRON 0, and SBRTEMPLATE and SBRAT.
- A refined size outside 0 to `u32::MAX` is `InvalidData`.
- The GR contexts are made at the first refinement, at zero, and shared by
  every refinement of the region (or, inside a symbol dictionary, of the
  dictionary).

## Symbols

- SBSYMS is the concatenation of the dictionaries the segment refers to, in
  order (Table 34); SBSYMCODELEN is ⌈log2 SBNUMSYMS⌉, 0 for one symbol or
  none. A symbol ID at or past SBNUMSYMS, or naming an empty slot, is
  `InvalidData`.
- A text region that refers to no dictionary has no symbols: it still
  decodes the initial STRIPT, and any instance it codes is `InvalidData`.

## What the budget counts

- The IAID context (`1 << SBSYMCODELEN` bytes, one byte for a region of no
  symbols) and the bitmap of each refined instance
  (`the_iaid_context_and_each_refined_bitmap_are_charged`). The region
  bitmap is the decoder's (`allocation-budget.md`).

## Checked against

- Annex H.1 segment 18 (page 3) and segment 10 (page 2) draw Figure H.5
  (`annex_h1_pages_2_and_3_carry_the_text_region_of_figure_h5`, built from
  H.1 39) xxi) rather than from the decoder). Segment 18 refines its third
  instance with SBRTEMPLATE 1.
- `src/tests/text.rs` decodes what the test encoder `Coder` writes and
  compares with the region the steps above draw, for each REFCORNER with
  and without TRANSPOSED, SBDSOFFSET, strips of two rows, several
  dictionaries, and a refined instance with negative odd RDW and RDH.

## Not checked

- That CURT is below SBSTRIPS, and the reserved bits of the flags.
- `TextRegionParams::parse` reads SBRAT only when SBHUFF is 0. 7.4.3.1.3
  makes it present whenever SBREFINE is 1 and SBRTEMPLATE is 0, Huffman
  coding included. Huffman text regions are not decoded, so nothing reads
  the field in that case yet.
