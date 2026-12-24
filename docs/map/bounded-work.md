# Bounded work

What bounds the time a decode takes by the bytes it reads and the bitmaps it
allocates (`src/work.rs`, and the loops named below; issue #24). The bound is
not small: at a 16 MiB limit about 100 bytes can still take more than a minute
(*What stays*). The allocation limit counts bytes allocated
(`allocation-budget.md`), and the paths here took their time without allocating
much. The rule is the maintainer's decision (#24, 2026-12-22):
loops that do work nobody asked for do not run, and excessive drawing is
refused.

## Loops that do not run

- **Empty bitmaps and grids.** A bitmap of width 0 has no pixels in any row,
  so the generic and refinement decoders return before their row loop, after
  their checks (the AT pixels, the size of the context slice). With TPGDON or
  TPGRON 1 each row still holds an SLTP decision, and the public
  `decode_generic_region` and `decode_refinement_region` hand the arithmetic
  decoder back to their caller, so there the rows are read. In a
  generic or refinement region segment nothing follows the bitmap, so the
  decoder clears TPGDON or TPGRON for width 0. A halftone grid of HGW 0 has no
  positions, whatever HGH is (`grid_indices`). An MMR bitmap of width 0 needs
  no such case: each row takes at least one bit, and the rows end with the data.
- **Finding a segment, a page or a symbol.** `Segments` and `Pages` in
  `src/store.rs` keep an index by number (*The index by number*). `Pages` also
  keeps the position of the first open page, which only moves forward since a
  page never opens again, and a heap of the complete ones. `SymbolTable` in
  `src/symbol_dict.rs` finds a symbol of several dictionaries by binary search
  over the running sums of their sizes. What is found is what the walks found: of two segments
  with one number the first, the stream's before the globals', and pages are
  handed out in the order they began.
- **Reading many segments from one write.** `Unread` in `src/store.rs` moves
  a read position over the buffer and drops the bytes already read once, at
  the next `write`, instead of after each segment.
- **Composition** works on bytes (`region-composition.md`).
- **Export runs** are limited by the number of symbols to export
  (`symbol-dictionary-decoding.md`).

## The index by number

`ByNumber` in `src/store.rs` is a binary tree held in one `Vec`. Node n is item
n of the list it indexes, and holds that item's number and the next node for a 0
and for a 1 bit; 0 means there is none, since the root is nobody's next. A look-up
compares the node's number, and otherwise follows the number's next bit, the
lowest first.

- **Bounded whatever the order.** Each step uses up one of the number's 32 bits,
  so a look-up or an insertion visits at most 33 nodes, and nothing already in
  the tree moves. T.88 does not promise that numbers ascend in the embedded
  organisation, so a sorted list that is only appended to is not safe, and one
  that is inserted into moves its tail. A hash table has no such bound without a
  random seed, which `no_std` does not give. Starting from the lowest bit keeps
  consecutive numbers, the usual case, about log2 n deep.
- **Its size is known.** The nodes are one `Vec`, charged at its room
  (`allocation-budget.md`): 24 bytes a node on a 64-bit target. A `BTreeMap`
  does not say what it allocates.
- A second item with the same number gets a node that nothing leads to, so the
  first is the one found.
- Held by
  `the_first_segment_with_a_number_is_found_whatever_order_the_numbers_come_in`.

## The allowance of a segment

- For each byte of the segment and of the bitmap it draws on, a text region or
  symbol dictionary segment may draw 64 bytes and place 8 symbol instances, and
  a halftone region segment may draw 64 bytes. The segment's bytes are its
  header and its data. The two are counted separately. Passing either is
  `Jbig2Error::ExcessiveWork`, with or without a caller's limit.
- Bytes drawn are the bytes of the destination that the clipped bitmap
  touches, counted before they are drawn. An instance counts as one whatever
  its size, so instances that draw nothing are bounded too.
- The symbols of one dictionary segment share one allowance: the aggregate
  symbols (REFAGGNINST above 1) draw through the text region procedure, and
  each adds its own bitmap's bytes to the dictionary's allowance as it is
  drawn on. Bitmaps not drawn yet do not count, so the order of the
  symbols can decide: of two dictionaries of 71 bytes made for #24's review,
  with the same symbols and 25,002 instances, the one with the small symbol
  first was refused and the one with the large symbol first was decoded (at 64
  instances a byte).
- **Why 64 for bytes drawn.** A set of symbols that do not overlap touches at
  most 8 bytes for each byte of the bitmap, one for each pixel, so 64 always
  admits a bitmap drawn over 8 times.
- **Why 8 for instances.** Instances that do not overlap and have at least one
  pixel take a pixel each, and a byte of a bitmap holds 8, so 8 always admits
  them.
- **Why the two differ.** An instance costs time whatever it draws, the more so
  where it is refined, and the arithmetic decoder supplies instances after its
  data ends. The factor was first 64 for both; at a 16 MiB limit 106 bytes then
  took 134.6 s placing a 1 × 1 symbol on a 15 MiB region (measured in #24's
  review), and the maintainer lowered the instances to 8 (2026-12-22).
- **Why per segment.** With a running total, one page, or the way the globals
  are supplied, would decide whether a later page decodes.
- T.88 permits what this refuses. It is a listed exception to the rule that
  only what a clause forbids is refused (`page-composition.md`).
- Generic and refinement regions, pattern dictionaries and the cut of a Huffman
  height class's collective bitmap have no allowance: they write each pixel of
  their bitmap once. Drawing a region on its page has none either: it happens once a
  segment and touches at most two bytes for each byte of the region's bitmap.
- The public `decode_text_region` and `decode_halftone_region` have none: the
  allowance is defined by the segment, and they are given no segment. Their
  doc comments say so.
- The counts are `u64` and saturate when they are extended, so they do not
  overflow on a 32-bit target.

## What stays

- The time grows with the bitmaps a stream may allocate, so with the caller's
  limit, and a decode without a limit has no practical bound. This is part of
  the decision (#24).
- The worst case known, at a 16 MiB limit: a text region that places instances
  until its allowance ends, the arithmetic decoder going on after the data.
  Release build, three runs each on the machine below, whose other load changed
  during the runs:

  | Stream | Input bytes | Region | Instances placed | Time |
  |---|---|---|---|---|
  | 1 × 1 symbol | 100 | 15 MiB (8192 × 15360) | 125.8 million | 13.0 to 19.8 s |
  | 1 × 1 symbol | 100 | 16,776,192 bytes (8192 × 16383), all the limit admits at this width | 134.2 million | 11.8 to 20.3 s |
  | the same, each instance refined to width 0 | 104 | 15 MiB | 125.8 million | 18.3 to 82.9 s |
  | the same, each instance refined to width 0 | 104 | 16,776,192 bytes | 134.2 million | 17.8 to 54.5 s |

  The first row takes the path of the 134.6 s above, with a stream made again,
  6 bytes shorter.
- Composing a bitmap of a few pixels costs more than in 0.3.1, since the
  overlap, the masks and the allowance are worked out for each bitmap: 48 ns
  against 34 ns for 1 × 1 (the fastest of 15 alternating runs; medians 83 and
  56 ns). From 8 × 12 pixels on it costs less (medians 294 against 1,673 ns;
  24 × 32: 975 against 13,636 ns).

## Not chosen (#24)

- Rewriting the loops only: overlapping drawing and the number of instances
  stay unbounded by the input. The arithmetic decoder goes on supplying bits
  after its data ends (T.88 E.3.4), so the data does not bound the instances.
- A public work limit: its unit and default have no measured ground.
- Refusing items of size zero: it leaves the other paths, and #23 accepts
  refined bitmaps of size zero.
- Leaving it to the caller: a Rust thread cannot be stopped from outside.

## How the tests count

`work::step` counts passes of the loops above, and `steps_of` reads the count,
so the tests in `src/tests/work.rs` compare counts and not time. Outside
`cfg(test)` `step` does nothing.

They allow 16 steps for each byte of input. Bytes charged to the limit are not
added: once the lists are charged (#27) they would loosen the bound enough that
a linear search for a segment passed all 25 tests (measured in #27's review;
with the input alone it fails two, 2026-12-23). The factor is 16 because a binary
search among the 2,048 dictionaries of two of the tests takes 11 steps for a
reference of one byte; it was 8 while charged bytes were added.

## Measured

Release build of the unit tests, 16 MiB limit, one machine under other load, one
run (2026-12-22). The times before are 0.3.1's (47c12a6) from #24:

| Stream | Input bytes | Before | After |
|---|---|---|---|
| symbol of 0 × 2^28 | 68 | 9.1 s | 0.02 ms |
| halftone, HGW 0, HGH 2^32 − 1, HENABLESKIP 1 | 103 | 15.2 s | 0.2 ms |
| refined text instance of 0 × 2^28 | 114 | 10.3 s | 0.14 ms |
| generic region of 0 × 2^28 | 69 | 14.4 s | 0.16 ms |
| 2^25 instances of a 1 × 1 symbol on 8 × 8 | 658 | 1.0 s | 0.9 ms, refused |
| 1,000 instances of a 2048 × 2048 symbol at one place | 147 | 37.8 s | 234 ms, refused |
| halftone, 128 × 128 grid of 255 × 255 patterns at one place | 103 | 25.7 s | 10 ms, refused |
| 100,000 empty segments in one write | 1,100,000 | 20.9 s | 56 ms |
| 50,000 open pages of 1 × 1, one write each | 1,650,000 | 10.7 s, then 12.2 s to take them | 326 ms, then 21 ms |
| 65,536 references to one dictionary, 65,536 instances | 73,876 | 3.7 s | 52 ms |
| 2^26 export runs of length 0 | 5,828 | 2.2 s | 9.4 ms, refused |

### Real documents

- Seven digitised books from archive.org (`bub_gb_GSQ-l05d6m8C`,
  `bub_gb_GTgwICExkP8C`, `bub_gb_GWThMipDnucC`, `bub_gb_GYThBEmKhBEC`,
  `bub_gb_GZoxf1Rp-VkC`, `bub_gb_GZseGvd7LZYC` and `bub_gb_G_cMfQPgrDQC`, their
  PDFs as served on 2026-12-22): 159 pages, 158 text regions and 318 symbol
  dictionaries, all decoded, to the same pixels as with 0.3.1. For each byte
  of the segment and its bitmaps, a segment drew at most 1.20 bytes (median
  0.24 over the 197 that drew any) and placed at most 0.08 instances, where
  the allowance is 64 and 8.
- A PDF of 182 generic regions, which have no allowance, also decoded to the
  same pixels.
- All seven books come from one digitising project, so one encoder's habits
  may be all they show. No real document with a halftone region was found.
- Their pages took 0.34 times as long as with 0.3.1 (the median of five
  alternating pairs of runs, release build). The machine was under other load:
  the seven books took 13.0 to 15.8 s before and 4.9 to 5.5 s after.
