# Page composition and the decoder's state flow

How the decoder reads the segments of a stream in the order its organisation
sets, hands each to the page it belongs to, and builds that page's buffer
(`src/page.rs`; `process`, `dispatch_segment` and the page functions of
`src/decoder.rs`; issue #18). Written from ITU-T T.88 (08/2018) 7.2.6,
7.3.2, 7.4.8 to 7.4.11, 8.2 and Annex D alone (#12), except *The end of the
input*, which also rests on ISO 32000-1:2008 7.4.7 (#28).

The decoder refuses, as `InvalidData`, only what a T.88 clause forbids, and
each refusal below names its clause. The one exception here is input that ends
inside a segment while a page is open, which the maintainer decided (#28). The
exceptions outside this note are the limits of `symbol-dictionary-decoding.md`
and the drawing allowance of `bounded-work.md`, which has an error of its own,
`ExcessiveWork` (#24). A requirement T.88 states that the decoder does not
check is under *Not checked*, with its clause. Where T.88
says nothing, the choice and its reason are written where it applies. This
rule is the maintainer's (#18).

## Organisations (Annex D)

- Sequential (D.1): each segment header is followed by its data.
- Random-access (D.2): segment headers up to and including the end of file
  segment's, then the data of each segment in the same order. D.2 makes the
  end of file segment the last one, as the only way to find the last header.
- Embedded (D.3, `Decoder::new_embedded`): each segment is its header followed
  by its data, read as D.1. D.3 also says "there is no defined storage order
  for these segments": the embedding format may store them in any order and
  separate them by other data. The decoder takes the order the bytes arrive in
  as the segment order, and every ordering rule below (first, last, before,
  after) is read in that order. This is a choice: a stream API that decodes as
  bytes arrive cannot reorder segments it has not yet seen, and putting the
  segments of an embedded stream in order is left to the embedding format's
  reader, which is the one that knows where they are stored.
- After the end of file segment (7.4.11: it must be the last) nothing is read,
  and bytes written after it are dropped, not kept in the buffer.
- An end of file segment while a page has not had its end of page segment is
  `InvalidData`: 7.4.9 makes end of page the last segment of every page, and
  7.4.11 makes end of file the last segment of all.
- `write` cannot tell the end of the input from data still to come, so a page
  without an end of page segment is given only once the caller says the input
  has ended (*The end of the input*).
- A segment data length of `0xFFFFFFFF` (7.2.7) is read to the end sequence
  and row count of an immediate generic region, in either organisation and
  whatever the split across `write` calls, and is `InvalidData` on any other
  segment type (`generic-region-decoding.md`, *Unknown data length*).

## The end of the input

ISO 32000-1:2008 7.4.7 says of JBIG2 data in a PDF: "The JBIG2 file header,
end-of-page segments, and end-of-file segment shall not be used in PDF." Such
a stream never completes its page by T.88 7.4.9, so `Decoder::finish` lets the
caller say that the input has ended (#28). The choices below are the
maintainer's (#28), unless marked.

- `finish` completes every open page with the checks and the budget of an end
  of page segment (`end_page`). A page of unknown height therefore needs an
  end of stripe segment, whose end row gives its height, and no region after it.
- It is a method of its own, not part of `page`, which may be called between
  writes, when the end of the input is not known.
- With a page open, input that ends inside a segment whose header has been
  read is `InvalidData`, whichever page that segment belongs to. That includes
  an unknown data length whose end sequence and row count never came.
- Bytes too few to make a segment header are ignored: a newline, or the
  two-byte ending marker D.3 suggests (0xFF 0xAB; ISO 32000-1 7.4.7 forbids it
  in a PDF). A header cut short cannot be told from such bytes, so it is
  ignored too.
- With no page open, input cut short is no error, so that a stream that
  decoded before `finish` existed still does, such as a complete page followed
  by a second one cut inside its page information.
- After a successful `finish` the decoder is where an end of file segment
  leaves it: what is written later is dropped, and a second `finish` does
  nothing. This is a judgement (#28's worker).
- The `decode_embedded*` functions call `finish`. `decode` and
  `decode_with_limit` do not: 7.4.9 requires the end of page in a file. A file
  that stops with a page open and no end of file segment still gives `Ok` and
  no page for it; with an end of file segment it is `InvalidData`
  (*Organisations*), from `write` and so from `finish` too. `finish` therefore
  gives the page of a sequential file that stops early, but of no whole
  random-access file, where D.2 requires the end of file segment.

## After an error

Once `write` or `finish` has failed, every later call to either returns that
same error and reads nothing; the bytes buffered at the error are dropped. A
page completed before the error can still be taken with `page_out` or `page`,
since it was decoded whole before the failing segment. T.88 says nothing on a
decoder after an error; this is the maintainer's choice (#18), so that no data
after a failure is decoded or dropped behind an `Ok`. A failed `set_globals` is not
kept: it decodes the globals in a decoder of its own, the stream's decoder has
read nothing yet, and the caller already has the error.

## Which page a segment belongs to

- Each segment goes to the page its page association names (7.2.6). Several
  pages may be open at once: T.88 does not forbid one page's segments between
  another's page information and end of page, and 8.1 lets a decoder work on
  several pages at once.
- A page is open from its page information segment (7.4.8: the first segment
  of a page) to its end of page segment (7.4.9: the last, exactly one).
  `InvalidData`:
  - a region, end of page or end of stripe segment for a page that is not
    open: before its page information (7.4.8), after its end of page (7.4.9),
    or never begun;
  - a page information segment for a page after its end of page (7.4.9);
  - a page information, region, end of page or end of stripe segment with
    page association 0 (7.3.2).
- A second page information segment for a page that is open is ignored: the
  page keeps its first. T.88 neither forbids it nor says what it means (7.4.8
  only makes page information the first segment of a page); ignoring it keeps
  the regions already drawn, which a new buffer would discard.
- A dictionary, table or other segment whose page is not open is decoded
  anyway, not rejected (see *Not checked*).

## The page buffer (8.2)

- A page of known height gets a buffer of its size, filled with the default
  pixel value (7.4.8.5 bit 2), and keeps that size; a region is clipped to it
  (`region-composition.md`).
- A page of unknown height (7.4.8.2: `0xFFFFFFFF`) that is not striped is
  `InvalidData`: 7.4.8.6 requires such a page to be striped, and 8.2 step 2
  says its buffer cannot otherwise be made.
- A page of unknown height starts with no rows, grows to hold every row a
  region modifies, and at its end of page takes the height one past its last
  end row, which 7.4.9 makes the page's last row. Rows it grows by, at a
  region or at the end of page, take the default pixel value (8.2 step 3).
  8.2 step 2 lets a decoder grow the buffer by stripes or keep one stripe at a
  time, as long as the result is the same; growing to what is drawn allocates
  only rows a region reaches or an end row declares. This is a judgement
  (#18's worker), not a derivation.
- `Page::try_complete` on a page of unknown height with no end row
  (`Page::end_row` is `None`) is `InvalidData` (7.4.9: such a page has at
  least one end of stripe segment), and so is one with a row drawn below its
  end row (7.4.10: no segment before an end of stripe modifies a row below
  it). Either way the page is left as it was, never cut. `Page::complete`
  panics in those cases.
- A page that might contain coloured segments (7.4.8.5 bit 7) is
  `UnsupportedFeature`: its background is transparent whatever bit 2 says, and
  a bilevel page has no transparent pixel.

## Stripes (7.4.8.6, 7.4.9, 7.4.10)

Each of these is `InvalidData`:

- an end of stripe segment on a page that is not striped (7.4.8.6: only a
  striped page may have them), or whose data is not one four-byte value
  (7.4.10: "consists of one four-byte value");
- an end row on or above the previous one (7.4.10);
- a stripe larger than the maximum stripe size: an end row more than that
  size below the previous end row, or, for the first, below row 0 (7.4.8.6);
- an end row outside a page of known height (7.4.10: the Y coordinate of a row
  of the page);
- a region before an end of stripe that modifies a row below its end row, or
  after one that modifies a row on or above it (7.4.10);
- a page of unknown height with no end of stripe segment, or with a region
  segment between its last end of stripe and its end of page (7.4.9, 7.4.10).

Read as follows:

- The rows a region modifies are the rows of its rectangle that lie on the
  page. A region right of the page, or below a page of known height, modifies
  none, since 7.4.10 speaks of modifying the page bitmap. 7.4.9 forbids any
  region segment to *occur* after the last end of stripe, so there every
  region segment is refused, the ones that modify nothing included.
- The first stripe may end at the maximum stripe size itself: 7.4.8.6 measures
  the first stripe from row 0, which allows one row more than the initial
  buffer of 8.2 step 2 ("height initially equal to this maximum stripe
  height") holds. The decoder follows 7.4.8.6, the clause that states the
  limit; 8.2 only describes a buffer strategy.
- On a page of unknown height, a region that modifies a row more than the
  maximum stripe size below the last end row (or below row 0 before the
  first) is refused before the page grows. Such a region breaks 7.4.10 or
  7.4.9 whatever follows it, so for a stream that reaches its end of page
  refusing it at once changes no result and keeps the page from growing for
  it. For a stream cut before its end of page, `write` is `InvalidData` for
  such a region, where a region within the stripe is an error only at
  `finish`, which finds no end of stripe after it. A region at
  `y = 0x8000_0000` on a page of unknown height is this `InvalidData`
  (measured 2026-12-08, page widths 8 and 16, 1 MiB limit).

## Region combination operator

An external combination operator above 4 is `InvalidData`: 7.4.1.5 defines
0 to 4. It is checked before the region is decoded. A refinement region that
refines the page must have REPLACE (7.4.7.5 step 1); another is `InvalidData`.

## Segments the decoder does not decode

Which of them are errors is the maintainer's decision (#22, 2026-12-09):
unsupported data is never blank output returned as `Ok`.

- `UnsupportedFeature`: the intermediate regions (types 4, 20, 36 and 40),
  which need an auxiliary buffer (8.2 step 5), and an immediate refinement
  region (42 and 43) that refers to a segment, whose reference is that
  segment's auxiliary buffer (7.4.7.4). One that refers to no segment is
  decoded (`refinement-region-decoding.md`, *A region that refines the
  page*). Whether the
  region's page is open is checked first, so one outside its page is
  `InvalidData` like any other region.
- `UnsupportedFeature` too: a color palette (54, 7.4.16). It is not a region, so
  no page has to be open, and one in shared globals is refused the same way.
- `InvalidData`: every type 7.3 does not list. They "are reserved and must not
  be used".
- Read past, with `Ok`: a code table (53), which matters only through a
  segment that selects it, and that segment is refused
  (`text-region-decoding.md`, `symbol-dictionary-decoding.md`), while refusing
  the table itself would refuse shared globals that hold one no segment
  selects; and a profile (52), which holds no page data (7.4.12).
- Where a stream holds an invalid and an unsupported segment, the one met
  first decides the error.

## Extension segments (7.4.14)

- An extension segment whose data is shorter than the four-byte extension
  type field 7.4.14 begins it with is `InvalidData`, and so is one whose
  Necessary bit is 1 and Reserved bit (bit 29) 0: 7.4.14 says the Reserved
  bit must then be 1.
- One whose Necessary bit (bit 31 of the extension type) and Reserved bit
  are 1 is `UnsupportedFeature`: 7.4.14 says a decoder that does not know how to parse
  that extension type cannot decode the file to the intended page images, and
  the decoder parses no extension type. The two types 7.4.15 defines, the
  single-byte and multi-byte coded comments, have the bit 0.
- Any other extension segment is read past.

## Not checked

T.88 states these as requirements on the stream. The decoder does not check
them, since none changes a decoded page; which ones are left unchecked is a
judgement of #18's worker:

- the page association of a segment that does not act on a page: a
  dictionary or table before its page's page information (7.4.8: the first
  segment associated with a page is its page information), or after its end
  of page (7.4.9: the last is its end of page);
- the first page numbered 1 (7.2.6: "The first page must be numbered 1");
- an end of file segment associated with a page (7.3.2);
- references from page information, end of page, end of stripe and end of
  file segments (7.3.1), and a nonzero data length for end of page or end of
  file (7.4.9, 7.4.11);
- page information data longer than the 19 bytes of Figure 55 (7.4.8);
- segment numbers out of increasing order (D.1, D.2) and a number of pages
  in the file header other than the pages in the file (D.4.3);
- page segment flags bits 0, 1, 5 and 6 (7.4.8.5), which 8.2 offers to the
  decoder for optimisation (a refinement region is decoded on a page whose
  bit 1 says it has none), and region segment flags bits 4 to 7 (7.4.1.5);
- region segment flags bit 3 (COLEXTFLAG, 7.4.1.5), which marks a coloured
  region. A page that might contain coloured segments is already
  `UnsupportedFeature` (*The page buffer*), so only a stream that contradicts
  its page information reaches it, and that region is decoded as bilevel.

## Values past `i32`

Values the integer decoders read are `arithmetic-decoding.md`'s ("Integers past
`i32`"). Here, region rows are worked out in `u64`, so no region overflows
them (#18). A page of unknown height
reaches rows past `i32::MAX` only through end rows past it; with at most
32,767 rows a stripe, that takes more than 65,536 end of stripe segments, and
the page then holds at least 2^31 rows: for a page wider than 8 pixels that
passes the `u32::MAX`-byte bitmap bound (`allocation-budget.md`) and is
`InvalidData`, and a limit, where one is set, may stop it sooner.
