# Allocation budget

How the decoder sizes and counts what it allocates from sizes the stream
declares (`src/budget.rs`, `src/image.rs`, issues #1 and #2). What bounds the
time a decode takes is in `bounded-work.md`.

## Sizes

- A bitmap holds at most `u32::MAX` bytes. `get_pixel` and `set_pixel` index
  it with `u32` arithmetic (`y * stride + x / 8`), which stays in range only
  while `stride * height` fits in `u32`. A larger size is
  `Jbig2Error::InvalidData`, with or without a limit.
- It also holds at most `isize::MAX` bytes, because `Vec` panics on a larger
  capacity. This bound only bites on 32-bit targets; it was watched failing
  once on `i686-pc-windows-msvc` with a throwaway probe. CI's `test_32bit`
  job runs the library's tests on `i686-unknown-linux-gnu`.
- The stride is `width / 8` rounded up without adding 7 first, so a width near
  `u32::MAX` has a stride and is not an overflow.
- Symbol dictionary and pattern slots are capped at `isize::MAX` bytes the
  same way (`Budget::charge_slots`). On a 32-bit target 100,000,000 slots of
  24 bytes pass `checked_mul` and still exceed it; without the cap that
  panicked with "capacity overflow". Watched failing on
  `i686-pc-windows-msvc` (2026-12-02); the tests that hold it
  (`symbol_slots_past_isize_max_are_invalid_data`,
  `pattern_slots_past_isize_max_are_invalid_data`) compile only on 32-bit
  targets; CI's `test_32bit` job runs them.

## What the budget counts

- One `Budget` per decoder, made with it (`Decoder::new_with_limit`,
  `new_embedded_with_limit`) and kept for its whole life, across pages. It is
  shared by the globals stream and the page stream: `Decoder::set_globals`
  moves it to the globals decoder and back, on the error path too, and
  leaves a zero budget in the decoder meanwhile. A panic inside the globals
  parse skips the move back; with `Budget::default()` (no limit) as the
  placeholder, a caller that caught the panic went on decoding unlimited
  (measured in #2's review: remaining `None` after the panic, the limit kept
  when the budget was still copied). Held by
  `panicking_globals_leave_the_streaming_decoder_limited` and
  `failed_globals_leave_the_streaming_decoder_limited`; the first panics
  through the test-only `PANIC_ON_DISPATCH` hook in `decoder.rs`, because
  any real panic in the parse is a bug whose fix would leave the test no
  way in (#7: it used the short generic region panic). `Budget` is not
  `Copy` or `Clone`, so a copy cannot split it.
- There is no setter: a limit set after `write()` cannot count what was
  already allocated (the maintainer's decision, #2).
- Cached globals are limited once, by `Decoder::parse_globals_with_limit`.
  `set_global_segments` charges nothing to the decoder it sets them on.
- The count is cumulative: bytes freed during the decode (a region bitmap
  after it is composed) are not given back. The limit bounds what one decoder
  can make the allocator hand out, not what is alive at once.
- Counted: the page bitmap, the bytes a page of unknown height's growth adds, every
  generic and text region bitmap, symbol dictionary slots for the new and
  the exported symbols (`n * size_of::<Option<Jbig2Image>>()` each), every
  symbol bitmap a dictionary decodes or copies (direct, refined or
  aggregated symbols, Huffman height class collective bitmaps, exported
  input symbols), the bitmap of each refined symbol instance, the IAID
  context of each arithmetic-coded text region and of each
  refinement/aggregate-coded dictionary (`1 << SBSYMCODELEN` bytes), the
  symbol ID table of each Huffman-coded text region (a byte per symbol and a
  `usize` per symbol with a code), each pattern dictionary's
  collective bitmap, pattern slots and pattern bitmaps, and each halftone
  region's bitmap, HSKIP, two gray-scale bitplanes (the one being decoded
  and the one above it) and its gray-scale values (4 bytes each,
  `halftone-region-decoding.md`). Not counted: the `page_out` clone of a finished
  page, the allocations #1 left out (the referred-to list, segment data),
  the MMR decoder's lists of changing elements, which #14 left out
  (`mmr-decoding.md`), what finds a segment, page or symbol without a walk
  (`bounded-work.md`: for each segment a map entry and its header's length,
  for each page entries in a map and a set, for each referred-to dictionary
  a pair), whose size follows the input's, and the context tables whose size
  the stream does not set: the GB contexts (at most 65,536 bytes, template 0; one set per
  pattern dictionary and per halftone region's bitplanes), the GR
  contexts (at most 8,192 bytes) and the integer decoders' contexts (512
  bytes each), allocated once per region or dictionary
  (`symbol-dictionary-decoding.md`, `text-region-decoding.md`).
- The README, the `decode_with_limit` doc comment and the 0.3.0 CHANGELOG
  entry list these counted items; the README and the CHANGELOG add the
  globals stream, which only the functions that take globals read. The
  `Budget` and `Decoder::new_with_limit` doc comments point at
  `decode_with_limit` instead of listing them. A change to the list changes
  those three and this note.

## IAID context

#1 left the IAID context out on the ground that SBSYMCODELEN is capped at 30.
The cap holds, but SBSYMCODELEN comes from the symbol count summed over a text
region's references, and repeated references to one dictionary raise that
sum. An 18,541-byte stream (a dictionary of 2^16 symbols, then a text region
whose referred-to list names it 2^14 times, zero instances) decoded `Ok` under
a 16 MiB limit with one 1,073,741,824-byte allocation (lens, in a copy,
2026-12-02). With the charge in place the same stream fails with
`LimitExceeded` under 16 MiB and decodes under a limit that includes exactly
2^30 bytes for the context (re-run 2026-12-02). Held by
`iaid_context_of_a_text_region_counts_against_the_limit`.

## Names

The maintainer's decision (#2): a budget-taking item is named `try_*` where it
is the fallible twin of an infallible function (`Jbig2Image::try_new`,
`try_resize`, `SymbolDict::try_new`, `PatternDict::try_from_collective`), and
`*_with_budget` where it is the budget-taking twin of one that already returns
`Result` (`Page::parse_info_with_budget`, `add_result_with_budget`). A public
entry point that takes a `usize` says `limit` (`decode_with_limit`,
`Decoder::new_with_limit`, `parse_globals_with_limit`).

## Striped growth

A page of unknown height grows each time a region modifies a row below its
current rows, and once more at its end of page, or at `Decoder::finish`, to
one past its last end row (`page-composition.md`).
`Jbig2Image::try_resize` charges the bytes the growth adds (`new_len - len`)
and leaves the reservation to `Vec::resize`, whose amortized growth keeps the
copies linear in the page size. The limit therefore counts bitmap bytes, and
the page's `Vec` capacity can reach about twice what was charged.

Charging a doubled capacity instead makes a decode that fits the limit fail
once a later region needs the bytes the doubling took (measured: exact need
9 bytes, failed up to a limit of 11), and falling back to exact growth when
the doubling does not fit makes the limited path quadratic (measured: a
3,441-byte stream with 100 one-row regions on a 65,536-pixel-wide page took
0.29 s without a limit and 17.9 s with one, release build). The amortized
growth is held by `resize_growth_row_by_row_reallocates_rarely_under_an_exact_limit`.

## Referred symbol dictionaries

Text regions and symbol dictionaries borrow the dictionaries they refer to
instead of cloning them. A segment may name the same dictionary many times
(the long form of the referred-to count holds 29 bits), so a clone per
reference let a 332-byte stream reach an 804 MB peak under a 16 MiB limit.
The symbol counts summed over those references are checked, since repeated
references can push the sum past `u32::MAX`.
