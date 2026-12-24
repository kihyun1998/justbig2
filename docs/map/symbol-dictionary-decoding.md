# Symbol dictionary decoding

How `src/symbol_dict.rs` decodes a symbol dictionary segment
(`decode_symbol_dictionary`). It was written in #19 from ITU-T T.88
(08/2018) 6.5 and 7.4.2 (where the text comes from:
`docs/agents/thegraph.md`). The text region procedure it calls for
aggregate symbols is in `text-region-decoding.md`.

## What it decodes

- Arithmetic coding (SDHUFF 0), with direct coding (SDREFAGG 0, 6.5.8.1,
  the generic region procedure with the parameters of Table 16) and with
  refinement/aggregate coding (SDREFAGG 1, 6.5.8.2): REFAGGNINST 1 refines
  one symbol with the parameters of Table 18; more than 1 decodes a text
  region with the parameters of Table 17 (SBSTRIPS 1, TOPLEFT, OR,
  SBDSOFFSET 0, SBREFINE 1).
- Huffman coding (SDHUFF 1) with SDREFAGG 0 and the standard tables: DH from
  B.4 or B.5, DW from B.2 or B.3, BMSIZE and the export run lengths from
  B.1. Each height class has one collective bitmap (6.5.9): BMSIZE 0 is the
  uncompressed bitmap, rows padded to a byte; any other BMSIZE is that many
  bytes of MMR data, decoded with `mmr::decode_mmr_bitmap`. Each symbol's
  bitmap is made as its width is read, and filled from the collective bitmap
  cut at the widths in order, so no list of widths is kept beside them.
- 7.4.2.2 steps 4 and 5: every arithmetic context starts at zero once per
  dictionary and is shared by all its symbols; the GB contexts of direct
  coding, and IAAI with the contexts of the text region procedure for
  refinement/aggregate coding. A dictionary holds only those of its own
  coding (`Coding`).
- SDSYMCODELEN is ⌈log2(SDNUMINSYMS + SDNUMNEWSYMS)⌉ (6.5.8.2.3), 0 for one
  symbol or none. A symbol ID names an input symbol, then the new symbols
  decoded so far, in order (6.5.8.2.4).
- A dictionary of no input and no new symbols decodes nothing: the height
  class loop and the export loop of 6.5.5 and 6.5.10 do not run, and the
  arithmetic decoder is not started, so its data part may end after the
  symbol counts. `ArithState::new` refuses empty data
  (`arithmetic-decoding.md`).

## What it refuses

- `UnsupportedFeature`: flags bit 8 (the bitmap coding context of the last
  dictionary referred to, 7.4.2.2 step 3) in an arithmetic dictionary, since
  the decoder does not keep contexts; SDHUFF 1 with SDREFAGG 1; a
  user-supplied Huffman table (a selection of 3 for DH or DW, or bit 6 set
  for BMSIZE), since code table segments are not decoded.
- `InvalidData`, each from a clause:
  - a reference to anything but a decoded symbol dictionary or a tables
    segment (7.3.1; `text-region-decoding.md`, *Symbols*);
  - flags bit 8 with SDHUFF 1 and SDREFAGG 0, where 7.4.2.1.1 says the bit
    must be 0;
  - a DH or DW selection of 2, which 7.4.2.1.1 does not permit;
  - an out-of-band value where 6.5.5 decodes a number (HCDH, BMSIZE, an
    export run, REFAGGNINST and the refinement offsets);
  - a height, width or height class width outside 0 to `u32::MAX`: 6.5.5
    makes them sizes of bitmaps;
  - more symbols than SDNUMNEWSYMS: Figure 25 stops at SDNUMNEWSYMS;
  - REFAGGNINST below 1 or above 2^32 - 1;
  - a symbol ID that names no symbol decoded so far, or an empty slot of an
    input dictionary;
  - a Huffman collective bitmap that runs past the end of the data;
  - an export run that is negative or ends past the last symbol, an
    exported input symbol whose slot is empty, and a number of exported
    symbols other than SDNUMEXSYMS (6.5.10).
- A height class with no symbol, where DW is OOB at once, is decoded as
  6.5.5 step 4 says: HCHEIGHT takes its HCDH, and the class adds no symbol
  (in Huffman coding, an empty collective bitmap whose BMSIZE bytes are
  skipped).

## Three limits no clause states

The run-wide rule is to refuse only what a T.88 clause forbids. These limits
are exceptions, each the maintainer's choice: the first two over a loop with
no end (#19), the third over drawing the input does not bound (#24).

- **Export runs.** 6.5.10 reads run lengths until they cover SDNUMINSYMS +
  SDNUMNEWSYMS symbols. A run of 0 covers none, so data that codes runs of 0
  without end never ends the loop. Huffman data past its end reads as
  0-bits, and in Table B.1 the code `00000` is 0, so a truncated Huffman
  dictionary ran without end (measured in #19). The decoder reads at most
  min(SDNUMINSYMS + SDNUMNEWSYMS, 2 × SDNUMEXSYMS) + 1 runs; one more is
  `InvalidData`. That many runs can export any subset of SDNUMEXSYMS symbols,
  except where a Huffman-coded dictionary of 2^31 symbols or more needs a run
  longer than 2^31 - 1: a table codes no such value (B.2), so the run is split
  by runs of 0, which count too.
  Runs alternate between symbols not exported and exported: each exporting
  run needs one run before it, and one run may follow the last; and no
  subset needs more than one run per symbol plus the leading run of 0 when the
  first symbol is exported. The bound by SDNUMEXSYMS is #24's: without it, a
  dictionary of many symbols that exports few still read a run for each of
  them. `a_truncated_huffman_dictionary_ends_with_invalid_data`,
  `export_runs_are_limited_to_the_symbols_and_one` and
  `export_runs_are_limited_to_what_the_exported_symbols_need` hold it.
- **Height classes.** 6.5.5 step 4 decodes height classes until
  SDNUMNEWSYMS symbols are decoded, and a class of no symbol decodes none.
  Arithmetic data that ends after a class of HCDH 0 and an OOB DW goes on
  decoding such classes past its end: with no limit, 20,000,000 empty
  classes were decoded from 9 bytes and the loop had not ended (measured in
  #19). A Huffman class reads at least one byte, so its loop ends at the
  end of the data. The decoder decodes at most SDNUMNEWSYMS + 1 height
  classes; one more is `InvalidData`. Every non-empty class holds at least
  one symbol, so that many classes hold any dictionary with at most one
  empty class, and more where classes hold several symbols. `height_classes_are_limited_to_sdnumnewsyms_and_one` and its
  Huffman twin hold it.
- **Drawing.** The aggregate symbols of one dictionary segment share one
  allowance of bytes drawn and of symbol instances; passing it is
  `ExcessiveWork` (`bounded-work.md`).

## What the budget counts

- The slots of the new and the exported symbols, every symbol bitmap
  decoded, refined or aggregated, each Huffman collective bitmap, the copy
  of each exported input symbol, the bitmap of each refined instance inside
  an aggregate, and the IAID context of a refinement/aggregate-coded
  dictionary (`allocation-budget.md`).
- The table of the dictionaries it refers to and the MMR decoder's lists, as
  *Lists built from the input* in `allocation-budget.md` says.
- `every_bitmap_and_slot_of_a_dictionary_is_charged` checks the total for
  Annex H.1's segments 0, 2 and 17 against a count made by hand, and
  `mmr_height_classes_after_the_first_charge_only_their_bitmaps_and_slots` holds
  that the height classes share the MMR decoder's lists.

## Checked against

- Annex H.1, from `tests/fixtures/annex-h.jbig2`: segment 0 (Huffman, MMR)
  exports Figure H.2; segments 2 (Huffman, BMSIZE 0) and 9 (arithmetic,
  direct) export Figure H.4 a) and b); segment 17 (refinement/aggregate,
  with segment 16 as input) exports Figures H.12 a), b) and c).
- The whole fixture decodes to three pages. Page 3 and the text region on
  page 2 are Figure H.5 as H.1 39) xxi) draws it
  (`annex_h1_pages_2_and_3_carry_the_text_region_of_figure_h5`), and so is
  page 1's, which is Huffman-coded (`text-region-decoding.md`); the halftone
  region on pages 1 and 2 is `halftone-region-decoding.md`'s.
- The test encoder `Coder` in `src/tests/symbol_dict.rs` writes the integer,
  IAID, generic and refinement decisions with `MqEncoder`; the tests decode
  what it writes for height classes, export runs, refinement and
  aggregation.

## The conformance streams

Measured on 2026-12-08 with a harness kept outside the repository, against
`vendor/t88-conformance/` and its BMPs:

- `F01_200_TT9` and `F01_200_TT10` match their BMPs. These are the only
  conformance streams that decode by T.88's text (measured again 2026-12-22).
- `codeStreamTest1_TT1` is Annex H.1 with two bytes changed, in the symbol ID
  table of page 1's Huffman-coded text region (`test-data.md`). Its bytes give
  the symbols p, c and a the code lengths 1, 1 and 0, where H.1 gives 2, 2 and
  1, so the region reads other values and runs past its data: the stream is
  `InvalidData` on page 1, and pages 2 and 3 after it are not decoded
  (2026-12-22, #23). The H.1 fixture decodes to all three of the stream's
  BMPs, pixel for pixel. Before #23 the region was left blank and the stream
  gave three pages. That it now ends in `InvalidData` with no page is accepted
  (the maintainer's decision, 2026-12-22).
- The text regions of `codeStreamTest1_TT2` to `codeStreamTest3_TT8` refer
  to no segment (referred-to segment count 0, read from the segment header
  bytes), so by Table 34 they have no symbols.
- `codeStreamTest1_TT2`: its Huffman dictionary codes BMSIZE 1 before the
  same 8 bytes of MMR data for which Annex H.1 codes BMSIZE 8, and decoding
  goes on past the class: "more symbols than SDNUMNEWSYMS".
- `codeStreamTest1_TT3` to `TT5`, `TT7` and `codeStreamTest2_TT6`: the
  arithmetic dictionaries decode their symbol bitmaps (p, c and a in TT3),
  then carry no export flags. The runs read from what follows are 0, 0, …
  and, without the run limit, −5; with the limit they end with "more export
  runs". With the export flags skipped and the unreferring text region
  given the last dictionary, TT3 and TT4 matched their BMPs.
- `TT5` codes SDRAT (0, 0, 0, 0): RA1 at (0, 0) is outside Figure 7. `TT6`
  decodes a refinement indicator of 2. `TT7` sets EXTTEMPLATE
  (`generic-region-decoding.md`). `codeStreamTest3_TT8` has color segments
  and fails with `UnsupportedFeature`.

## Values past `i32`

- Heights and widths are summed from `i32` deltas into `u32`, and a sum
  outside `u32` is `InvalidData`. A delta outside `i32` is `InvalidData` too
  (`arithmetic-decoding.md`, "Integers past `i32`").
- Arithmetic-coded EXRUNLENGTH and REFAGGNINST are read over the whole unsigned
  32-bit range the same section gives them, and a value outside it is
  `InvalidData` (#10). Huffman coding codes EXRUNLENGTH with
  Table B.1, up to 2^31 - 1 (B.2).
- `an_export_run_past_i32_reaches_the_symbol_after_it` exports the last of
  2^31 + 65,536 symbols.
  `an_instance_count_past_i32_is_read_whole` holds how a REFAGGNINST past
  2^31 - 1 is read, up to the drawing allowance. A dictionary that places that
  many instances was not run: at 8 instances a byte (`bounded-work.md`) it
  takes 2^28 bytes.

## Not checked

- Flags bits 13 to 15 (reserved, 0), the Huffman selections and bit 7
  (SDHUFFAGGINST) when SDHUFF is 0, bit 7 and SDRTEMPLATE (bit 12) when
  SDREFAGG is 0, SDTEMPLATE when SDHUFF is 1, and bit 9 (context retained),
  which nothing reads because no dictionary reuses contexts, including when
  SDHUFF is 1 and SDREFAGG is 0, where 7.4.2.1.1 says it must be 0.
- That SDNUMEXSYMS is at most SDNUMINSYMS + SDNUMNEWSYMS: the export count
  check refuses such a dictionary at its end.
