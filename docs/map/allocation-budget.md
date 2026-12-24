# Allocation budget

How the decoder sizes and counts what it allocates from sizes the stream
declares, and from the input itself (`src/budget.rs`, `src/image.rs`,
`src/store.rs`, issues #1, #2, #8 and #27). What bounds the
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
  `set_global_segments` charges nothing to the decoder it sets them on
  (*What stays uncounted*).
- The count is cumulative: bytes freed during the decode (a region bitmap
  after it is composed) are not given back. The limit bounds what one decoder
  can make the allocator hand out, not what is alive at once.
- Counted: the page bitmap, the bytes a page of unknown height's growth adds, every
  generic, text and refinement region bitmap, the copy of the page area each
  refinement region refines (`refinement-region-decoding.md`), symbol
  dictionary slots for the new and the exported symbols (`n * size_of::<Option<Jbig2Image>>()` each), every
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
  `halftone-region-decoding.md`), and the lists of *Lists built from the
  input*. What is left out is in *What stays uncounted*.
- The README and the `decode_with_limit` doc comment list the counted items
  and the uncounted ones; the README adds the globals stream, which only the
  functions that take globals read. The `Budget` and
  `Decoder::new_with_limit` doc comments point at `decode_with_limit` instead
  of listing them. A change to the list changes those two and this note.

## Lists built from the input

The maintainer's decision (#27, 2026-12-22), after justjp2#17: a list whose
length the input bounds is still counted, since it can take many bytes for each
byte of input.

- Counted: the segments, their header lengths and their index; the pages, their
  index and the heap of complete ones (`bounded-work.md`); each segment's
  referred-to numbers; the `SymbolTable` of the dictionaries a segment refers
  to, with room for one entry per number; the MMR decoder's two lists
  (`mmr-decoding.md`); and the `Vec<Page>` the `decode*` functions return,
  which #27 found on the way.
- A list whose length is known is charged and allocated at that length
  (`Budget::list_of`). One that grows doubles its room, from 4 items, and
  is charged the whole new room each time (`Budget::make_room`), because the
  old and the new buffer exist together while a reallocation moves it, and the
  count is cumulative. The rooms 4, 8, 16, … add up to less than twice the last
  one, and the last is at most twice the length, or 4, so the charge stays
  below 4 times what the list holds, or is the first room.
- The heap's room follows the page list's and is charged when a page begins,
  not when it completes, so `Decoder::finish` does not fail for it.
- `page_out` hands out the bitmap instead of a copy: it returns an `Option`
  and could not report a charge that fails.
- `tests/allocation_limit.rs` finds the smallest limit a stream decodes under,
  which is what is charged, and compares it with what a counting allocator
  sees. Each list left uncharged, one at a time in a copy, turned a test red
  (2026-12-23).

Measured with a counting allocator (2026-12-23, release build, 64-bit Windows;
before is 526f8a9), by writing to a `Decoder` and taking its pages. The
`decode*` functions are also charged for the `Vec<Page>` they return: 2,621,480
bytes more for the 65,537 pages. Outside is the peak less what is charged, for
each byte of input; it is below zero where a list that grew was charged more
than once:

| Stream | Input bytes | Outside before | Outside after | Charged after |
|---|---|---|---|---|
| 65,537 empty segments | 720,907 | 36.8 | −18.6 | 39,845,280 |
| 65,537 pages of 1 × 1 | 2,162,721 | 20.0 | −14.7 | 75,561,857 |
| text region, 65,537 references to one dictionary | 73,830 | 33.0 | 1.0 | 1,311,909 |
| 65,537 references alone | 73,774 | 4.6 | 1.0 | 263,308 |
| MMR region of 65,538 × 2, a change at every pixel | 57,405 | 24.9 | −11.7 | 2,114,659 |
| one segment of 1,049,576 bytes, writes of 4,096 | 1,049,587 | 3.0 | 3.0 | 608 |

- A page of 16384 × 16384 from 30 bytes: 33,554,432 bytes charged and a peak of
  67,110,337 before, 33,555,584 and 33,555,633 after.
- Ordinary pages: `F01_200_TT9` is charged 1,015,664 bytes instead of 1,010,448
  (0.5 % more), `F01_200_TT10` 1,011,600 (0.1 %) and Annex H.1's three small
  pages 15,253 instead of 4,853. Every `.jb2` file of the T.88 conformance data
  gave the same pixels or the same error as before.

## What stays uncounted

- **The input.** `Unread` holds the bytes written and not yet read, in a buffer
  that doubles, and each segment keeps one exact copy of its data. Together they
  take at most about 3 bytes for each byte of input: the buffer's old and new
  room while it moves, or its room and the copy. Charging the buffer would make
  the size of each `write` decide whether a stream decodes: a segment of 1 MiB
  was charged 1,050,273 bytes in one write and 4,190,864 in writes of 4,096
  (measured in #27's review). Held by
  `the_input_is_held_in_at_most_three_bytes_for_each_of_its_bytes` and
  `the_size_of_each_write_does_not_change_what_is_charged`.
- **A growing page of unknown height** (*Striped growth*).
- **The arithmetic decoder's contexts**, whose size the stream does not set and
  which are freed after each region or dictionary: the GB contexts (at most
  65,536 bytes, template 0; one set per pattern dictionary and per halftone
  region's bitplanes), the GR contexts (at most 8,192 bytes) and the integer
  decoders' contexts (512 bytes each)
  (`symbol-dictionary-decoding.md`, `text-region-decoding.md`). The standard
  Huffman tables are of fixed size too (`huffman-decoding.md`).
- **Segments given to `set_global_segments`** (#2). The `Vec` is kept as it is
  given; its index and header lengths take 32 bytes a segment on a 64-bit
  target, where rebuilding the list took 538 (4,097 segments, 2,203,920 bytes
  allocated).

So under a limit of L bytes, n bytes of input hold at most about 3 L + 3 n
bytes at once: L charged, up to 2 L more while a page of unknown height moves,
and the input.

justjp2's rule (justjp2#17) also counts every copy of input bytes that grows,
at its whole new size. justbig2 does not take that part. Its buffer is filled
by the caller's writes, so that count would depend on how the caller splits
the input; and counting the page's whole room was measured and rejected in #2
(*Striped growth*), and took a page of 1728 × 2339 in stripes of 128 rows from
1,010,467 to 2,265,808 bytes in #27's review.

## Cached globals

`set_global_segments` takes the cache by value, so one parse used for many
decoders was cloned for each, symbol bitmaps included, and no limit counted
the clones. `Decoder::take_global_segments` moves the segments back out, so a
caller hands one cache from decoder to decoder (the maintainer's decision, #8,
2026-12-24).

- It can move them because decoding only reads the global segments, so a failed
  decode leaves them whole too. Held by
  `global_segments_taken_back_after_a_failed_decode_still_decode`; that nothing
  is allocated is held by `global_segments_are_taken_back_without_a_copy`.
- Accepted with it: decoders that run at the same time need a cache each, and a
  caller that returns an error with `?` before taking the cache back loses it.
- A shared `Globals` type over `Arc` was offered and not chosen. Taking it
  through `impl Into` breaks calls whose argument type is inferred
  (`collect()`, `.into()`, `Default::default()`: E0283), and `alloc::sync` is
  missing on a target without pointer atomics: the crate compiled for
  `thumbv6m-none-eabi` before, and not with it (options review of #8, rustc
  1.91.1). CI builds `thumbv7em` only, so it would not have shown that.

Measured in #8 before the change, with a prototype of the same move
(2026-12-24; three runs on a busy machine, dropping the decoder included):
159 pages decoded to the same pictures as with a clone, in 13.3 to 15.4 % less
time, and the cache still gave the right page after each of 468 failed decodes.
A clone allocated 208 KB on average. The dictionaries were real ones, moved
from the pages of 7 scanned books to globals, one page for each set, so how
much a document saves whose pages share one large dictionary was not measured.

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
copies linear in the page size. The limit therefore counts bitmap bytes. The
page's `Vec` capacity can reach about twice what was charged, and at the moment
it moves, the old and the new buffer together about three times: a page of 4,097
rows of 8,192 bytes, whose last row a second region added, was charged
33,563,778 bytes and reached 100,664,647 (2026-12-23). Held by
`a_page_of_unknown_height_holds_at_most_three_times_its_bitmap_while_it_grows`.

A page is handed out without the room it did not fill: `page_out` no longer
copies the bitmap to its exact size, so without `shrink_to_fit` a caller kept
884,736 bytes for a page of 505,224 (1728 × 2339 in stripes of 128 rows, #27's
review). Shrinking did not raise the peak of the three pages measured. Held by
`a_grown_page_is_handed_out_without_its_room_to_grow`.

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
