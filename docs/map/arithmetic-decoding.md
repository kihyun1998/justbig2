# Arithmetic decoding

How the MQ decoder (`src/arith.rs`), the integer decoder (`src/arith_int.rs`)
and the IAID decoder (`src/arith_iaid.rs`) read their data. They were written
from ITU-T T.88 (08/2018) Annex E.3, A.2 and A.3 in #13.

## The end of the data

- Bytes past the end of the slice read as 0xFF. The first of them is read
  as the 0xFF prefix of a marker code. The byte after it, also 0xFF, is above
  0x8F, so BYTEIN treats the pair as the marker code that ends arithmetically
  coded data: it adds 0xFF00 to C, sets CT to 8 and leaves BP where it is.
  From there on the decoder is fed 1-bits. Data that ends without a marker
  code therefore decodes as if `FF AC` followed it.
- T.88 E.3.4 feeds 1-bits once BYTEIN meets a marker code: "1-bits are then
  fed to the decoder until the decoding is complete".
- E.2.10 lets an encoder trim the `FF 7F` pairs at the end of its output down
  to the first 0xFF, which "then becomes the prefix to the marker code". Its
  stated ground is that "when a marker code is encountered, 1-bits (without
  bit stuffing) are supplied to the decoder".
- Reading the end of the slice as a marker therefore decodes trimmed data,
  and data cut before its `FF AC`, as the encoder meant.
- E.3.6 calls data whose end is not at a marker prefix "an error condition"
  whose recovery "is not standardized". The decoder reports no error there,
  and the decoder before #13 did not either.
- Held by `the_end_of_the_data_reads_as_a_marker_code` and
  `a_byte_after_0xff_is_a_marker_code_only_above_0x8f` in
  `src/tests/arith.rs`.

## Against the decoder before #13

- The decoder before #13 (`src/arith.rs` at e0eb79f) fed 0-bits past the end
  of the data. #13's spec and rules review compared both on 17,214 random
  streams that end without a marker (2026-12-07). On each stream the decoder
  before #13 gave the same decisions as on the stream followed by
  `00 FF AC`, and the current decoder the same decisions as on the stream
  followed by `FF AC`. This shows what each decoder appends, not which one is
  right; the next point shows that.
- On data a conforming encoder wrote, the two differ only where the end was
  cut. #13's proving review encoded 3000 streams of 1 to 3000 decisions over
  5 contexts with the test encoder (2026-12-07). The table counts the streams
  each decoder got wrong:

  | End of the data | Streams | Current decoder | Decoder before #13 |
  |---|---|---|---|
  | intact | 3000 | 0 | 0 |
  | `AC` cut | 3000 | 0 | 2 |
  | `FF AC` cut | 3000 | 0 | 947 |
  | `FF 7F` pairs trimmed as E.2.10 says | 74 | 0 | 14 |

- `vendor/t88-conformance/*.jb2` and the Annex H.1 fixture decode to the
  same pages with both (page size, black pixel count and a hash of the
  pixels; 2026-12-07).
- The two also differ on data whose first byte is 0xFF followed by
  0x80 to 0x8F. After INITDEC the upper 16 bits of the C register (Chigh)
  are then at least the interval register A, which no conforming encoder
  produces.

## Integers past `i32`

- T.88 Table A.1 lets the magnitude of a value reach 4436 + 2^32 - 1. The size
  of each value is in the variable tables of the procedure that reads it:
  - signed 32 bits: DT, DFS, IDS, RDW, RDH, RDX and RDY (Table 11), HCDH and DW
    (Table 15);
  - unsigned 32 bits: REFAGGNINST and EXRUNLENGTH (Table 15);
  - unsigned, 3 bits for CURT and 1 for R (Table 11).
- A value outside its size is `InvalidData`, neither saturated nor wrapped (the
  maintainer's decision, 2026-12-23, #10). DT is checked once it is multiplied
  by SBSTRIPS (`text-region-decoding.md`). `ArithIntCtx::decode` returns
  `i32` and refuses a value outside it; -2^31 is returned as it is, since
  signed values are two's complement (5.4.4). `decode_wide` gives the value
  whole, and `unsigned_number` in `src/text.rs` reads the two unsigned 32-bit
  ones with it (`symbol-dictionary-decoding.md`).
- Before #10, `decode` returned `i32::MAX` or `-i32::MAX` for a value whose
  magnitude did not fit, -2^31 included, and a symbol could be drawn in the
  wrong place without an error.
- Not chosen (#10): refusing every value outside `i32`, which refuses run
  lengths and instance counts Table 15 allows; returning `i64` from `decode`,
  which changes a public signature and draws streams that break Table 11.
- Held by `a_value_past_i32_is_invalid_data` and
  `the_ends_of_i32_decode_as_they_are` in `src/tests/arith_int.rs`.

## The test encoder

- `MqEncoder` in `src/tests/arith.rs` follows T.88 E.2 (Figures E.3 to E.12)
  and is test-only. Encoding Annex H.2's 256 decisions with it gives Annex
  H.2's 30 bytes of encoded data
  (`test_encoder_gives_the_t88_annex_h2_data`). That match is what lets the
  integer and IAID tests encode their inputs with it, instead of trusting the
  decoder under test.
