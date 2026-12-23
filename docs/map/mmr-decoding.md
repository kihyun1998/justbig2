# MMR decoding

How `src/mmr.rs` reads MMR-coded data. It was written in #14 from ITU-T T.88
(08/2018) 6.2.6, ITU-T T.6 (11/1988) 2.2 and 2.4, and ITU-T T.4 (07/2003)
4.2.

## The code words

- The code words are those of T.6 Tables 1 to 3. T.4 Tables 2, 3a, 3b and
  4 give the same words. On 2026-12-07 the tables in `src/mmr.rs` were
  compared by script with the `pdftotext` output of both Recommendations
  (`vendor/t6.pdf`, `vendor/t4.pdf`; where they come from:
  `docs/agents/thegraph.md`), and every word was equal.
- `pdftotext -layout` shifts the code word column of Table 1/T.6 and Table
  4/T.4 against the mode column. `pdftotext -raw` gives them row by row.
- T.6 defines a0, a1, a2, b1 and b2 only in its Figure 1, which is an
  image. T.4 4.2.1.3.1 defines them in words.
- In `src/mmr.rs`, entry n of a terminating table codes a run of n pixels,
  entry n of a make-up table up to 1728 a run of 64 * (n + 1), and entry n
  of `SHARED_MAKE_UP` a run of 1792 + 64 * n, for both colours.
- The extension code is matched on its first seven bits, `0000001`. Its three
  `xxx` bits are not read, since T.88 6.2.6 does not allow extensions and the
  decoder fails there.
- Each table becomes a binary tree over the bits of its words, built at
  compile time. A node holds, for a 0 and a 1 bit, 0 where no word goes on,
  the index of the next node, or `LEAF` with the value of the word that ends
  there. A word that is a prefix of another, or more nodes than
  `TREE_NODES`, fails the build.

## Lines

- A line is held as the positions of its changing elements. The reference
  line for the first line is empty: T.6 2.2.1 makes it an imaginary white
  line.
- Each changing element costs at least one bit of data, so each of the two
  lists holds at most 8 positions (32 bytes) per byte of data. A list's
  capacity can reach about twice its length: measured on 2026-12-07, 9
  positions left a capacity of 16 and 13,825 positions one of 16,384. The
  lists are charged to the allocation limit as they grow, which replaces #14's
  choice to leave them out (#27, `allocation-budget.md`). The public
  `decode_generic_mmr` and `decode_halftone_mmr` take no budget and have no
  limit.
- The two lists live for one segment (the maintainer's decision, #29): the
  bitplanes of a halftone region, and the height classes of a Huffman-coded
  symbol dictionary, use the same two, so a later bitmap is charged only for
  room the earlier ones did not need. The budget is cumulative, so lists made
  for each bitmap would be charged again for bytes never held at once. For 8
  bitplanes of 1024 x 1, a change at every pixel, the lists are charged 16,352
  bytes, and were charged 65,408 with lists for each plane (2026-12-24). Each
  bitmap starts with an empty reference line, whatever the list held.
- With bitmaps of one row, both lists grow over the first two bitmaps, since
  they change places after each row.
- Decoding the MMR data of `F01_200_TT9` (16,616 bytes, 1728x2339) takes
  about 1.9 ms in a release build (mean of 20 on 2026-12-07; the whole
  arithmetic-coded `F01_200_TT10` takes about 44 ms there).
- The positions in a list strictly increase: each a1 lies right of a0, and
  no run inside a line is 0 pixels long (*Malformed data*).

## The end of the data

- The decoder looks for an EOFB before each line and after the last one.
  Before each line, an EOFB ends the bitmap, and that row and the rows after
  it are white. It was put there (#14) because an immediate generic region
  segment of unknown length may hold fewer rows than its region segment
  information field says (T.88 7.4.6.4). Since #21 that region's bitmap is
  as many rows high as its row count (`generic-region-decoding.md`), so the
  case no longer needs it; an EOFB before a line still ends the bitmap as
  described. After the last line, as the first approach of T.88 6.2.6 NOTE 2
  does: an EOFB there is consumed.
- `decode_mmr_bitmap` says whether an EOFB ended the bitmap, in either
  place, so that a generic region of unknown data length without one is
  refused (6.2.6, `generic-region-decoding.md`, *Unknown data length*);
  `decode_generic_mmr` gives only the consumed bytes.
- Consuming that EOFB matters to the gray-scale image decoding procedure
  (T.88 C.5): there the EOFB must be present (6.2.6), and each bitplane's
  data starts where the previous one's ends.
- Data that ends inside a code word, or inside what could be an EOFB, ends
  the bitmap without an error: the row in progress and the rows after it
  are white, and every byte of the data counts as consumed. NOTE 2 calls
  running out of data while looking for an EOFB "a normal condition". For
  running out inside a line no Recommendation gives a recovery: T.6 1.2.1
  assumes transmission errors are corrected at a lower level. The
  arithmetic decoder treats the end of its data the same way
  (`arithmetic-decoding.md`).
- The count of consumed bytes is the bits read rounded up to a whole byte,
  as the first exception of T.88 6.2.6 asks.

## Malformed data

- `InvalidData` for:
  - a code word in no table;
  - an extension code, which T.88 6.2.6 does not allow;
  - a changing element outside the line: a vertical mode a1 past the end of
    the line, or a horizontal mode run that ends past it;
  - a code no T.6 coder produces: an a1 on or left of a0, a pass mode whose
    b2 is the end of the line, and a run of length 0 inside a line. T.4
    4.2.1.3.1 defines a1 as the next changing element to the right of a0, so
    no run after a0 is 0 pixels long; T.6 2.2.3.1 codes a pass only where b2
    lies left of a1, and a1 is at most the end of the line.
- Accepted: a first run of length 0, which T.6 2.2.5.1 codes when a line
  starts black, and a second run of length 0 in a horizontal mode whose a1 is
  the end of the line, where a2 is the end of the line too (T.6 2.2.5.2).
- This is the maintainer's decision on #14 (2026-12-07), over stopping with
  `Ok` and the rest white. The reasons: T.6 defines no recovery from errors
  in coded data (1.2.1 assumes a lower level corrects transmission errors),
  and pixels decoded past a malformed code, returned as `Ok`, hide the
  corruption from the caller.
- A region that fails this way fails the whole decode: `Decoder::write`
  passes the error on, and every later `write` returns it
  (`page-composition.md`, *After an error*).
- Each bit of the data flipped once, one at a time, and decoded with
  `decode_generic_mmr` (2026-12-07): of the 208 flips of Annex H.1 segment
  4's 26 bytes, 189 give `InvalidData`, 15 give `Ok` with other pixels and 4
  give `Ok` with the same pixels; of the 132,928 flips of `F01_200_TT9`'s
  16,616 bytes, 113,233 give `InvalidData`, 19,678 give `Ok` with other
  pixels and 17 give `Ok` with the same pixels.

## Conformance

- `F01_200_TT9`, a 1728x2339 page in one MMR generic region, decodes to
  `F01_200_TT9_TT00.bmp` (2026-12-07, with a harness built outside the
  repository). The decoder reads MMR data only in generic regions, and it
  and `codeStreamTest1_TT1` are the only streams in
  `vendor/t88-conformance/` with an MMR generic region.
- Annex H.1 segment 4 (page 1's generic region, MMR) decodes to the same
  bitmap as segment 11, page 2's arithmetic-coded twin; H.1 says the two
  pages encode identical data. Held by
  `annex_h1_mmr_generic_region_matches_its_arithmetic_twin`.
