# Halftone region decoding

What `src/halftone.rs` refuses when it places patterns on a halftone grid
(`HalftoneRegionParams::parse`, `decode_halftone_region`). The decoder does
not call it yet: pattern dictionary and halftone region segments are skipped
(README, "Supported Segment Types"; issue #4). Each refusal below names the
ITU-T T.88 (08/2018) clause it rests on.

- A combination operator (HCOMBOP) above 4 is `InvalidData`: 7.4.5.1.1 gives
  the field five values, 0 to 4, as 7.4.1.5 does for a region's external
  combination operator (`page-composition.md`). Data shorter than the 21 bytes
  of 7.4.5.1.1 to 7.4.5.1.3 is `InvalidData` too.
- `gray_vals` holding fewer than HGW columns of HGH values is `InvalidData`:
  6.6.5 step 4 decodes GI as an HGW by HGH image, and 6.6.5.2 reads
  GI[ng, mg] at every grid position. A grid position HENABLESKIP skips still
  needs its value.
- A gray-scale value at or above the number of patterns, at any grid
  position, is `InvalidData`: 6.6.5.2 ii) draws HPATS[GI[ng, mg]], and the
  dictionary holds HDPATS[0] to HDPATS[GRAYMAX] (6.7.5), so no pattern exists
  past the last. A pattern dictionary with no pattern refuses every grid
  this way; 7.4.4.1.4 makes GRAYMAX + 1 patterns, at least one.
- Both checks on `gray_vals` run before the region bitmap is written, so a
  refused region leaves the caller's bitmap as it was.
- Every grid position is drawn, HENABLESKIP or not: 6.6.5.2 does not read
  HSKIP, which only marks the bitplane pixels 6.6.5.1 leaves 0 (6.2.5.6).
  A pattern placed outside the region is clipped (`region-composition.md`).
