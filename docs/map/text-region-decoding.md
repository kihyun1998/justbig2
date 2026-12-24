# Text region decoding

How `src/text.rs` decodes a text region (`decode_text_region`, and
`decode_text`, which symbol dictionaries also call for aggregate symbols). It
was written in #19 from ITU-T T.88 (08/2018) 6.4 and 7.4.3 (where the text
comes from: `docs/agents/thegraph.md`); the Huffman coding variant was added
in #23. `decode_text` is the procedure of 6.4.5 for both: what differs between
them, how each value is read, is behind `TextCoding`, with `ArithmeticText`
and `HuffmanText`. The decoder calls `decode_huffman_text_region` for SBHUFF
1. The public `decode_text_region` takes an arithmetic decoder state, which a
Huffman-coded region does not have, so it answers SBHUFF 1 with
`UnsupportedFeature`.

## The procedure

- The region is first filled with SBDEFPIXEL (6.4.5 step 1).
- STRIPT starts at the first value IADT decodes, times −SBSTRIPS (6.4.5
  step 2), before the first strip. Each strip adds its delta T times
  SBSTRIPS; FIRSTS carries over from strip to strip, and CURS starts each
  strip at FIRSTS.
- A strip ends when IADS decodes OOB (Figure 19), including the strip that
  holds the last instance; the region ends when SBNUMINSTANCES instances
  are drawn and the strip is closed. An instance past SBNUMINSTANCES is
  `InvalidData`.
- CURT comes from IAIT only when SBSTRIPS is above 1; otherwise it is 0
  (6.4.9). Table 11 gives CURT 3 unsigned bits, so one outside 0 to 7 is
  `InvalidData` (`a_cur_t_outside_its_3_bits_is_invalid_data`).
- CURS moves before and after each instance as 6.4.5 vi) and xi) say: by
  the width less one for a non-transposed region whose REFCORNER is on the
  right (before) or the left (after), and by the height less one for a
  transposed one whose REFCORNER is at the bottom (before) or the top
  (after). With IDS + SBDSOFFSET of 0 two symbols therefore share a column.
- REFCORNER names the corner of the symbol that is put at (SI, TI), or at
  (TI, SI) when TRANSPOSED is 1.
- Coordinates are computed in `i128` and clamped to `i64` for
  `Jbig2Image::compose`, which clips what falls outside the region.
- Bytes drawn and symbol instances are counted against the allowance of the
  segment; passing it is `ExcessiveWork` (`bounded-work.md`). An instance is
  counted before its symbol ID is read, in both codings.

## Huffman coding

- The tables come from the Huffman flags (7.4.3.1.2, 7.4.3.1.6): B.6 or B.7
  for the first S, B.8 to B.10 for delta S, B.11 to B.13 for delta T, B.14 or
  B.15 for each refinement delta, B.1 for the refinement data size. A
  selection of a user-supplied table is `UnsupportedFeature`, since code table
  segments are not decoded. A selection of 2 where the field does not permit
  it, and a refinement selection other than 0 with SBREFINE 0, are
  `InvalidData`.
- `TextRegionParams` has no field for the Huffman flags: `parse_with_flags`
  hands them on, as `SymbolDictParams::parse_with_flags` does, so the public
  struct is unchanged (the maintainer's choice, #23).
- The symbol ID table (7.4.3.1.7) is 35 four-bit lengths of the run codes,
  then run codes until SBNUMSYMS code lengths are read, then padding to a
  byte. RUNCODE32 before any length has nothing to repeat, and a run past
  SBNUMSYMS gives a length to no symbol: both are `InvalidData`. B.3 assigns
  the codes, through `PrefixCodes` (`huffman-decoding.md`), which takes a
  table of one symbol.
- CURT is LOGSBSTRIPS bits and R one bit, read straight from the data (6.4.9,
  6.4.11).
- A refined instance's bitmap is arithmetic-coded data of its own: the size
  from B.1, padding to a byte, then that many bytes (6.4.11 step 5). Each
  instance starts a new arithmetic decoder on its bytes, and the GR contexts
  carry on from one instance to the next, since 7.4.3.2 step 3 resets them
  once per region. The next value is read right after those bytes.
- A size of 0 for a refined bitmap with no pixels (a width or a height of 0)
  starts no arithmetic decoder, as a symbol dictionary of no symbols does not
  (`symbol-dictionary-decoding.md`): no clause read (6.4.11, E.3.5) forbids
  it (the maintainer's choice, 2026-12-22, #23;
  `a_refined_bitmap_of_no_pixels_may_have_no_data`). For a bitmap with pixels
  a size of 0 is `InvalidData`, as `ArithState::new` refuses empty data.
- The data is over where a value takes a bit past its end: `InvalidData`,
  checked after each value. `HuffmanState` itself reads 0-bits there, which
  Tables B.6 to B.13 decode as values, so without the check a region of
  SBNUMINSTANCES 2^32 - 1 and a few bytes goes on for that many instances
  (watched in #23: with the check off,
  `a_huffman_region_of_the_most_instances_ends_with_its_data` had not ended
  after 10 minutes).

## Values past `i32`

- A value outside the size Table 11 gives it is `InvalidData` in both codings
  (`arithmetic-decoding.md`, "Integers past `i32`"). Held by
  `a_first_s_past_i32_is_invalid_data_even_where_the_next_delta_s_returns`.
- DT is the value read times SBSTRIPS (6.4.6; 6.4.5 step 4 b) calls that the
  decoded value), so its 32 bits are checked after the multiplication (the
  maintainer's decision, 2026-12-23, #10). The initial STRIPT is read the same
  way, but it is no DT: it is kept exact, as the sums are. Held by
  `a_delta_t_past_i32_once_multiplied_by_sbstrips_is_invalid_data`.
- STRIPT, FIRSTS, CURS and TI are sums of such values and can pass `i32`. They
  are computed exactly in `i128` and clamped to `i64`, so a symbol outside the
  region is clipped, and one whose sum comes back into the region is drawn
  there (`an_s_past_i32_and_back_places_the_symbol_where_the_sum_says` and its
  twin for T). This was kept in #10; what Table 11 says of the sums is under
  *Not checked*.

## Refinement

- With SBREFINE 1, IARI decodes R for each instance; a value other than 0
  or 1 is `InvalidData`. With R 1 the instance bitmap is the refinement of
  the symbol (6.4.11): RDW, RDH, RDX and RDY, then the refinement procedure
  with Table 12's parameters: width and height the symbol's plus RDW and
  RDH, GRREFERENCEDX ⌊RDW/2⌋ + RDX and GRREFERENCEDY ⌊RDH/2⌋ + RDY (floor
  division, so −1/2 is −1), TPGRON 0, and SBRTEMPLATE and SBRAT.
- A refined size outside 0 to `u32::MAX` is `InvalidData`.
- The GR contexts are made at the first refinement, at zero, and shared by
  every refinement of the region (or, inside a symbol dictionary, of the
  dictionary).

## Symbols

- SBSYMS is the concatenation of the dictionaries the segment refers to, in
  order (Table 34); SBSYMCODELEN is ⌈log2 SBNUMSYMS⌉, 0 for one symbol or
  none. A symbol ID at or past SBNUMSYMS, or naming an empty slot, is
  `InvalidData`.
- Every segment a text region or a symbol dictionary refers to must be a
  decoded symbol dictionary or a tables segment (type 53), the types 7.3.1
  allows both; a tables segment is read past. A number that neither the stream
  nor its globals holds, or a segment of another kind, is `InvalidData` (#30).
  Dropping such a reference gave the symbols of the later dictionaries lower
  IDs: with a dictionary of 1 black symbol and one of 3 white ones, both 4 and 3
  symbols take a 2-bit ID, and of 20,000 random coded parts 750 decoded as
  `Ok` with and without the first dictionary, 108 of them to different
  pictures (measured 2026-12-24 at 67e4782). Held by
  `a_text_region_refers_only_to_symbol_dictionaries_and_tables` and its
  symbol dictionary twin.
- A text region that refers to no segment, or only to tables, has no symbols: it
  still decodes the initial STRIPT, and any instance it codes is
  `InvalidData`.

## What the budget counts

- The IAID context (`1 << SBSYMCODELEN` bytes, one byte for a region of no
  symbols) and the bitmap of each refined instance
  (`the_iaid_context_and_each_refined_bitmap_are_charged`). The region
  bitmap is the decoder's (`allocation-budget.md`).
- In a Huffman-coded region, in place of the IAID context, the symbol ID code
  lengths (SBNUMSYMS bytes) and a `usize` for each symbol with a code
  (`the_symbol_id_table_and_refined_bitmaps_of_a_huffman_region_are_charged`).
- The table of the dictionaries it refers to, as *Lists built from the input*
  in `allocation-budget.md` says.

## Checked against

- Annex H.1 segment 3 (page 1) is Huffman-coded with strips of four rows; the
  whole of page 1 is Figure H.1, as page 2 is
  (`annex_h1_pages_1_and_2_are_figure_h1`).
- The symbol ID table of 7.4.3.1.7's example gives the 32 code lengths printed
  there.
- `src/tests/text.rs` builds Huffman-coded regions from the codes Annex B
  prints, for each standard table a field can select, and refined instances
  with the test encoder of `src/tests/refinement.rs`. No external stream
  refines inside a Huffman-coded text region.
- Annex H.1 segment 18 (page 3) and segment 10 (page 2) draw Figure H.5
  (`annex_h1_pages_2_and_3_carry_the_text_region_of_figure_h5`, built from
  H.1 39) xxi) rather than from the decoder). Segment 18 refines its third
  instance with SBRTEMPLATE 1.
- `src/tests/text.rs` decodes what the test encoder `Coder` writes and
  compares with the region the steps above draw, for each REFCORNER with
  and without TRANSPOSED, SBDSOFFSET, strips of two rows, several
  dictionaries, and a refined instance with negative odd RDW and RDH.

## Not checked

- That a text region refers to at most eight tables segments, and a symbol
  dictionary to at most four (7.3.1), and that each refers only to segments
  with lower numbers than its own (7.2.5).
- That SBRTEMPLATE is 0 where SBREFINE is 0 (7.4.3.1.1).
- That the number of user-supplied tables the Huffman flags select equals the
  number of tables segments the region refers to (7.4.3.1.6): a region that
  selects none and refers to one is decoded.
- That STRIPT, FIRSTS, CURS, SI and TI fit the signed 32 bits Table 11 gives
  them. No clause read says what a sum outside them does.
- That GRREFERENCEDX and GRREFERENCEDY, the sums under *Refinement*, fit the
  signed 32 bits Table 6 gives them. They are computed in `i64`.
- That CURT is below SBSTRIPS in arithmetic coding: one from SBSTRIPS to 7 is
  taken as it is.
- The reserved bit 15 of the Huffman flags.
- That a refined instance's data is as long as its size says (6.4.11 step 7).
  The arithmetic decoder reads ahead of the decision it returns and is fed
  1-bits past the end (`arithmetic-decoding.md`), so the bytes it has taken do
  not tell where its data ended. The size alone places what follows.
