# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- `Jbig2Error::ExcessiveWork`: a text region, halftone region or symbol dictionary segment is refused, with or without an allocation limit, where it would draw more than 64 bytes, or place more than 8 symbol instances, for each byte of the segment and of the bitmaps it has drawn on so far (one for a region; for a symbol dictionary, one for each symbol made of several instances, in the order it codes them). ITU-T T.88 permits such a segment, so a stream that decoded before can fail with this error. `text::decode_text_region()` and `halftone::decode_halftone_region()`, called directly, are given no segment and refuse none
- An immediate generic refinement region (types 42 and 43) that refers to no segment is decoded: it refines the part of the page it covers and replaces it, as ITU-T T.88 7.4.7 says. It was an `UnsupportedFeature` error. One whose external combination operator is not REPLACE (7.4.7.5), whose reserved flags are not 0 (7.4.7.2), or that is shorter than its header is an `InvalidData` error. The allocation limit counts its bitmap and the copy of the page area it refines. One that refers to a segment is still an `UnsupportedFeature` error, whose message now says so
- `Decoder::take_global_segments()` takes the global segments back out of a decoder without copying them, after a failed decode too, so that one parse of the globals serves many decoders in turn. `Decoder::set_global_segments()` takes them by value, so reusing them meant a clone for each decoder

### Changed
- A symbol dictionary with more export runs than the smaller of its number of symbols and 2 × SDNUMEXSYMS, plus one, is an `InvalidData` error; the limit was its number of symbols plus one. No choice of SDNUMEXSYMS symbols needs more runs, except in a Huffman-coded dictionary of 2^31 symbols or more, where a run longer than 2^31 - 1 has to be split. A dictionary that codes extra runs of length 0, which ITU-T T.88 6.5.10 allows, can be refused where it was decoded
- `Jbig2Image::compose()` combines bytes instead of single pixels, with the same result
- The allocation limit also counts the lists the decoder builds from the input: its segments and pages and what finds them by number, the segment numbers each segment refers to, the symbol dictionaries a segment refers to, the changing elements of MMR-coded rows, and the `Vec<Page>` the `decode*` functions return. They took up to about 37 bytes for each byte of input outside the limit. A decode is charged more than before, so one that only just fitted its limit can fail with `LimitExceeded`: a 1728 × 2339 fax page is charged 0.1 to 0.5 % more. The README lists what the limit still does not count
- `Decoder::page_out()` and `Decoder::page()` hand out the page's bitmap instead of a copy of it, so a page is no longer held twice, nor kept by the decoder once it is taken
- `Decoder::set_global_segments()` keeps the `Vec` it is given instead of building another
- `ArithIntCtx::decode()` and `HuffmanState::get()` return an `InvalidData` error for a value outside `i32`. The first returned `i32::MAX` or `-i32::MAX`, the second the value wrapped. A stream that codes such a value where ITU-T T.88 gives it 32 signed bits (Tables 11 and 15, B.2) is refused where it was decoded
- A text region whose strip delta T, multiplied by SBSTRIPS, is outside `i32`, or whose arithmetic-coded symbol instance T (CURT) is above 7, is an `InvalidData` error: ITU-T T.88 Table 11 gives the first 32 signed bits and the second 3 unsigned ones. Both were drawn

### Fixed
- A text region or symbol dictionary that refers to a segment that is neither a decoded symbol dictionary nor a tables segment (type 53), or to a number no segment has, is an `InvalidData` error. ITU-T T.88 7.3.1 allows a text region one other kind, a color palette for a colored region, which is not supported. The reference was dropped, so the symbols of the dictionaries after it took lower IDs and a wrong picture could be returned as `Ok`. A stream with such a reference that decoded before can fail
- Short streams that kept the decoder running for seconds or minutes without allocating much: a bitmap of width 0 or a halftone grid of no columns with a large height, many small segments in one write, many open pages, and many references to segments or dictionaries. The measured times are in `docs/map/bounded-work.md`
- A symbol of a text region is no longer drawn in the wrong place, without an error, where a coordinate delta is outside `i32`, nor where an arithmetic-coded one is -2^31, which `ArithIntCtx::decode()` returned as -2^31 + 1
- An arithmetic-coded symbol dictionary with an export run length or a number of aggregate instances from 2^31 to 2^32 - 1, which ITU-T T.88 Table 15 allows, is read as coded. Both were read as 2^31 - 1
- The lower range line of a code table whose lowest value is `i32::MIN` gives an `InvalidData` error; it gave values wrapped into `i32`

## [0.3.1] - 2026-12-22

### Added
- `Decoder::finish()`: says that the input has ended, and completes every page still open as its end of page segment would

### Fixed
- `decode_embedded()`, `decode_embedded_with_globals()` and their limit-taking forms give the page of a stream without an end of page segment, which ISO 32000-1 7.4.7 requires of JBIG2 data in a PDF. They returned `Ok` with no page
- The same functions fail with `InvalidData` where the stream ends inside a segment while a page is open, and where a page of unknown height still open at the end of the stream has no end of stripe segment after its last region. They returned `Ok` without that page

## [0.3.0] - 2026-12-22

### Added
- Allocation limit for decoding untrusted input
  - `decode_with_limit()`, `decode_embedded_with_limit()` and
    `decode_embedded_with_globals_and_limit()` take a limit in bytes for one
    decode, counted across the page bitmap (striped growth included), every
    generic and text region bitmap, symbol dictionary slots, every symbol
    bitmap a dictionary decodes or copies, each refined symbol instance, the
    symbol ID (IAID) context of each arithmetic-coded text region and
    refinement/aggregate-coded dictionary, the symbol ID table of each
    Huffman-coded text region, each pattern dictionary's
    collective bitmap, pattern slots and patterns, each halftone region's
    bitmap, skip mask, gray-scale bitplanes and gray-scale values, and the
    globals stream. A request that would pass it fails before it allocates.
  - `Decoder::new_with_limit()` and `Decoder::new_embedded_with_limit()`: a
    streaming decoder with the same limit, over its whole life and every page
  - `Decoder::parse_globals_with_limit()`: cached globals parsed under the limit
  - `Jbig2Error::LimitExceeded`
  - `budget::Budget`, and the budget-taking `Jbig2Image::try_new()`,
    `Jbig2Image::try_resize()`, `Page::parse_info_with_budget()`,
    `Page::add_result_with_budget()`, `SymbolDict::try_new()` and
    `PatternDict::try_from_collective()`
- CI job running the library tests on a 32-bit target (i686-unknown-linux-gnu)
- Pattern dictionary (type 16) and immediate halftone region (types 22 and 23) segments are decoded, as ITU-T T.88 6.6, 6.7 and Annex C describe, with arithmetic and MMR coding, the skipping of grid positions that draw nothing (HENABLESKIP) included, and a halftone region finds its pattern dictionary in the stream or in the globals. The decoder skipped them, so their regions were left blank; the halftone regions of pages 1 and 2 of the T.88 Annex H.1 datastream now decode to Figure H.11, and page 2 to Figure H.1. A halftone region that does not refer to exactly one pattern dictionary (T.88 7.3.1), a pattern dictionary that refers to any segment (7.3.1), and an MMR-coded gray-scale bitplane without the EOFB T.88 6.2.6 requires there, are an `InvalidData` error
- Huffman-coded text regions are decoded, as ITU-T T.88 6.4 and 7.4.3 describe, with the standard tables and with refined symbol instances. They were left blank and returned as `Ok`; page 1 of the T.88 Annex H.1 datastream now decodes to Figure H.1. One that selects a user-supplied table is an `UnsupportedFeature` error, since code table segments are not decoded; a table selection T.88 does not permit, a symbol ID table 7.4.3.1.7 cannot decode, and data that ends before the region does are `InvalidData`. The T.88 conformance stream `codeStreamTest1_TT1`, whose symbol ID table differs from Annex H.1's in two bytes, is an `InvalidData` error for that reason, instead of three pages with the text of page 1 blank
- `StoredSegment::pattern_dict`, the decoded pattern dictionary of a stored segment; code that builds a `StoredSegment` with a struct literal sets it

### Changed
- MSRV is 1.78.0 instead of 1.56.0, on which this code did not build
- `Jbig2Error` is `#[non_exhaustive]`: a `match` on it outside this crate needs a wildcard arm
- `Jbig2Image::compose()` takes its offsets as `i64` instead of `i32`: a direct caller passing `i32` values converts them with `i64::from()`
- A bitmap of more than `u32::MAX` bytes is an `InvalidData` error in every decode function, including `decode()`, `decode_embedded()` and `decode_embedded_with_globals()`, instead of wrapping to a smaller buffer. `Jbig2Image::new()`, `Jbig2Image::resize()` and `PatternDict::from_collective()` panic in that case
- Malformed MMR data is an `InvalidData` error instead of a partly decoded region returned as `Ok`: a code word in none of the ITU-T T.6 code tables, an extension code (which T.88 6.2.6 does not allow), a changing element outside the line, or a code no T.6 coder produces: a vertical mode that puts a1 on or left of a0, a pass mode at the end of the line, or a run of length 0 inside a line (a line may still start with a white run of 0, and a horizontal mode whose first run reaches the end of the line still codes a second run of 0). MMR data that ends before the bitmap is complete, even inside a code word, still decodes, with the remaining rows white
- `decode_generic_mmr()` and `decode_halftone_mmr()` count an EOFB after the last row in the bytes they return, so data that follows it starts after it
- `huffman::parse_user_table()` fails with `InvalidData` where the code table's lines run past the end of its data, instead of reading 0-bits past it and returning `Ok`
- `huffman::TABLE_L` has the 14 lines of ITU-T T.88 Table B.12 in the order of T.88 Figure B.1 instead of 15, and the unused lower range line of `TABLE_D`, `TABLE_K`, `TABLE_M` and `TABLE_N` has the RANGELOW T.88 B.2 gives it (one below the table's lowest value) instead of -1. The standard tables decode the same values
- A generic region whose AT pixel lies outside the field ITU-T T.88 Figure 7 allows (on or right of the pixel being decoded in its row, or in a row below it) is an `InvalidData` error instead of being decoded and returned as `Ok`
- `generic::decode_generic_region()` returns `InternalError` when the context slice is shorter than `generic::stats_size()` gives for the template, instead of panicking once a context past the end of the slice came up
- `GenericRegionParams` has an `ext_template` field, read from bit 4 (EXTTEMPLATE) of the generic region segment flags, and `GenericRegionParams::parse()` gives 32 AT flag bytes for template 0 with EXTTEMPLATE. A generic region with template 0 and EXTTEMPLATE is an `UnsupportedFeature` error, instead of being decoded with its AT flags read 24 bytes short to a wrong bitmap returned as `Ok`
- A refinement region whose GRTEMPLATE is above 1, or whose AT pixel RA1 lies outside the field ITU-T T.88 Figure 7 allows, is an `InvalidData` error, and a context slice shorter than `refinement::refinement_stats_size()` gives is an `InternalError`, instead of being decoded and returned as `Ok` or panicking. RA2 may lie anywhere, as T.88 6.3.5.3 allows
- A stream that breaks ITU-T T.88's rules for pages and stripes is an `InvalidData` error instead of being decoded and returned as `Ok`: a page of unknown height that is not striped (with striping information 0 it was decoded as a page 32,767 rows tall) or that has no end of stripe segment; a region segment between a page's last end of stripe and its end of page; an end of stripe segment on a page that is not striped, whose data is not one four-byte value, with an end row on or above the previous one, past the maximum stripe size or outside a page of known height; a region that modifies rows below the end row of the end of stripe that follows it, or on or above the end row of the one before it; a region, end of page or end of stripe segment for a page before its page information segment or after its end of page (a region after the end of page was drawn onto the finished page), or not associated with a page; a page information segment for a page after its end of page; an end of file segment before a page's end of page; an external combination operator above 4, checked before the region is decoded. A second page information segment for a page that is open is ignored. The rules and their clauses are in `docs/map/page-composition.md`
- A page of unknown height starts with no rows instead of the maximum stripe size, grows to the rows its regions modify, and on completion takes the height one past its last end row, as T.88 7.4.9 says; `Page::height` then holds that height. `Page::try_complete()` does this under a budget, and fails with `InvalidData`, leaving the page as it was, where the page has no end row, where a row below the end row has been drawn, where the end row is `u32::MAX`, or where the bitmap of that height would pass `u32::MAX` bytes, and as `Jbig2Image::try_resize()` does; `Page::complete()` panics in those cases
- `Page::end_row` is an `Option<u32>`, `None` until an end row is set, instead of a `u32` that was 0 both before the first end of stripe and after an end row of 0: code that reads it takes the `Option`
- Once `Decoder::write()` has returned an error, every later call returns that same error and decodes nothing more, instead of going on with the bytes after the failed segment. Pages completed before the error can still be taken
- A symbol dictionary the decoder does not decode is an `UnsupportedFeature` error instead of `Ok` with empty symbols: an arithmetic-coded one that reuses the coding contexts of the dictionary it refers to, a Huffman-coded one with refinement/aggregate coding, and one that selects a user-supplied Huffman table
- A symbol dictionary that ITU-T T.88 6.5 and 7.4.2 cannot decode is an `InvalidData` error: data shorter than its header (the segment was skipped), a Huffman table selection T.88 does not permit, flags bit 8 set in a Huffman-coded dictionary without refinement/aggregate coding, an out-of-band value where a number is coded, a negative height or width, more symbols than SDNUMNEWSYMS, an aggregation of fewer than one instance, a symbol ID that names no symbol decoded so far, a Huffman collective bitmap past the end of the data, an export run past the last symbol, or a number of exported symbols other than SDNUMEXSYMS. More export runs than SDNUMINSYMS + SDNUMNEWSYMS + 1, and more height classes than SDNUMNEWSYMS + 1, are `InvalidData` too, which T.88 does not say: without these limits a truncated Huffman dictionary decoded export runs of 0, and truncated arithmetic data decoded height classes of no symbol, without end. A height class of no symbol is decoded as T.88 6.5.5 says
- A text region that T.88 6.4 cannot decode is an `InvalidData` error instead of `Ok`: data shorter than its header (the segment was skipped), a symbol ID that names no symbol of the dictionaries it refers to, more symbol instances than SBNUMINSTANCES, a negative symbol instance T (CURT), a refinement indicator other than 0 or 1, or a refined instance of negative size. A text region that refers to no dictionary is decoded too, so one whose data part is empty fails with the `InvalidData` error empty arithmetic-coded data gives
- The T.88 conformance streams `codeStreamTest1_TT2` to `TT5`, `TT7` and `codeStreamTest2_TT6` are `InvalidData` errors instead of `Ok` pages with blank text regions: their text regions refer to no dictionary, and their dictionaries do not decode by T.88 (`docs/map/symbol-dictionary-decoding.md`)
- `halftone::decode_halftone_region()` fails with `InvalidData` when a gray-scale value at any grid position is at or above the number of patterns, which ITU-T T.88 6.6.5.2 gives no pattern for, instead of drawing the last pattern (or, with no pattern at all, drawing nothing), and when `gray_vals` holds fewer than HGW columns of HGH values, instead of drawing pattern 0 where a value is missing; it no longer skips the grid positions whose pattern falls outside the region when HENABLESKIP is set, as 6.6.5.2 draws every position; a refused region leaves the bitmap as it was
- `halftone::decode_halftone_region()` fills the region with 0 before drawing when HDEFPIXEL is 0, as ITU-T T.88 6.6.5 step 1 says, instead of keeping what the bitmap held
- `halftone::HalftoneRegionParams::parse()` returns a `Result` instead of an `Option`: data shorter than its 21 bytes, and a combination operator (HCOMBOP) above 4, which ITU-T T.88 7.4.5.1.1 does not define, are `InvalidData` (HCOMBOP 5 to 7 was read as OR), and so is HMMR 1 with an HTEMPLATE other than 0 or with HENABLESKIP 1, which 7.4.5.1.1 forbids
- `halftone::PatternDictParams::parse()` returns a `Result` instead of an `Option`: data shorter than its 7 bytes, an HDPW or HDPH of 0 (ITU-T T.88 7.4.4.1.2, 7.4.4.1.3), an HDTEMPLATE other than 0 with HDMMR 1, and a reserved flags bit 3 to 7 set (7.4.4.1.1) are `InvalidData`
- An extension segment whose Necessary bit is set is an `UnsupportedFeature` error instead of being skipped, as ITU-T T.88 7.4.14 says a decoder that cannot parse its type cannot decode the page; one shorter than its four-byte extension type, or with the Necessary bit set and the Reserved bit clear (7.4.14), is `InvalidData`
- A region segment the decoder does not decode is an `UnsupportedFeature` error instead of being skipped and its page returned as `Ok` without it: the intermediate text, halftone and generic refinement regions (types 4, 20 and 40) and the immediate generic refinement regions (types 42 and 43). `decode()` and the other one-shot functions then return no page of that stream; a `Decoder` still gives the pages completed before the segment. Profile segments (type 52), code table segments (type 53) and extension segments not marked necessary are still skipped
- A segment of a type ITU-T T.88 7.3 reserves is an `InvalidData` error instead of being skipped
- `TextRegionParams::parse()` reads the refinement AT flags (SBRAT) of a Huffman-coded text region with SBREFINE 1 and SBRTEMPLATE 0, as ITU-T T.88 7.4.3.1.3 says they are there, instead of reading SBNUMINSTANCES from their place
- `text::decode_text_region()` decodes the refinement of a symbol instance marked for it, the strip's closing out-of-band value and the first STRIPT value, and fails with `InvalidData` in the cases above

### Fixed
- An immediate generic region segment with a data length of `0xFFFFFFFF` is read to its end sequence and row count, as ITU-T T.88 7.2.7 says, and its bitmap holds the rows the row count gives (7.4.6.4); it took every byte buffered when the segment was read, so a stream that follows T.88 decoded to `Ok` with no page, and the result depended on how the input was split across `Decoder::write()` calls. A row count above the region's height, an MMR-coded one without the EOFB T.88 6.2.6 requires there, and a data length of `0xFFFFFFFF` on any other segment type, are an `InvalidData` error
- A segment header with the long form of the referred-to segment count reads ceil((count + 1) / 8) retention bytes, as T.88 7.2.4 gives; it read one byte too few for every count but 7, 15, 23 and so on (where count + 1 is a multiple of 8), shifting the referred-to numbers, page association and data length. The short form's counts 5 and 6, which 7.2.4 does not allow, are an `InvalidData` error
- The row stride no longer overflows for widths above `u32::MAX - 7`
- Text regions and symbol dictionaries borrow the symbol dictionaries they refer to instead of copying one per reference, so a segment that names the same dictionary many times no longer multiplies its memory
- A symbol count summed over a segment's referred-to dictionaries that passes `u32::MAX` is an `InvalidData` error instead of an overflow
- Symbol dictionary or pattern slots of more than `isize::MAX` bytes, which a 32-bit target can reach, are an `InvalidData` error in the decode functions, `SymbolDict::try_new()` and `PatternDict::try_from_collective()` instead of a "capacity overflow" panic
- A generic region segment shorter than its fixed header and adaptive template bytes is an `InvalidData` error instead of a panic
- The published crate includes `tests/fixtures/`, so `cargo test` and the Quick Start doc example compile and pass in the unpacked package
- Arithmetic-coded data that ends without a marker code decodes as ITU-T T.88 describes for data that ends at one: the decoder reads the end of the data as the marker code and is fed 1-bits from there (T.88 E.3.4), where it was fed 0-bits before. Data trimmed as T.88 E.2.10 allows now decodes as the encoder meant
- A region whose x or y is above `i32::MAX` is clipped away instead of being drawn at the wrong place on a page of known height, and a region at x or y `0x8000_0000` no longer panics in a debug build; on a page of unknown height such a region is an `InvalidData` error (see *Changed*). `Jbig2Image::compose()` no longer panics at any offset
- MMR decoding reads every run code of the ITU-T T.6 code tables as T.6 defines it. Of the 208 run codes, counting the make-up codes both colours share once per colour, 79 were rejected with "invalid MMR run code", every white make-up code from 704 up among them, and 42 decoded without an error to a run of the wrong length, so the T.88 conformance stream `F01_200_TT9` failed to decode. The generic region on page 1 of the T.88 Annex H.1 datastream decoded to a wrong bitmap; it now decodes to the bitmap of its arithmetic-coded twin on page 2, as Annex H.1 says it should
- The `huffman` module no longer panics or runs without end on tables and data it can be given: a prefix length above 16 decodes (it panicked), a table without its lower and upper range lines or with a range length above 32 is an `InvalidData` error from `build_table()` and `parse_user_table()` (they panicked, and `parse_user_table()` did not finish in a release build), a code table whose lowest value is `i32::MIN` reads, `HuffmanState::get_bits()` takes 0 and more than 32 bits, and a decoded value past the `i32` range wraps in a debug build as it did in a release build
- `huffman::parse_user_table()` ends a code table's lines once a line's range reaches past `i32::MAX`, as ITU-T T.88 B.2 step 5 says, instead of panicking in a debug build and, in a release build, wrapping and reading more lines
- A generic region with template 2 or 3 and its AT pixel away from its nominal place decoded to a wrong bitmap: the pattern dictionary bitmap of T.88 Annex H.1 (segment 12, template 3, A1 at (-4, 0)) came out with its last three rows wrong, and now decodes to Figure H.7. Generic region decoding was rewritten from T.88 6.2.5
- A generic region with typical prediction (TPGDON) decoded differently from what an encoder following T.88 6.2.5 and E.2 writes: with every template where pixels fall in the context SLTP is decoded in, and with templates 1 to 3 in other regions too (of 200 random regions each, 3, 140 and 135)
- A refinement region with typical prediction (TPGRON) and template 1 decoded differently from what ITU-T T.88 6.3.5.6 gives (of 2,000 random regions up to 30x10, 212), and was returned as `Ok`. Refinement region decoding was rewritten from T.88 6.3
- `refinement::decode_refinement_region()` takes reference offsets up to the ends of `i32` instead of panicking with an overflow in a debug build
- A halftone pattern whose grid position is beyond the `i32` range is clipped instead of wrapping to another place
- The README no longer lists refinement, code table, intermediate text region and intermediate halftone region segments as supported: the decoder does not decode them
- The README lists profile (type 52) and extension (type 62) segments as skipped instead of parsed, as the decoder reads past them (an extension marked necessary aside, see *Changed*), and lists intermediate generic region (type 36) and color palette (type 54) segments, which are an `UnsupportedFeature` error
- Each segment goes to the page its page association names. Every region was drawn on the page of the last page information segment, so a stream whose pages interleave drew one page's regions on another
- A page of unknown height took the height of the rows its regions reached, or of its first stripe, instead of one past its last end row: an end row of 1 under a maximum stripe size of 4 gave 4 rows instead of 2, and end rows 3 and 7 with no region gave 4 rows instead of 8
- A streaming decoder no longer keeps the bytes written after an end of file segment
- Symbol dictionaries are decoded, as ITU-T T.88 6.5 describes, with arithmetic coding (direct and refinement/aggregate) and with Huffman coding and the standard tables. A dictionary held SDNUMNEWSYMS empty slots, so text regions drew nothing. Page 3 of the T.88 Annex H.1 datastream now decodes to Figure H.5, and the text region of page 2 to the same figure
- Text regions decode as ITU-T T.88 6.4 describes: the first STRIPT value was not read, a strip that held the last instance was ended without its out-of-band value, and a symbol instance marked for refinement was placed unrefined. Text region decoding was rewritten from T.88 6.4

## [0.2.0] - 2026-03-20

### Added
- Global segment support for PDF JBIG2 streams
  - `Decoder::set_globals()` — load raw global data
  - `Decoder::parse_globals()` — parse and cache for reuse
  - `Decoder::set_global_segments()` — apply cached globals
  - `decode_embedded_with_globals()` convenience function
- `StoredSegment` re-exported for advanced caching use cases
- `Default` impls for `Decoder`, `Page`, `ArithIntCtx`

### Changed
- Symbol dictionary and text region decoding now resolve referred segments from both local and global stores

### Fixed
- Clippy warnings: unnecessary casts, identity ops, needless range loops
- Removed unused `MmrCtx::peek()` method
- Removed redundant `embedded` field from `Decoder`

## [0.1.2] - 2026-03-20

### Added
- GitHub Actions CI (check, test, fmt, clippy, no_std, MSRV)
- MSRV (Minimum Supported Rust Version) set to 1.56.0

### Changed
- License changed from Apache-2.0 to dual MIT OR Apache-2.0

## [0.1.1] - 2026-03-19

### Fixed
- Corrected license identifier in Cargo.toml (`MIT OR Apache-2.0`)

## [0.1.0] - 2026-03-19

### Added
- Initial release
- Full JBIG2 decoder (ITU T.88) with arithmetic and MMR coding
- Generic Region decoding (Templates 0-3 with TPGD)
- Text Region decoding (arithmetic, all REFCORNER modes, TRANSPOSED)
- Halftone Region decoding with pattern dictionaries
- Refinement Region decoding (Templates 0-1 with TPGRON)
- Symbol Dictionary management (create, concat, export)
- MMR (CCITT Group 4) decoder
- Huffman decoder with 15 standard tables + user-defined tables
- QM arithmetic decoder with integer and IAID contexts
- Streaming decoder API (`Decoder::write` / `Decoder::page`)
- One-shot API (`decode()` / `decode_embedded()`)
- `Page` struct with `get_pixel()` accessor
- File header parsing (Sequential, Random-access, Embedded modes)
- Segment header parsing with 22 segment types
- Page management with stripe support
- `no_std` support via `alloc` crate
- Criterion benchmarks (annex-h decode ~26µs)
