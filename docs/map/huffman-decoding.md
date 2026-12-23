# Huffman decoding

How `src/huffman.rs` decodes Huffman-coded values. It was written in #15
from ITU-T T.88 (08/2018) Annex B (B.2 to B.5) and 7.4.13. The decoder uses
it for Huffman-coded symbol dictionaries and text regions with the standard
tables (`symbol-dictionary-decoding.md`, `text-region-decoding.md`); it skips
code table segments (README, "Limitations").

## The standard tables

- Each table holds its lines in the order of T.88 Figure B.1: the normal
  lines, the lower range line, the upper range line and, where HTOOB is 1,
  the out-of-band line. B.5 prints them in that order.
- A lower or upper range line that B.5 leaves out has PREFLEN 0 (B.5), and
  RANGELEN 32 and RANGELOW HTLOW - 1 or HTHIGH, as B.2 steps 7 and 9 build
  them. HTLOW and HTHIGH come from the printed lines (B.5). The out-of-band
  line has RANGELEN 0 and RANGELOW 0: B.5 prints no range for it, and B.4
  reads RANGELEN bits before it checks for OOB.
- On 2026-12-07 every line of `TABLE_A` to `TABLE_O` and
  `STANDARD_TABLE_HTOOB` was compared by script with
  `pdftotext -raw vendor/t88.pdf` (where it comes from:
  `docs/agents/thegraph.md`): the VAL range, PREFLEN, RANGELEN and HTOOB of
  each line, and the codes B.3 assigns against the Encoding column. All were
  equal. `standard_tables_decode_every_line_as_annex_b_prints_it` holds it:
  for each printed line it decodes the printed code followed by the lowest
  and the highest offset, and expects the ends of the printed range.
- Table B.7 prints the range of its fifth line as "-64 . . . -32". Its
  RANGELEN of 5 and the next line, which starts at -32, make it -64 to -33,
  and the test carries -33.
- `annex_h1_huffman_decodes_as_the_worked_example_states` decodes the
  Huffman-coded values Annex H.1 walks through in its two symbol
  dictionaries and its text region, from `tests/fixtures/annex-h.jbig2`, and
  checks each value and the byte where the next one starts against the text.

## Assigning and matching codes

- B.3 gives the lines of each prefix length consecutive codes in table
  order, starting at FIRSTCODE of that length. The table keeps the lines of
  each length in that order, so the line whose code is FIRSTCODE + k is the
  k-th line of that length.
- `PrefixCodes` holds the codes B.3 assigns to a list of prefix lengths, and
  `HuffmanTable` adds the lines they belong to. A text region's symbol ID
  codes and run codes (7.4.3.1.7) are lengths without lines, so they use
  `PrefixCodes` alone: `build_table` requires the lower and upper range lines
  every Annex B table has, and a region of one symbol has one code.
- Decoding reads one bit at a time and keeps the code read minus FIRSTCODE
  of the current length, which B.3's recurrence for FIRSTCODE gives without
  FIRSTCODE itself. No integer of PREFLEN bits is needed: a code table
  segment's 8-bit HTPS allows a PREFLEN of 255 (B.2.1).
- Once that difference reaches the number of lines with a code, no longer
  code starts with the bits read: the codes longer than the current length
  begin right after its last code, one after another. Decoding then fails
  with `InvalidData`, as it does for bits that match no line's code.
- A table where some length has more lines than codes left of that length
  is `InvalidData` when built: B.3 would give it a code that is a prefix of
  another, and B.4 step 1 relies on none being one. A table with codes left
  over builds.

## Values past `i32`

- B.2 bounds the values a table codes to -2^31 to 2^31 - 1, but an offset
  of 32 bits added to an upper range line, or taken from a lower range line,
  can reach past them. Such a value is `InvalidData` (the maintainer's
  decision, 2026-12-23, #10; `arithmetic-decoding.md`, "Integers past
  `i32`"); before #10 it wrapped modulo 2^32. Held by
  `a_value_past_i32_is_invalid_data` in `src/tests/huffman.rs`.
- The lower range line of a code table whose HTLOW is -2^31 starts at
  -2^31 - 1, which the public `HuffmanLine::rangelow` cannot hold:
  `parse_user_table` stores HTLOW - 1 wrapped, 2^31 - 1. `HuffmanState::get`
  takes HTLOW back from it before it subtracts, so every value of that line is
  `InvalidData`. No other HTLOW gives a lower range line that RANGELOW. Held
  by `the_lower_range_line_of_a_code_table_ends_at_i32_min`.
- A RANGELEN past 32 is `InvalidData` in `build_table` and
  `parse_user_table`: such a line covers more values than B.2 allows in all.

## Reading a code table segment

- Data that ends inside the table lines (B.2 steps 5 to 10) is
  `InvalidData`, as for corrupt MMR data (#14; decided on #15). Reading
  0-bits past the end instead would let a few bytes make up to 2^32 - 1
  lines, since HTHIGH - HTLOW reaches 2^32 - 1.
- CURRANGELOW (B.2 step 5) is counted in 64 bits, so a line whose range
  ends past 2^31 - 1 ends the table lines there, as B.2 step 5 says.
- Each line takes at least two bits (HTPS + HTRS), so a segment of n bytes
  makes at most 4n + 3 lines of 8 bytes each; `build_table` copies those
  lines and adds a `usize` per line with a code. These are not counted
  against the allocation limit (`allocation-budget.md`), since the decoder
  does not read code table segments.
- HTHIGH not above HTLOW is `InvalidData`: B.2.3 makes HTHIGH one more than
  the upper bound of the last normal line, so a table has a normal line and
  HTHIGH is above HTLOW.
- Bit 7 of the flags is reserved and must be zero (B.2.1). It is not
  checked.
- Bits after the last line are padding, as in B.4's example.

## Reading bits

- `HuffmanState` reads bits past the end of its data as 0 without an error,
  and `offset()` counts them too, so it can pass the data's length. These
  are the module's public behaviour, kept while #12 replaces the decoder's
  parts one at a time. `get_bits` of more than 32 bits returns the last 32
  read. A truncated Huffman symbol dictionary reads export runs of 0 from
  those 0-bits; the export run limit ends it
  (`symbol-dictionary-decoding.md`). A text region checks `past_end` after each
  value instead (`text-region-decoding.md`).
