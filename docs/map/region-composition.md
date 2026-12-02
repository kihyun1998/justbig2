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
  placement (`i32`) widened.
- A region outside the page, `x` or `y` above `i32::MAX` included, is clipped
  away, not an error. This is the maintainer's decision (#6), made against two
  alternatives: an `InvalidData` error, and reading T.88 first.
- jbig2dec, read on its master branch on 2026-12-02, does both:
  `jbig2_image_compose` takes `int64_t` offsets and returns 0 when the source
  is entirely outside the destination, while `jbig2_page_add_result`
  (`jbig2_page.c`) returns a fatal "unsupported image coordinates" error when
  `x` or `y` is above `INT32_MAX`.
- T.88 has not been read on this point: in #6's run the ITU site refused the
  automated PDF download. Whether it says anything on out-of-page regions is
  open.

## A striped page of unknown height

- A striped page whose height is `0xFFFFFFFF` grows to `y` plus the region's
  height before the region is composed (`Page::add_result_with_budget`), so a
  region far down is not clipped there: it grows the page, or fails. Measured
  in #6's check with a region at `y = 0x8000_0000` under a 1 MiB limit: page
  width 16 gives `InvalidData("image size overflows u32")`, page width 8
  gives `LimitExceeded`. Without a limit, a page of width 8 or less would
  allocate about 2 GiB; that case was not run.

## Toolchain

- `Cargo.toml` declares `rust-version = "1.56.0"`, so `compose` reads its two
  overlaps with a `match`, not `let ... else`, which Rust 1.56 rejects as
  unstable. Measured with Rust 1.56 on a dependency-free copy in #6's check:
  the `let ... else` form added two such errors to the one `src/decoder.rs`
  already has.
