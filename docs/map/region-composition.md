# Region composition

How a decoded region, glyph or halftone pattern is drawn onto the page or
region bitmap it belongs to (`Jbig2Image::compose` in `src/image.rs`, its
callers in `src/page.rs`, `src/text.rs` and `src/halftone.rs`; issue #6).

## Offsets and clipping

- `compose` takes its offsets as `i64` and works out the overlap with the
  destination in `i64`, so no offset a caller can pass overflows or panics.
  A source entirely outside the destination leaves it unchanged and returns
  `Ok`.
- Callers pass their coordinates without narrowing: a region's `x` and `y`
  (`u32`, from the region segment information) widened with `i64::from`, a
  halftone grid position as the `i64` it is computed in, a text glyph's
  placement computed in `i128` and clamped to `i64`
  (`text-region-decoding.md`). `Page::contents_of`, which copies the area of
  the page a refinement region refines (`refinement-region-decoding.md`),
  composes the page onto the copy at the region's `x` and `y` negated.
- A region outside the page, `x` or `y` above `i32::MAX` included, is clipped
  away, not an error. This is the maintainer's decision (#6), made against two
  alternatives: an `InvalidData` error, and reading T.88 first.
- jbig2dec, read on its master branch on 2026-12-02, does both:
  `jbig2_image_compose` takes `int64_t` offsets and returns 0 when the source
  is entirely outside the destination, while `jbig2_page_add_result`
  (`jbig2_page.c`) returns a fatal "unsupported image coordinates" error when
  `x` or `y` is above `INT32_MAX`.
- T.88 (read on 2026-12-08) does not say what happens to the part of a
  region outside the page. 7.4.1.3 and 7.4.1.4 give a region's location
  relative to the page bitmap, 8.2 step 2 makes the page buffer the page's
  size, and 8.2 step 5 a) combines the region's bitmap with that buffer; no
  clause forbids a region reaching outside it or says how such a part is
  drawn. T.88's clipping wording is inside two region decoding procedures
  only: a symbol instance outside a text region's bitmap (6.4.5) and a
  pattern outside a halftone region's bitmap (6.6.5.2) are ignored. Clipping
  at the page keeps the result inside the buffer 8.2 defines, and is the
  maintainer's decision (#6) above.

## Combining bytes

- `compose` combines whole bytes of the destination row with the source row
  shifted to the same alignment; the first and the last byte of the overlap
  are combined under a mask, so pixels outside the overlap and the padding
  bits at the end of a row keep their values (#24).
- `compose_combines_each_pixel_of_the_overlap_and_no_other_bit` compares it
  with a pixel-by-pixel combination over 20,000 random cases for each operator,
  sizes, offsets and clipping included.
- `compose_within` is the same with the allowance of the segment that draws
  (`bounded-work.md`, *The allowance of a segment*).

## A page of unknown height

- A page whose height is `0xFFFFFFFF` grows to hold the rows a region
  modifies before the region is composed (`Page::add_result_with_budget`), so
  a region below its current rows is not clipped there. The decoder first
  refuses, as `InvalidData`, a region that reaches more than the maximum
  stripe size below the last end row; the rules and the measurement are in
  `page-composition.md`.
