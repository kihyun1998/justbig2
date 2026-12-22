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
  image (C.5, `halftone-region-decoding.md`).
  `grep -rn "decode_generic_region\|decode_bitmap" src --include=*.rs`
  outside `src/tests/` shows what calls the module.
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
  -128 to 127, outside Table 2's 8-bit GBATX and outside what `gbat` (`i8`)
  holds. `decode_generic_region` takes `gbat` and passes it on widened to
  `decode_bitmap`, the crate's own entry point, which takes the AT pixels as
  `i16`; the pattern dictionary decoder calls `decode_bitmap` with -HDPW
  (#4, `halftone-region-decoding.md`). The Figure 7 check that stays in the
  module is the one decoding needs: an AT pixel in a row below, or on or
  right of the pixel in its own row, is `InvalidData` at any width
  (`a_pattern_wider_than_128_pixels_decodes_with_the_at_pixel_of_table_27`).

## Unknown data length

How `src/decoder.rs` reads an immediate generic region segment (type 38)
whose data length is `0xFFFFFFFF`, from T.88 7.2.7 and the paragraph after
Table 37 in 7.4.6.4 (#21).

- The data part ends at the first end sequence after the AT flags, followed
  by a four-byte row count: `0xFF 0xAC` when MMR (bit 0 of the flags, the
  18th byte) is 0, `0x00 0x00` when it is 1. 7.2.7 says the sequence "can
  occur anywhere after that eighteenth byte"; the scan starts after the AT
  flags (7.4.6.1), which come right after that byte, since an end sequence
  cannot start inside them and AT values may spell one: GBATX1 = -1,
  GBATY1 = -84 is `0xFF 0xAC` and lies where Figure 7 allows
  (`an_end_sequence_in_the_adaptive_template_bytes_does_not_end_the_data`).
- The decoder waits for more input until the end sequence and the four bytes
  after it are buffered. It keeps where the scan stopped, so input written
  one byte at a time is scanned once, not once per `write`. Where the input
  ends without them, `write` gives no error, and `Decoder::finish` is
  `InvalidData` while a page is open, as for any segment whose data has not
  all arrived (`page-composition.md`, *The end of the input*).
- The region bitmap is as many rows high as the row count says. A row count
  above the region segment information's height is `InvalidData` (7.4.6.4:
  "must be no greater").
- The arithmetic decoder gets the data from the AT flags up to the row
  count, `0xFF 0xAC` included: 7.4.6.4's NOTE has that sequence "at the end
  of arithmetically-coded data", and E.2.10 lets the coded data be trimmed
  down to it, so data of `0xFF 0xAC` alone decodes as its known-length twin
  (`arithmetic_data_of_only_its_end_marker_decodes_as_its_known_length_twin`).
  The MMR decoder gets the data up to `0x00 0x00`, which T.88 does not count
  as MMR data; with an EOFB before it (below) the decoder never reads it.
- An MMR region of unknown data length must end with an EOFB, before a row
  or after the last one (6.2.6: "In these cases, EOFB must be present"); one
  without is `InvalidData`. 7.4.6.4's NOTE, that `0x00 0x00` cannot occur in
  MMR data, holds only with the EOFB: MMR data without one whose last code
  word ends in zeros can end in a `0x00` byte, and that byte with the first
  end byte is the first `0x00 0x00`. A probe (2026-12-09) with the 9-pixel
  row `H`, white 0, black 9, which packs to `0x26 0xA2 0x00`, and a row count
  of 1 decoded to `Ok` with no page before the EOFB was required, and is
  `InvalidData` now
  (`an_mmr_region_of_unknown_length_without_an_eofb_is_invalid_data`).
- A data length of `0xFFFFFFFF` on any other segment type, the immediate
  lossless generic region (type 39) included, is `InvalidData` where the
  segment header is parsed: 7.2.7 names only "Immediate generic region".
- Checked against the Annex H.1 regions (segments 4, MMR, and 11,
  arithmetic) moved to the page's origin and given an unknown length.
  Segment 4's data has no EOFB: its 204 coded bits end in the last byte's
  four padding zeros, so the tests give it one after bit 204, and for 20
  rows after bit 108, where the decoder ends row 20. Each region decodes
  to the page its known-length twin gives, fed whole, one byte per `write`
  and in the random-access organisation, and with a row count of 20 to its
  first 20 rows (`src/tests/decoder.rs`). No stream in
  `vendor/t88-conformance/` has an unknown data length.

## What it does not decode

- EXTTEMPLATE (flags bit 4), which makes template 0 use twelve AT pixels
  (Figure 3(b), a 32-byte AT flags field). `GenericRegionParams::parse`
  reads the bit into `ext_template` and gives the 32-byte length, and
  `decode_generic_region` fails with `UnsupportedFeature` for template 0
  with it, since `gbat` holds four AT pixels. 7.4.6.2 and 7.4.6.3 give the
  bit a meaning only for template 0; with templates 1 to 3 it changes
  nothing. `codeStreamTest1_TT7` sets it.
- `use_skip` and `mmr` in `decode_generic_region`: its interface has no
  SKIP bitmap, and MMR data goes to `mmr::decode_mmr_bitmap`
  (`mmr-decoding.md`). `decode_bitmap` takes a SKIP bitmap (6.2.5.6): a
  pixel it marks is left 0 and not decoded, and it still reads as 0 in the
  contexts of the pixels after it. The gray-scale image decoder passes HSKIP
  there (`halftone-region-decoding.md`). A SKIP bitmap of another size than
  the region is `InternalError`.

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
  region, which the decoder left blank then (before #19).
- No external stream has template 2 with TPGDON 1, or template 1 or 3 with
  TPGDON 1. Those are checked against the test encoder in
  `src/tests/generic.rs`, which gathers each template from strings drawn
  after Figures 3(a), 4, 5, 6 and 8 to 11 and encodes with `MqEncoder`
  (`arithmetic-decoding.md`).

## A region of no width

- When its rows are read and when not: `bounded-work.md`, *Loops that do not
  run*.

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
- The SKIP bitmap (#4) is a type parameter of the row decoder, and every
  region but a gray-scale bitplane is decoded with the type that skips
  nothing. Checking an `Option` at each pixel instead made `F01_200_TT10`
  slower: against commit c0feaa5, the median of 101 alternating pairs was
  1.022, 1.026 and 1.037 times as long over three sets, and 1.006, 1.007 and
  0.966 with the type parameter (release build, 2026-12-09). The processor
  was busy with other work: the median decode took 165 to 362 ms against a
  fastest of 33 to 40 ms, so only the pair ratios are read.
