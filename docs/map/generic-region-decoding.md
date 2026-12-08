# Generic region decoding

How `src/generic.rs` decodes an arithmetic-coded generic region, and reads
the generic region segment flags and AT flags. It was written in #16 from
ITU-T T.88 (08/2018) 6.2.5, 7.4.6.2 and 7.4.6.3, with Figures 3 to 11 and
Table 5 (where the text comes from: `docs/agents/thegraph.md`). Figures 3
to 11 are images in `vendor/t88.pdf`: `pdftotext` drops them, and they were
read from pages 28 to 32 of the PDF rendered with `pypdfium2`.

## The context

- 6.2.5.7 leaves the order in which the template pixels are gathered into
  CX to the decoder, as long as it is "consistent and independent of the
  location of the AT pixels". The module gathers them in reading order, top
  row first and each row left to right, the first pixel the most
  significant bit: the order of 6.2.5.7's EXAMPLE, which gives
  `GB0011100101` for Figure 10. The AT pixels take the places Figures 3(a),
  4, 5 and 6 give them nominally.
- The order matters only where invocations share contexts: the symbols of
  one symbol dictionary (6.5.5), which share their GB contexts
  (`symbol-dictionary-decoding.md`), and the bitplanes of one gray-scale
  image (C.5), which the decoder does not decode yet (#4).
  `grep -rn decode_generic_region src --include=*.rs` outside `src/tests/`
  shows what calls the module.
- The context for SLTP is Figures 8 to 11 gathered in the same order:
  `0b10011_0110010_0101`, `0b0011_110010_101`, `0b001_11001_01` and
  `0b011001_0101`, one group per template row. Figure 10 gathered so is
  the EXAMPLE's value.
- 6.2.5.4 NOTE 4: SLTP's context is used even where a moved AT pixel makes
  it a context no pixel can have. `pixels_decoded_in_the_sltp_context_share_it_with_sltp`
  draws Figures 8 to 11 into an image so that pixels are decoded in the
  SLTP context too; without it a wrong SLTP context decodes the same, since
  a context nothing else uses starts and stays where SLTP alone moves it.

## Runs and the rows read

- The template is gathered as runs: pixels next to each other in reading
  order that lie next to each other in one row. With the AT pixels at their
  nominal places, templates 0 to 2 are three runs and template 3 two. A
  moved AT pixel is a run of its own, or lengthens the run it lands beside.
  The longest run is 8 pixels: template 0's middle row with A3 at (-4, -1)
  and A2 at (-3, -1).
- Each row's context is read whole only for its first pixel. For each next
  pixel every run shifts left by one, its leftmost pixel drops out, and the
  pixel that enters on its right is read from the image: from the row the
  run lies in, or from the row being decoded, whose pixels left of the
  current one are already written.
- Pixels outside the region read as 0 (6.2.5.2): each read is checked
  against the region's width, and a row above the region is not read.
- Nothing is allocated beyond the region bitmap, which the caller charges
  to the allocation budget (`allocation-budget.md`). Copying the rows the
  template reads into a buffer with zero margins, so that no read needed a
  check, allocated up to seven rows outside the budget: 402,720,506 bytes
  for a region 402,653,184 pixels wide and one high, under a limit of
  64 MiB. `tests/allocation_limit.rs` holds that decode within its limit;
  its arithmetic data makes the first SLTP decision 1, so the row is
  predicted and the test needs no pixel decoded.
- `decode_generic_region` writes every pixel of the region, so what the
  image held before does not matter (`every_pixel_of_the_region_is_written`).

## The AT pixels

- 7.4.6.3 lets the AT coordinates "take on values that are permitted
  according to Figure 7": a row above the pixel being decoded, or its own
  row left of it. Any other location of an AT pixel the template uses is
  `InvalidData`.
- Templates 1 to 3 use A1 only; 7.4.6.3 makes GBATX2 to GBATY4 zero for
  them, and the module does not read them.
- T.88 itself places one AT pixel outside Figure 7: Table 27 decodes a
  pattern dictionary with GBATX1 = -HDPW, and HDPW is a one-byte field from
  1 to 255 (7.4.4.1.2). From 129 up, -HDPW is outside Figure 7's range of
  -128 to 127 and outside what `gbat` (`i8`) holds, so the module cannot
  decode such a dictionary. Nothing reaches it yet, since pattern
  dictionaries are not decoded (#4): the `grep` above shows the callers. A
  caller of that kind needs the check to move to
  where the AT flags of 7.4.6.3 are read, and a wider `gbat`.

## What it does not decode

- EXTTEMPLATE (flags bit 4), which makes template 0 use twelve AT pixels
  (Figure 3(b), a 32-byte AT flags field). `GenericRegionParams::parse`
  reads the bit into `ext_template` and gives the 32-byte length, and
  `decode_generic_region` fails with `UnsupportedFeature` for template 0
  with it, since `gbat` holds four AT pixels. 7.4.6.2 and 7.4.6.3 give the
  bit a meaning only for template 0; with templates 1 to 3 it changes
  nothing. `codeStreamTest1_TT7` sets it.
- `use_skip` and `mmr`: there is no SKIP bitmap in the interface, and MMR
  data goes to `mmr::decode_generic_mmr`.

## Checked against

- Annex H.1, from `tests/fixtures/annex-h.jbig2`:
  - segment 11 (template 0, TPGDON 1) decodes to Figure H.6, a 54x44 frame
    two pixels wide;
  - segments 16 and 9 (symbol dictionaries, SDTEMPLATE 2) decode their
    symbols to Figures H.12 a) and H.4, with the IADH, IADW and IAEX values
    before and after each bitmap as H.1 and 6.5.5 give them;
  - segment 12 (pattern dictionary, HDTEMPLATE 3, A1 at (-4, 0) as Table 27
    places it) decodes to the bitmap of its MMR twin, segment 5 (Figure
    H.7).
- `vendor/t88-conformance/`, with a harness kept outside the repository
  (2026-12-08): `F01_200_TT10` (template 0) matches its BMP. In
  `codeStreamTest1_TT2` to `_TT5` (templates 0 and 1) every pixel off the
  BMP is one the BMP has black and the decode white, 83 in each: the text
  region, which the decoder leaves blank.
- No external stream has template 2 with TPGDON 1, or template 1 or 3 with
  TPGDON 1. Those are checked against the test encoder in
  `src/tests/generic.rs`, which gathers each template from strings drawn
  after Figures 3(a), 4, 5, 6 and 8 to 11 and encodes with `MqEncoder`
  (`arithmetic-decoding.md`).

## Speed

- `F01_200_TT10` (1728x2339, template 0), decoded 15 times by each side in a
  release build, seven runs alternating with the module it replaced (at
  commit 183d776), with the processor under 40 % busy (2026-12-08): median
  30.6 to 37.5 ms over the runs, against 24.6 to 27.9 ms; in each run
  between 1.15 and 1.34 times as long, 1.26 the median. Both decode the page
  to 104,990 black pixels. Under load from other processes the ratio was
  about the same: 1.22 in wall time over seven runs, 1.25 in CPU time over
  nine.
- The row decoder takes the runs as an array where there are two or three,
  the count with the AT pixels at their nominal places, so the compiler
  unrolls the loop over them. Measured on an earlier shape of this module,
  which copied the rows into a buffer instead of checking each read: with
  a slice for every template the page took about 33 ms against 29 ms, and
  reading every run whole at every pixel about 34 ms.
