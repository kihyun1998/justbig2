# Refinement region decoding

How `src/refinement.rs` decodes a generic refinement region. It was written
in #17 from ITU-T T.88 (08/2018) 6.3 and 7.4.7, with Figures 7 and 12 to 16
(where the text comes from: `docs/agents/thegraph.md`). Figures 12 to 16 are
images in `vendor/t88.pdf`: `pdftotext` drops them, and they were read from
pages 34 to 36 of the PDF (0-based page indexes 33 to 35) rendered with
`pypdfium2`.

## The context

- 6.3.5.6 3) c) ii) leaves the order in which the template pixels are
  gathered into CX to the decoder, as long as it is "consistent and
  independent of the location of the AT pixels". The module gathers them in
  the order of the EXAMPLE under 3) c) iii): reading order, the pixels of
  the region before those of the reference, the first pixel the most
  significant bit. That gives `GR0000001000` for Figure 15, the EXAMPLE's
  value.
- Template 0 (Figure 12) takes four region pixels, RA1 at (-1, -1) then
  (0, -1), (1, -1) and (-1, 0), and the 3x3 reference block centred on the
  pixel, RA2 at its top left. Template 1 (Figure 13) takes the same four
  region pixels with no AT pixel, and six reference pixels: (0, -1), the
  three of row 0 and (0, 1), (1, 1).
- The reference pixel aligned with region pixel (X, Y) is
  (X − GRREFERENCEDX, Y − GRREFERENCEDY) (6.3.5.3). Annex H.1's text region
  (segment 18) refines its third symbol instance with GRREFERENCEDY = −1,
  and `annex_h1_text_region_refines_figure_h12_b_into_h2` decodes it to
  Figure H.2 only with that sign.
- Pixels outside the region or the reference read as 0 (6.3.5.2), both for
  the context and for the TPGR test.
- The SLTP context is Figure 14 or 15 gathered in the same order:
  `0b0000_000010000` and `0b0000_001000`. The context is shared with the
  pixels whose template has those values, so the order matters for it.
  `pixels_decoded_in_the_sltp_context_share_it_with_sltp` draws isolated
  reference pixels so that pixels are decoded in that context too.
- The template is gathered as runs, as in `generic-region-decoding.md`: a
  run is pixels of one image next to each other in one row. A run of the
  region and a run of the reference are never merged, even when they lie
  side by side. Each row's context is read whole for its first pixel, then
  shifted, with the pixel entering each run read from its image. Nothing is
  allocated: the runs are held in fixed arrays.

## Typical prediction (TPGRON)

- With TPGRON, SLTP is decoded before each row and LTP ^= SLTP
  (6.3.5.6 3) b)). In a row with LTP = 1, a pixel whose 3x3 reference block
  (Figure 16), centred on the reference pixel aligned with it, holds nine
  equal values takes that value without a decision; every other pixel is
  decoded with the template. The 3x3 block is gathered as a nine-bit window
  that slides along the row like the context; the pixel is predicted when
  the window is 0 or 0x1FF.
- A block that reaches past the reference reads 0 there, so a white pixel
  at the reference's edge is predicted
  (`tpgron_reads_the_reference_outside_its_bounds_as_0`), and a black one
  is not.
- Three tests hold the prediction with decisions worked out by hand from
  6.3.5.6 and Figures 13, 15 and 16, encoded with `MqEncoder`
  (`arithmetic-decoding.md`): `tpgron_predicts_pixels_whose_reference_neighbourhood_is_uniform`,
  `tpgron_reads_the_reference_outside_its_bounds_as_0` and
  `tpgron_decodes_a_pixel_whose_neighbourhood_is_not_uniform`. The context
  values they list follow the module's gathering order, which only the SLTP
  context depends on: any other consistent order relabels the contexts and
  decodes the same.

## The AT pixels

- 7.4.7.3 lets GRATX1 to GRATY2 "take on values that are permitted
  according to 6.3.5.3", and 6.3.5.3 says: "The AT pixel RA1 can be located
  anywhere in the field shown in Figure 7, not including the current pixel.
  The AT pixel RA2 can be located anywhere in the range (−128, −128) to
  (127, 127) in the reference bitmap."
- RA1 is therefore checked as a generic region's AT pixels are
  (`generic-region-decoding.md`): on or right of the pixel in its row, or in
  a row below, is `InvalidData`. Every `i8` pair is a valid RA2, so RA2 is
  not checked. Template 1 has no AT pixel and `grat` is not read for it.

## A region that refines the page

An immediate generic refinement region segment (types 42 and 43) that refers to
no segment (#26; one that refers to a segment: `page-composition.md`,
*Segments the decoder does not decode*):

- GRREFERENCE is the page buffer "restricted to the area of the page buffer
  specified by this segment's region segment information field" (7.4.7.4),
  GRREFERENCEDX and GRREFERENCEDY are 0 (Table 38), and the result replaces
  that area (7.4.7.5 step 1, 8.2 step 5 c)). A page pixel just outside the area
  is therefore outside the reference and reads as 0, for the template and for
  the TPGR test. That is why the area is copied (`Page::contents_of`): lending
  the whole page with an offset would read the page's pixel there.
- The copy is clipped to the page, so the part of the region outside the page
  has a reference of 0 too. T.88 does not say what the reference holds there;
  0 is what 6.3.5.2 gives outside a reference bitmap.
- On a page of unknown height the rows the buffer does not hold yet are copied
  as the page's default pixel value, which is what the page holds there (8.2
  step 3). The page does not grow for the copy, only when the region is drawn,
  after the stripe rules (`page-composition.md`, *Stripes*).
- A flags bit from 2 to 7 set is `InvalidData` (7.4.7.2), and so is an external
  combination operator other than REPLACE (7.4.7.5 step 1).
- `a_refinement_region_reads_the_page_outside_its_area_as_0` holds the first
  point with contexts worked out by hand from Figures 13, 15 and 16. The other
  tests take their data from the test encoder, so they do not hold a reading of
  6.3 it shares with the decoder. The conformance data holds no such segment
  (*Checked against*).

## Checked against

- Annex H.1, from `tests/fixtures/annex-h.jbig2`, walking the integer
  decoders by hand in the order H.1 lists them:
  - segment 17 (symbol dictionary, SDRTEMPLATE 0, RA1 and RA2 at
    (−1, −1)) refines Figure H.12 a) into Figure H.12 b), and the IADW and
    IAAI values after it are H.1's 8 and 2;
  - segment 18 (text region, SBRTEMPLATE 1) refines Figure H.12 b) into
    Figure H.2 with GRREFERENCEDX 0 and GRREFERENCEDY −1, and IADS, IAID,
    IARI and IADS after it give 0, 2, 0 and OOB.
- Neither uses TPGRON: Tables 12 and 18 set it to 0 for refinement inside
  text regions and symbol dictionaries.
- `vendor/t88-conformance/` reaches no refinement: no stream has a segment
  of type 40, 42 or 43, and the streams with refinement inside a symbol
  dictionary or a text region (`codeStreamTest1_TT5`,
  `codeStreamTest2_TT6`, `codeStreamTest3_TT8`) fail before it
  (`symbol-dictionary-decoding.md`, 2026-12-08).
- PDFium 161.0.8216.0 (the binary in `pypdfium2` 5.16.0; its source was not
  read), 2026-12-24, on regions that refine the page (type 42), written by
  the test encoder on random pages and wrapped in a PDF: templates 0 and 1,
  TPGRON on and off, moved AT pixels, both default pixel values.
  - Region widths that are multiples of 32 on a page 64 wide: 2,400 of 2,400
    pages are the same, 1,136 of them with a region that reaches past the
    page.
  - Any width on a page 30 wide: 301 of 1,200 differ, while the same pages
    without the refinement are all the same. With the region inside the page,
    all 175 that differ use template 1 or template 0 with its nominal AT
    pixels. This decoder, changed to read the pixels from the reference's
    right edge to the next multiple of 32 from the page or its default value,
    gives PDFium's picture for 122 of those 175, and for 30 of the 126 with a
    region past the page. So PDFium seems to read padding bits there, where
    6.3.5.2 gives 0; the other 53 and 96 were not reproduced.
- Refinement inside a text region or a symbol dictionary goes through
  `refinement::decode_refinement` (`grep -rn decode_refinement src
  --include=*.rs` outside `src/tests/` shows the callers), which borrows
  the reference bitmap, so it does not copy the symbol it refines.
  `decode_refinement_region`, the public entry, keeps its signature and
  owns the reference in `RefinementRegionParams`.
- The test encoder in `src/tests/refinement.rs` gathers each template from
  strings drawn after Figures 12 to 16 and encodes with `MqEncoder`;
  `decodes_what_the_test_encoder_wrote` round-trips 800 random regions with
  moved AT pixels, offsets up to `i32::MIN` and `i32::MAX`, and TPGRON on
  and off.

## A region of no width

- When its rows are read and when not: `bounded-work.md`, *Loops that do not
  run*.

## Speed

- A refinement of the `F01_200_TT10` page (1728x2339) by itself with 20,000
  pixels flipped, encoded with the test encoder, decoded 15 times in a
  release build, three runs alternating with the module before #17
  (2026-12-08, processor about 14 % busy after the runs): median 46.5 to
  70.4 ms against 61.8 to 110.8 ms for the four cases of template and
  TPGRON. The module before #17 decoded template 1 with TPGRON to a wrong
  bitmap, so that case has no time for it.
