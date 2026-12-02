# Allocation budget

How the decoder sizes and counts what it allocates from sizes the stream
declares (`src/budget.rs`, `src/image.rs`, issue #1).

## Sizes

- A bitmap holds at most `u32::MAX` bytes. `get_pixel` and `set_pixel` index
  it with `u32` arithmetic (`y * stride + x / 8`), which stays in range only
  while `stride * height` fits in `u32`. A larger size is
  `Jbig2Error::InvalidData`, with or without a limit.
- It also holds at most `isize::MAX` bytes, because `Vec` panics on a larger
  capacity. This bound only bites on 32-bit targets; it was watched failing
  once on `i686-pc-windows-msvc` with a throwaway probe, and no CI job runs
  tests on a 32-bit target.
- The stride is `width / 8` rounded up without adding 7 first, so a width near
  `u32::MAX` has a stride and is not an overflow.

## What the budget counts

- One `Budget` per decode, shared by the globals stream and the page stream
  (`Decoder::set_globals` hands it to the globals decoder and takes it back).
- The count is cumulative: bytes freed during the decode (a region bitmap
  after it is composed) are not given back. The limit bounds what one decode
  can make the allocator hand out, not what is alive at once.
- Counted: the page bitmap, the bytes a striped page's growth adds, every
  generic and text region bitmap, symbol dictionary slots
  (`n * size_of::<Option<Jbig2Image>>()`), and, at module level, pattern slots
  and pattern bitmaps. Not counted: the
  `page_out` clone of a finished page, and the allocations the issue left out
  (IAID contexts, the referred-to list, segment data, the MMR line buffer).

## Striped growth

A striped page grows each time a region lands below its current height.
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
