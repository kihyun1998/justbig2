use super::generic::rows;
use super::refinement::image;
use super::symbol_dict::Coder;
use crate::arith::ArithState;
use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::huffman::HuffmanState;
use crate::image::{ComposeOp, Jbig2Image};
use crate::refinement::RefinementRegionParams;
use crate::symbol_dict::{SymbolDict, SymbolTable};
use crate::text::{
    decode_text_region, decode_text_region_within, symbol_id_code_lengths, RefCorner,
    TextRegionParams,
};

use super::api::page_rows;
use super::arith::{MqEncoder, TEST_STREAM};
use super::budget::{
    embedded, end_of_page, is_invalid_data, lists_and_the_page_given, page_info,
    references_to_dictionaries, region_info, segment,
};
use super::huffman::range_line;
use super::mmr::pack;
use super::symbol_dict::{segment_data, template_0, with_budget, TEMPLATE_0_AT};
use super::work::{text_data, TOP_LEFT};
use crate::{decode_embedded, decode_embedded_with_limit};

fn make_dict_with_glyphs() -> SymbolDict {
    let mut dict = SymbolDict::new(4);
    for i in 0..4 {
        let mut g = Jbig2Image::new(4, 6);
        // Each glyph has a distinct pattern
        g.set_pixel(i, 0, 1);
        dict.set_glyph(i, g);
    }
    dict
}

fn make_default_params(n_instances: u32) -> TextRegionParams {
    TextRegionParams {
        sbhuff: false,
        sbrefine: false,
        sbdefpixel: false,
        sbcombop: ComposeOp::Or,
        transposed: false,
        refcorner: RefCorner::TopLeft,
        sbdsoffset: 0,
        sbnuminstances: n_instances,
        logsbstrips: 0,
        sbstrips: 1,
        sbrtemplate: 0,
        sbrat: [0; 4],
    }
}

// --- Step 9.1: 파라미터 파싱 ---

#[test]
fn parse_params() {
    // flags: SBHUFF=0, SBREFINE=0, LOGSBSTRIPS=0, REFCORNER=TOPLEFT(1),
    //        TRANSPOSED=0, SBCOMBOP=OR(0), SBDEFPIXEL=0, SBDSOFFSET=0, SBRTEMPLATE=0
    // = 0b0_00000_0_00_0_0_01_00_0_0 = 0x0010
    let mut data = vec![0x00, 0x10];
    // No huffman flags, no sbrat
    // SBNUMINSTANCES = 5
    data.extend_from_slice(&5u32.to_be_bytes());

    let (params, consumed) = TextRegionParams::parse(&data).unwrap();
    assert!(!params.sbhuff);
    assert!(!params.sbrefine);
    assert_eq!(params.refcorner, RefCorner::TopLeft);
    assert!(!params.transposed);
    assert_eq!(params.sbnuminstances, 5);
    assert_eq!(consumed, 6); // 2 flags + 4 instances
}

#[test]
fn parse_params_transposed() {
    // TRANSPOSED=1 (bit 6), REFCORNER=BOTTOMRIGHT(3, bits 4-5)
    // Byte layout: flags[0] = high byte, flags[1] = low byte (big-endian)
    // bit 6 = TRANSPOSED, bits 4-5 = REFCORNER=3
    // low byte: 0b0_1_11_00_0_0 = 0x70
    let mut data = vec![0x00, 0x70];
    data.extend_from_slice(&1u32.to_be_bytes());

    let (params, _) = TextRegionParams::parse(&data).unwrap();
    assert!(params.transposed);
    assert_eq!(params.refcorner, RefCorner::TopRight);
}

#[test]
fn parse_params_with_refinement() {
    // SBREFINE=1, SBRTEMPLATE=0 → need 4 bytes sbrat
    // flags: 0b0_00000_0_00_0_0_01_00_1_0 = 0x0012
    let mut data = vec![0x00, 0x12];
    // sbrat
    data.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    // SBNUMINSTANCES
    data.extend_from_slice(&2u32.to_be_bytes());

    let (params, consumed) = TextRegionParams::parse(&data).unwrap();
    assert!(params.sbrefine);
    assert_eq!(params.sbrat[0], -1);
    assert_eq!(consumed, 2 + 4 + 4);
}

// --- Step 9.2: 산술 코딩 텍스트 디코딩 ---

const SYMBOL_A: [&str; 2] = ["#.#", "##."];
const SYMBOL_B: [&str; 4] = ["#.", "##", "..", "#."];

fn symbols_a_and_b() -> SymbolDict {
    let mut dict = SymbolDict::new(2);
    dict.set_glyph(0, image(&SYMBOL_A));
    dict.set_glyph(1, image(&SYMBOL_B));
    dict
}

fn decode(params: &TextRegionParams, data: &[u8], dicts: &[&SymbolDict]) -> Result<Jbig2Image> {
    let sbnumsyms = dicts.iter().map(|d| d.n_symbols()).sum();
    let mut state = ArithState::new(data).unwrap();
    let mut region = Jbig2Image::new(16, 12);
    region.clear(1);
    decode_text_region(params, &mut state, &mut region, dicts, sbnumsyms)?;
    Ok(region)
}

fn drawn(params: &TextRegionParams, placed: &[(&Jbig2Image, i64, i64)]) -> Vec<String> {
    let mut region = Jbig2Image::new(16, 12);
    region.clear(u8::from(params.sbdefpixel));
    for &(symbol, x, y) in placed {
        region.compose(symbol, x, y, params.sbcombop).unwrap();
    }
    rows(&region)
}

fn a_then_b(coder: &mut Coder, refine: bool) -> &mut Coder {
    coder.int("IADT", Some(-2)).int("IADT", Some(3));
    coder.int("IAFS", Some(3)).id(0);
    if refine {
        coder.int("IARI", Some(0));
    }
    coder.int("IADS", Some(1)).id(1);
    if refine {
        coder.int("IARI", Some(0));
    }
    coder.int("IADS", None)
}

#[test]
fn every_reference_corner_places_symbols_as_6_4_5_says() {
    let dict = symbols_a_and_b();
    let (a, b) = (image(&SYMBOL_A), image(&SYMBOL_B));
    let mut coder = Coder::new(1);
    a_then_b(&mut coder, false);
    let data = coder.finish();
    let cases = [
        (false, RefCorner::TopLeft, [(3, 5), (6, 5)]),
        (false, RefCorner::TopRight, [(3, 5), (6, 5)]),
        (false, RefCorner::BottomLeft, [(3, 4), (6, 2)]),
        (false, RefCorner::BottomRight, [(3, 4), (6, 2)]),
        (true, RefCorner::TopLeft, [(5, 3), (5, 5)]),
        (true, RefCorner::TopRight, [(3, 3), (4, 5)]),
        (true, RefCorner::BottomLeft, [(5, 3), (5, 5)]),
        (true, RefCorner::BottomRight, [(3, 3), (4, 5)]),
    ];
    for (transposed, refcorner, [(ax, ay), (bx, by)]) in cases {
        let mut params = make_default_params(2);
        params.transposed = transposed;
        params.refcorner = refcorner;
        let region = decode(&params, &data, &[&dict]).unwrap();
        assert_eq!(
            rows(&region),
            drawn(&params, &[(&a, ax, ay), (&b, bx, by)]),
            "transposed {transposed}, {refcorner:?}"
        );
    }
}

#[test]
fn sbdsoffset_and_the_symbol_widths_move_cur_s() {
    let dict = symbols_a_and_b();
    let mut coder = Coder::new(1);
    a_then_b(&mut coder, false);
    let mut params = make_default_params(2);
    params.sbdsoffset = 2;
    let region = decode(&params, &coder.finish(), &[&dict]).unwrap();
    let (a, b) = (image(&SYMBOL_A), image(&SYMBOL_B));
    assert_eq!(rows(&region), drawn(&params, &[(&a, 3, 5), (&b, 8, 5)]));
}

#[test]
fn strips_of_several_rows_take_cur_t_and_firsts_carries_over() {
    let dict = symbols_a_and_b();
    let mut coder = Coder::new(1);
    coder.int("IADT", Some(-1));
    coder
        .int("IADT", Some(1))
        .int("IAFS", Some(4))
        .int("IAIT", Some(1))
        .id(0);
    coder.int("IADS", None);
    coder
        .int("IADT", Some(2))
        .int("IAFS", Some(-3))
        .int("IAIT", Some(0))
        .id(1);
    coder.int("IADS", None);
    let mut params = make_default_params(2);
    params.logsbstrips = 1;
    params.sbstrips = 2;
    let region = decode(&params, &coder.finish(), &[&dict]).unwrap();
    let (a, b) = (image(&SYMBOL_A), image(&SYMBOL_B));
    assert_eq!(rows(&region), drawn(&params, &[(&a, 4, 5), (&b, 1, 8)]));
}

#[test]
fn symbol_ids_run_across_the_dictionaries_in_order() {
    let mut first = SymbolDict::new(1);
    first.set_glyph(0, image(&SYMBOL_A));
    let mut second = SymbolDict::new(1);
    second.set_glyph(0, image(&SYMBOL_B));
    let mut coder = Coder::new(1);
    coder.int("IADT", Some(0)).int("IADT", Some(0));
    coder.int("IAFS", Some(0)).id(1).int("IADS", None);
    let params = make_default_params(1);
    let region = decode(&params, &coder.finish(), &[&first, &second]).unwrap();
    assert_eq!(rows(&region), drawn(&params, &[(&image(&SYMBOL_B), 0, 0)]));
}

#[test]
fn a_refined_instance_is_decoded_against_its_symbol_as_table_12_says() {
    let mut dict = symbols_a_and_b();
    let b = image(&["#.##.", "##..#", "..##.", "#...#", ".###."]);
    dict = SymbolDict::cat(&[&dict, &{
        let mut c = SymbolDict::new(1);
        c.set_glyph(0, b.clone());
        c
    }]);
    let refined = image(&["##.#", "###.", "...#", "#..."]);
    let (rdw, rdh, rdx, rdy) = (-1, -1, 2, 1);
    let mut coder = Coder::new(2);
    coder.int("IADT", Some(0)).int("IADT", Some(2));
    coder.int("IAFS", Some(1)).id(2).int("IARI", Some(1));
    coder.int("IARDW", Some(rdw)).int("IARDH", Some(rdh));
    coder.int("IARDX", Some(rdx)).int("IARDY", Some(rdy));
    coder.refine(
        &RefinementRegionParams {
            gr_template: 1,
            reference: b.clone(),
            reference_dx: rdw.div_euclid(2) + rdx,
            reference_dy: rdh.div_euclid(2) + rdy,
            tpgron: false,
            grat: [0; 4],
        },
        &refined,
    );
    coder.int("IADS", Some(0)).id(0).int("IARI", Some(0));
    coder.int("IADS", None);
    let mut params = make_default_params(2);
    params.sbrefine = true;
    params.sbrtemplate = 1;
    let region = decode(&params, &coder.finish(), &[&dict]).unwrap();
    let a = image(&SYMBOL_A);
    assert_eq!(
        rows(&region),
        drawn(&params, &[(&refined, 1, 2), (&a, 4, 2)])
    );
}

#[test]
fn zero_instances_read_only_the_initial_stript() {
    let dict = symbols_a_and_b();
    let mut coder = Coder::new(1);
    coder.int("IADT", Some(7));
    let region = decode(&make_default_params(0), &coder.finish(), &[&dict]).unwrap();
    assert!(
        region.data.iter().all(|&b| b == 0),
        "cleared to SBDEFPIXEL 0"
    );
}

fn is_invalid(result: Result<Jbig2Image>) -> bool {
    matches!(result, Err(Jbig2Error::InvalidData(_)))
}

#[test]
fn more_instances_than_sbnuminstances_is_invalid_data() {
    let dict = symbols_a_and_b();
    let mut coder = Coder::new(1);
    a_then_b(&mut coder, false);
    let result = decode(&make_default_params(1), &coder.finish(), &[&dict]);
    assert!(
        matches!(&result, Err(Jbig2Error::InvalidData(m)) if m.contains("SBNUMINSTANCES")),
        "{:?}",
        result.err()
    );
}

#[test]
fn a_symbol_id_past_sbnumsyms_or_an_empty_slot_is_invalid_data() {
    let mut dict = SymbolDict::new(2);
    dict.set_glyph(0, image(&SYMBOL_A));
    let mut coder = Coder::new(1);
    coder
        .int("IADT", Some(0))
        .int("IADT", Some(0))
        .int("IAFS", Some(0))
        .id(1);
    coder.int("IADS", None);
    let data = coder.finish();
    assert!(
        is_invalid(decode(&make_default_params(1), &data, &[&dict])),
        "empty slot"
    );

    let mut four = SymbolDict::new(4);
    for id in 0..4 {
        four.set_glyph(id, image(&SYMBOL_A));
    }
    let mut coder = Coder::new(2);
    coder
        .int("IADT", Some(0))
        .int("IADT", Some(0))
        .int("IAFS", Some(0))
        .id(3);
    coder.int("IADS", None);
    let data = coder.finish();
    let mut state = ArithState::new(&data).unwrap();
    let mut region = Jbig2Image::new(16, 12);
    let three_symbols = decode_text_region(
        &make_default_params(1),
        &mut state,
        &mut region,
        &[&four],
        3,
    );
    assert!(
        matches!(three_symbols, Err(Jbig2Error::InvalidData(_))),
        "past SBNUMSYMS"
    );
}

#[test]
fn a_cur_t_outside_its_3_bits_is_invalid_data() {
    let dict = symbols_a_and_b();
    let instance_at = |curt, logsbstrips| {
        let mut coder = Coder::new(1);
        coder.int("IADT", Some(0)).int("IADT", Some(0));
        coder
            .int("IAFS", Some(4))
            .int("IAIT", Some(curt))
            .id(0)
            .int("IADS", None);
        let mut params = make_default_params(1);
        params.logsbstrips = logsbstrips;
        params.sbstrips = 1 << logsbstrips;
        decode(&params, &coder.finish(), &[&dict])
    };
    let a = image(&SYMBOL_A);
    for logsbstrips in [1, 3] {
        for curt in [0, 7] {
            let region = instance_at(curt, logsbstrips).unwrap();
            let a_there = drawn(&make_default_params(1), &[(&a, 4, i64::from(curt))]);
            assert_eq!(rows(&region), a_there, "CURT {curt}");
        }
        for curt in [i32::MIN, -1, 8, i32::MAX] {
            let result = instance_at(curt, logsbstrips);
            assert!(
                matches!(&result, Err(Jbig2Error::InvalidData(m)) if m.contains("CURT")),
                "CURT {curt}: {:?}",
                result.err()
            );
        }
    }
}

#[test]
fn a_refinement_indicator_other_than_0_or_1_is_invalid_data() {
    let dict = symbols_a_and_b();
    let mut coder = Coder::new(1);
    coder
        .int("IADT", Some(0))
        .int("IADT", Some(0))
        .int("IAFS", Some(0))
        .id(0);
    coder.int("IARI", Some(2)).int("IADS", None);
    let mut params = make_default_params(1);
    params.sbrefine = true;
    assert!(is_invalid(decode(&params, &coder.finish(), &[&dict])));
}

#[test]
fn a_refined_instance_of_negative_size_is_invalid_data() {
    let dict = symbols_a_and_b();
    let mut coder = Coder::new(1);
    coder
        .int("IADT", Some(0))
        .int("IADT", Some(0))
        .int("IAFS", Some(0))
        .id(0);
    coder
        .int("IARI", Some(1))
        .int("IARDW", Some(-4))
        .int("IARDH", Some(0));
    coder
        .int("IARDX", Some(0))
        .int("IARDY", Some(0))
        .int("IADS", None);
    let mut params = make_default_params(1);
    params.sbrefine = true;
    params.sbrtemplate = 1;
    assert!(is_invalid(decode(&params, &coder.finish(), &[&dict])));
}

#[test]
fn an_out_of_band_value_where_a_number_is_coded_is_invalid_data() {
    let dict = symbols_a_and_b();
    let mut coder = Coder::new(1);
    coder.int("IADT", None);
    assert!(is_invalid(decode(
        &make_default_params(1),
        &coder.finish(),
        &[&dict]
    )));
}

// --- Step 9.3: 허프만 텍스트 (unsupported, returns error) ---

#[test]
fn decode_huffman_returns_unsupported() {
    let dict = make_dict_with_glyphs();
    let mut params = make_default_params(1);
    params.sbhuff = true;

    let mut state = ArithState::new(TEST_STREAM).unwrap();
    let mut image = Jbig2Image::new(8, 8);

    let result = decode_text_region(&params, &mut state, &mut image, &[&dict], 4);
    assert!(matches!(result, Err(Jbig2Error::UnsupportedFeature(_))));
}

#[test]
fn the_iaid_context_and_each_refined_bitmap_are_charged() {
    let dict = symbols_a_and_b();
    let mut coder = Coder::new(1);
    coder.int("IADT", Some(0)).int("IADT", Some(0));
    coder.int("IAFS", Some(0)).id(0).int("IARI", Some(1));
    coder.int("IARDW", Some(2)).int("IARDH", Some(1));
    coder.int("IARDX", Some(0)).int("IARDY", Some(0));
    let reference = image(&SYMBOL_A);
    let refined = image(&["##..#", "#.#..", "..###"]);
    coder.refine(
        &RefinementRegionParams {
            gr_template: 1,
            reference,
            reference_dx: 1,
            reference_dy: 0,
            tpgron: false,
            grat: [0; 4],
        },
        &refined,
    );
    coder.int("IADS", None);
    let data = coder.finish();
    let mut params = make_default_params(1);
    params.sbrefine = true;
    params.sbrtemplate = 1;

    let limit = 1 << 20;
    let mut budget = Budget::new(limit);
    let mut state = ArithState::new(&data).unwrap();
    let mut region = Jbig2Image::new(16, 12);
    decode_text_region_within(
        &params,
        &mut state,
        &mut region,
        &SymbolTable::new(&[&dict]),
        2,
        &mut with_budget(&mut budget),
    )
    .unwrap();
    let iaid_of_2_symbols = 2;
    let refined_5x3 = 3;
    assert_eq!(
        limit - budget.remaining().unwrap(),
        iaid_of_2_symbols + refined_5x3
    );
}

// --- Huffman-coded text regions, through the decoder ---

const HUFFMAN_TOP_LEFT: u16 = 0x0011;
pub(super) const REFINE: u16 = 0x0002;
const TEMPLATE_1: u16 = 0x8000;

const STRIPT_MINUS_1: &str = "0";
const DELTA_T_1: &str = "0";
const FIRST_S_3: &str = "000000011";
const DELTA_S_1: &str = "001";
const END_OF_STRIP: &str = "01";
const ID_A: &str = "0";
const ID_B: &str = "1";

pub(super) fn dictionary_of(symbols: &[Jbig2Image]) -> Vec<u8> {
    let mut coder = Coder::new(0);
    let mut height = 0;
    for symbol in symbols {
        coder.int("IADH", Some(symbol.height as i32 - height));
        coder.int("IADW", Some(symbol.width as i32));
        coder.generic(&template_0(), symbol).int("IADW", None);
        height = symbol.height as i32;
    }
    let n = symbols.len() as u32;
    coder.int("IAEX", Some(0)).int("IAEX", Some(n as i32));
    segment(
        1,
        0,
        &[],
        &segment_data(0, &TEMPLATE_0_AT, n, n, &coder.finish()),
    )
}

fn symbol_id_table(runcode_lengths: &[(usize, u8)], runcodes: &[&str]) -> Vec<u8> {
    let mut lengths = [0u8; 35];
    for &(runcode, length) in runcode_lengths {
        lengths[runcode] = length;
    }
    let lengths: String = lengths.iter().map(|l| format!("{l:04b}")).collect();
    pack(&[&[lengths.as_str()][..], runcodes].concat())
}

fn every_symbol_of_length_1(n: usize) -> Vec<u8> {
    symbol_id_table(&[(1, 1)], &vec!["0"; n])
}

fn huffman_region(
    flags: u16,
    huffman_flags: u16,
    sbrat: &[i8],
    instances: u32,
    parts: &[&[u8]],
) -> Vec<u8> {
    let mut data = region_info(16, 12, 0, 0);
    data.extend_from_slice(&flags.to_be_bytes());
    data.extend_from_slice(&huffman_flags.to_be_bytes());
    data.extend(sbrat.iter().map(|&at| at as u8));
    data.extend_from_slice(&instances.to_be_bytes());
    data.extend_from_slice(&parts.concat());
    data
}

fn page_with(symbols: &[Jbig2Image], region: &[u8]) -> [Vec<u8>; 4] {
    [
        page_info(16, 12, 0),
        dictionary_of(symbols),
        segment(2, 6, &[1], region),
        end_of_page(3),
    ]
}

fn drawn_by_the_decoder(symbols: &[Jbig2Image], region: &[u8]) -> Result<Vec<String>> {
    decode_embedded(&embedded(&page_with(symbols, region)))
        .map(|pages| page_rows(&pages[0], (0, 0), (16, 12)))
}

fn a_and_b() -> [Jbig2Image; 2] {
    [image(&SYMBOL_A), image(&SYMBOL_B)]
}

fn a_then_b_region(flags: u16, huffman_flags: u16) -> Vec<u8> {
    let text = pack(&[
        STRIPT_MINUS_1,
        DELTA_T_1,
        FIRST_S_3,
        ID_A,
        DELTA_S_1,
        ID_B,
        END_OF_STRIP,
    ]);
    huffman_region(
        flags,
        huffman_flags,
        &[],
        2,
        &[&every_symbol_of_length_1(2), &text],
    )
}

#[test]
fn a_huffman_region_of_one_symbol_reads_its_one_line_symbol_id_table() {
    let a = image(&SYMBOL_A);
    let text = pack(&[
        STRIPT_MINUS_1,
        DELTA_T_1,
        FIRST_S_3,
        ID_A,
        DELTA_S_1,
        ID_A,
        END_OF_STRIP,
    ]);
    let table = every_symbol_of_length_1(1);
    let region = huffman_region(HUFFMAN_TOP_LEFT, 0, &[], 2, &[&table, &text]);
    assert_eq!(
        drawn_by_the_decoder(core::slice::from_ref(&a), &region),
        Ok(drawn(&make_default_params(2), &[(&a, 3, 0), (&a, 6, 0)]))
    );
}

#[test]
fn each_table_selection_reads_the_codes_annex_b_prints_for_that_table() {
    let (fs, ds, dt) = (0, 2, 4);
    let cases = [
        ("B.6, B.8, B.11", 0, ["101", FIRST_S_3, DELTA_S_1, "01"], 2),
        ("B.7", 1 << fs, ["101", "101100011", DELTA_S_1, "01"], 2),
        ("B.9", 1 << ds, ["101", FIRST_S_3, "0110", "00"], 2),
        ("B.10", 2 << ds, ["101", FIRST_S_3, "0011", "10"], 2),
        ("B.12", 1 << dt, ["10", FIRST_S_3, DELTA_S_1, "01"], 1),
        ("B.13", 2 << dt, ["101000", FIRST_S_3, DELTA_S_1, "01"], 6),
    ];
    let [a, b] = a_and_b();
    for (tables, huffman_flags, [delta_t, first_s, delta_s, oob], y) in cases {
        let text = pack(&[STRIPT_MINUS_1, delta_t, first_s, ID_A, delta_s, ID_B, oob]);
        let table = every_symbol_of_length_1(2);
        let region = huffman_region(HUFFMAN_TOP_LEFT, huffman_flags, &[], 2, &[&table, &text]);
        assert_eq!(
            drawn_by_the_decoder(&a_and_b(), &region),
            Ok(drawn(&make_default_params(2), &[(&a, 3, y), (&b, 6, y)])),
            "{tables}"
        );
    }
}

struct Refined {
    deltas: [i32; 4],
    bitmap: Jbig2Image,
}

fn two_refinements_of_b() -> [Refined; 2] {
    [
        Refined {
            deltas: [1, -1, 0, 1],
            bitmap: image(&["##.", "#.#", ".##"]),
        },
        Refined {
            deltas: [-1, 1, 1, -1],
            bitmap: image(&["#", ".", "#", "#", "."]),
        },
    ]
}

fn refined_region(
    flags: u16,
    sbrat: [i8; 4],
    huffman_flags: u16,
    codes: [[&str; 4]; 2],
) -> Vec<u8> {
    let b = image(&SYMBOL_B);
    let template = (flags >> 15) as u8;
    let mut contexts = vec![0; crate::refinement::refinement_stats_size(template)];
    let mut parts = vec![every_symbol_of_length_1(2)];
    let mut before = vec![STRIPT_MINUS_1, DELTA_T_1, FIRST_S_3, ID_A, "0", DELTA_S_1];
    for (Refined { deltas, bitmap }, codes) in two_refinements_of_b().iter().zip(codes) {
        let [rdw, rdh, rdx, rdy] = *deltas;
        let mut encoder = MqEncoder::new();
        super::refinement::encode_into(
            &mut encoder,
            &mut contexts,
            &RefinementRegionParams {
                gr_template: template,
                reference: b.clone(),
                reference_dx: rdw.div_euclid(2) + rdx,
                reference_dy: rdh.div_euclid(2) + rdy,
                tpgron: false,
                grat: sbrat,
            },
            bitmap,
        );
        let coded = encoder.flush();
        assert!(coded.len() < 16);
        let size = format!("0{:04b}", coded.len());
        before.extend([ID_B, "1"]);
        before.extend(codes);
        before.push(&size);
        parts.push(pack(&before));
        parts.push(coded);
        before = vec![DELTA_S_1];
    }
    parts.push(pack(&[END_OF_STRIP]));
    let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    let sbrat = if template == 0 { &sbrat[..] } else { &[] };
    huffman_region(flags, huffman_flags, sbrat, 3, &parts)
}

const TABLE_B14_CODES: [[&str; 4]; 2] = [["110", "101", "0", "110"], ["101", "110", "110", "101"]];

fn a_then_two_refinements_of_b() -> Vec<String> {
    let a = image(&SYMBOL_A);
    let [first, second] = two_refinements_of_b();
    drawn(
        &make_default_params(3),
        &[(&a, 3, 0), (&first.bitmap, 6, 0), (&second.bitmap, 9, 0)],
    )
}

#[test]
fn refined_huffman_instances_share_contexts_and_start_on_byte_boundaries() {
    for (flags, sbrat) in [
        (HUFFMAN_TOP_LEFT | REFINE, [-1, -1, -1, -1]),
        (HUFFMAN_TOP_LEFT | REFINE, [-2, -1, 1, 1]),
        (HUFFMAN_TOP_LEFT | REFINE | TEMPLATE_1, [0; 4]),
    ] {
        let region = refined_region(flags, sbrat, 0, TABLE_B14_CODES);
        assert_eq!(
            drawn_by_the_decoder(&a_and_b(), &region),
            Ok(a_then_two_refinements_of_b()),
            "flags {flags:#06x}, SBRAT {sbrat:?}"
        );
    }
}

#[test]
fn each_refinement_delta_reads_table_b15_where_its_selection_is_1() {
    let table_b15 = [["101", "100", "0", "101"], ["100", "101", "101", "100"]];
    let flags = HUFFMAN_TOP_LEFT | REFINE;
    let sbrat = [-1; 4];
    for delta in 0..4 {
        let mut codes = TABLE_B14_CODES;
        for (codes, b15) in codes.iter_mut().zip(table_b15) {
            codes[delta] = b15[delta];
        }
        let region = refined_region(flags, sbrat, 1 << (6 + 2 * delta), codes);
        assert_eq!(
            drawn_by_the_decoder(&a_and_b(), &region),
            Ok(a_then_two_refinements_of_b()),
            "delta {delta}"
        );
    }
}

#[test]
fn a_user_supplied_huffman_table_is_unsupported() {
    let user_tables = [3, 3 << 2, 3 << 4, 3 << 6, 3 << 8, 3 << 10, 3 << 12, 1 << 14];
    for huffman_flags in user_tables {
        let region = refined_region(
            HUFFMAN_TOP_LEFT | REFINE,
            [-1; 4],
            huffman_flags,
            TABLE_B14_CODES,
        );
        let result = drawn_by_the_decoder(&a_and_b(), &region);
        assert!(
            matches!(result, Err(Jbig2Error::UnsupportedFeature(_))),
            "{huffman_flags:#06x}: {result:?}"
        );
    }
}

#[test]
fn a_refined_bitmap_of_no_pixels_may_have_no_data() {
    let a = image(&SYMBOL_A);
    let region = |deltas: [&str; 2], size: &str, data: &[u8]| {
        let [rdw, rdh] = deltas;
        let before = [STRIPT_MINUS_1, DELTA_T_1, FIRST_S_3, ID_B, "1", rdw, rdh];
        let before = pack(&[&before[..], &["0", "0", size]].concat());
        let after = pack(&[DELTA_S_1, ID_A, "0", END_OF_STRIP]);
        let table = every_symbol_of_length_1(2);
        let rdh_from_b15 = 1 << 8;
        huffman_region(
            HUFFMAN_TOP_LEFT | REFINE | TEMPLATE_1,
            rdh_from_b15,
            &[],
            2,
            &[&table, &before, data, &after],
        )
    };
    let (no_columns, no_rows, same_size) = (["100", "0"], ["0", "111000"], ["0", "0"]);
    let (size_0, size_2) = ("00000", "00010");
    for (deltas, x) in [(no_columns, 3), (no_rows, 5)] {
        let expected = Ok(drawn(&make_default_params(1), &[(&a, x, 0)]));
        for (size, data) in [(size_2, &[0xFF, 0xAC][..]), (size_0, &[])] {
            assert_eq!(
                drawn_by_the_decoder(&a_and_b(), &region(deltas, size, data)),
                expected,
                "{deltas:?}, {} bytes",
                data.len()
            );
        }
    }
    assert!(is_invalid_data(&page_with(
        &a_and_b(),
        &region(same_size, size_0, &[])
    )));
}

#[test]
fn a_huffman_table_selection_t88_does_not_permit_is_invalid_data() {
    for huffman_flags in [2, 2 << 6, 2 << 8, 2 << 10, 2 << 12] {
        let region = refined_region(
            HUFFMAN_TOP_LEFT | REFINE,
            [-1; 4],
            huffman_flags,
            TABLE_B14_CODES,
        );
        assert!(
            is_invalid_data(&page_with(&a_and_b(), &region)),
            "{huffman_flags:#06x}"
        );
    }
    assert!(!is_invalid_data(&page_with(
        &a_and_b(),
        &a_then_b_region(HUFFMAN_TOP_LEFT, 0)
    )));
    for without_sbrefine in [1 << 6, 3 << 8, 1 << 10, 1 << 12, 1 << 14] {
        let region = a_then_b_region(HUFFMAN_TOP_LEFT, without_sbrefine);
        assert!(
            is_invalid_data(&page_with(&a_and_b(), &region)),
            "SBREFINE 0, {without_sbrefine:#06x}"
        );
    }
}

#[test]
fn huffman_region_data_cut_at_any_byte_is_invalid_data() {
    let plain = a_then_b_region(HUFFMAN_TOP_LEFT, 0);
    let refined = refined_region(HUFFMAN_TOP_LEFT | REFINE, [-1; 4], 0, TABLE_B14_CODES);
    for region in [plain, refined] {
        assert!(drawn_by_the_decoder(&a_and_b(), &region).is_ok());
        for end in 0..region.len() {
            assert!(
                is_invalid_data(&page_with(&a_and_b(), &region[..end])),
                "{end} of {} bytes",
                region.len()
            );
        }
    }
}

#[test]
fn an_arithmetic_region_cut_inside_its_parameters_is_invalid_data() {
    let coded = {
        let mut coder = Coder::new(1);
        coder.int("IADT", Some(0));
        coder.finish()
    };
    let (flags_and_instances, sbrat) = (2 + 4, 4);
    for (flags, parameters) in [
        (TOP_LEFT, flags_and_instances),
        (TOP_LEFT | REFINE, flags_and_instances + sbrat),
    ] {
        let region = text_data(16, 12, flags, 0, &coded);
        assert_eq!(region.len(), 17 + parameters + coded.len());
        let blank = drawn(&make_default_params(0), &[]);
        assert_eq!(drawn_by_the_decoder(&a_and_b(), &region), Ok(blank));
        for end in 0..17 + parameters {
            assert_eq!(
                drawn_by_the_decoder(&a_and_b(), &region[..end]),
                Err(Jbig2Error::InvalidData(
                    "text region segment too short".into()
                )),
                "flags {flags:#06x}, {end} bytes"
            );
        }
    }
}

const STRIPS_OF_8: u16 = 3 << 2;

fn upper_line_of_table_b6(first_s: u64) -> String {
    range_line("111111", first_s - 2048)
}

fn upper_line_of_table_b8(delta_s: u64) -> String {
    range_line("111111111", delta_s - 1670)
}

fn delta_s_min() -> String {
    let lower_line_of_table_b8 = "111111110";
    range_line(lower_line_of_table_b8, (1 << 31) - 16)
}

#[test]
fn an_s_past_i32_and_back_places_the_symbol_where_the_sum_says() {
    let (a, b) = (0, 1);
    let mut coder = Coder::new(1);
    coder.int("IADT", Some(0)).int("IADT", Some(0));
    coder.int("IAFS", Some(i32::MAX)).id(a);
    for (delta_s, id) in [(i32::MAX, a), (i32::MIN, a), (i32::MIN, b)] {
        coder.int("IADS", Some(delta_s)).id(id);
    }
    coder.int("IADS", None);
    let arithmetic = text_data(16, 12, TOP_LEFT, 4, &coder.finish());

    let max = i32::MAX as u64;
    let text = [
        STRIPT_MINUS_1,
        DELTA_T_1,
        &upper_line_of_table_b6(max),
        ID_A,
        &upper_line_of_table_b8(max),
        ID_A,
        &delta_s_min(),
        ID_A,
        &delta_s_min(),
        ID_B,
        END_OF_STRIP,
    ];
    let parts = [&every_symbol_of_length_1(2)[..], &pack(&text)];
    let huffman = huffman_region(HUFFMAN_TOP_LEFT, 0, &[], 4, &parts);

    let only_b = drawn(&make_default_params(4), &[(&image(&SYMBOL_B), 4, 0)]);
    for (coding, region) in [("arithmetic", arithmetic), ("Huffman", huffman)] {
        assert_eq!(
            drawn_by_the_decoder(&a_and_b(), &region),
            Ok(only_b.clone()),
            "{coding}"
        );
    }
}

fn arithmetic_strips_of_8(stript: i32, strips: &[(i32, u32)]) -> Vec<u8> {
    let mut coder = Coder::new(1);
    coder.int("IADT", Some(stript));
    for &(delta_t, id) in strips {
        coder.int("IADT", Some(delta_t)).int("IAFS", Some(0));
        coder.int("IAIT", Some(0)).id(id).int("IADS", None);
    }
    let flags = TOP_LEFT | STRIPS_OF_8;
    text_data(16, 12, flags, strips.len() as u32, &coder.finish())
}

fn huffman_strips_of_8(stript: &str, strips: &[(&str, &str)]) -> Vec<u8> {
    let (first_s_0, cur_t_0) = ("000000000", "000");
    let mut text = vec![stript];
    for &(delta_t, id) in strips {
        text.extend([delta_t, first_s_0, cur_t_0, id, END_OF_STRIP]);
    }
    let parts = [&every_symbol_of_length_1(2)[..], &pack(&text)];
    let flags = HUFFMAN_TOP_LEFT | STRIPS_OF_8;
    huffman_region(flags, 0, &[], strips.len() as u32, &parts)
}

fn upper_line_of_table_b11(delta_t: u64) -> String {
    range_line("1111111", delta_t - 141)
}

#[test]
fn a_t_past_i32_and_back_places_the_symbol_where_the_sum_says() {
    let (a, b) = (0, 1);
    let to_2_31 = -(1 << 28);
    let arithmetic = arithmetic_strips_of_8(-(1 << 29), &[(0, a), (to_2_31, a), (to_2_31 + 1, b)]);

    let delta_t_2 = "100";
    let most = upper_line_of_table_b11((1 << 28) - 1);
    let huffman = huffman_strips_of_8(
        &upper_line_of_table_b11(1 << 29),
        &[
            (DELTA_T_1, ID_A),
            (&most, ID_A),
            (&most, ID_A),
            (delta_t_2, ID_B),
        ],
    );

    let only_b = drawn(&make_default_params(4), &[(&image(&SYMBOL_B), 0, 8)]);
    for (coding, region) in [("arithmetic", arithmetic), ("Huffman", huffman)] {
        assert_eq!(
            drawn_by_the_decoder(&a_and_b(), &region),
            Ok(only_b.clone()),
            "{coding}"
        );
    }
}

#[test]
fn a_delta_t_past_i32_once_multiplied_by_sbstrips_is_invalid_data() {
    let a = image(&SYMBOL_A);
    let at_the_top = drawn(&make_default_params(1), &[(&a, 0, 0)]);
    let there_and_back = |delta_t| arithmetic_strips_of_8(delta_t, &[(delta_t, 0)]);
    for delta_t in [-(1 << 28), (1 << 28) - 1] {
        assert_eq!(
            drawn_by_the_decoder(&a_and_b(), &there_and_back(delta_t)),
            Ok(at_the_top.clone()),
            "{delta_t}"
        );
    }
    for delta_t in [i32::MIN, -(1 << 28) - 1, 1 << 28, i32::MAX] {
        let region = there_and_back(delta_t);
        assert!(
            is_invalid_data(&page_with(&a_and_b(), &region)),
            "{delta_t}"
        );
    }

    let there_and_back = |delta_t| {
        let delta_t = upper_line_of_table_b11(delta_t);
        huffman_strips_of_8(&delta_t, &[(&delta_t, ID_A)])
    };
    assert_eq!(
        drawn_by_the_decoder(&a_and_b(), &there_and_back((1 << 28) - 1)),
        Ok(at_the_top)
    );
    let region = there_and_back(1 << 28);
    assert!(is_invalid_data(&page_with(&a_and_b(), &region)), "Huffman");
}

#[test]
fn a_first_s_past_i32_is_invalid_data_even_where_the_next_delta_s_returns() {
    let first_s = (1 << 31) + 5;
    let mut coder = Coder::new(1);
    coder.int("IADT", Some(0)).int("IADT", Some(0));
    coder.wide("IAFS", Some(first_s)).id(0);
    coder.int("IADS", Some(i32::MIN)).id(1).int("IADS", None);
    let arithmetic = text_data(16, 12, TOP_LEFT, 2, &coder.finish());

    let first_s = upper_line_of_table_b6(first_s as u64);
    let delta_s_min = delta_s_min();
    let text = [
        STRIPT_MINUS_1,
        DELTA_T_1,
        &first_s,
        ID_A,
        &delta_s_min,
        ID_B,
        END_OF_STRIP,
    ];
    let parts = [&every_symbol_of_length_1(2)[..], &pack(&text)];
    let huffman = huffman_region(HUFFMAN_TOP_LEFT, 0, &[], 2, &parts);

    for (coding, region) in [("arithmetic", arithmetic), ("Huffman", huffman)] {
        assert!(is_invalid_data(&page_with(&a_and_b(), &region)), "{coding}");
    }
}

#[test]
fn a_huffman_region_of_the_most_instances_ends_with_its_data() {
    let mut region = a_then_b_region(HUFFMAN_TOP_LEFT, 0);
    let sbnuminstances_at = 17 + 4;
    region[sbnuminstances_at..sbnuminstances_at + 4].copy_from_slice(&[0xFF; 4]);
    assert!(is_invalid_data(&page_with(&a_and_b(), &region)));
}

#[test]
fn a_huffman_region_has_the_allowance_of_its_segment() {
    let transposed = 0x0040;
    let delta_s_0 = "000";
    let (width, height) = (512, 4);
    let row = Jbig2Image::new(width, 1);
    let decode = |instances: u32| {
        let mut text = vec![STRIPT_MINUS_1, DELTA_T_1, FIRST_S_3, ID_A];
        text.extend([delta_s_0, ID_A].repeat(instances as usize - 1));
        text.push(END_OF_STRIP);
        let parts = [&every_symbol_of_length_1(1)[..], &pack(&text)];
        let flags = HUFFMAN_TOP_LEFT | transposed;
        let mut region = huffman_region(flags, 0, &[], instances, &parts);
        region.splice(..17, region_info(width, height, 0, 0));
        decode_embedded(&embedded(&page_with(core::slice::from_ref(&row), &region))).map(|_| ())
    };
    assert_eq!(decode(100), Ok(()));
    assert_eq!(decode(1000), Err(Jbig2Error::ExcessiveWork));
}

#[test]
fn the_symbol_id_table_example_of_7_4_3_1_7_gives_the_code_lengths_it_states() {
    let bytes = [
        0x50, 0x03, 0x35, 0x32, 0x53, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x35, 0x0F, 0x8B, 0x30, 0x9E, 0xB8, 0x5F, 0x1D, 0xD2, 0x83, 0x00,
    ];
    let mut reader = HuffmanState::new(&bytes);
    let lengths = symbol_id_code_lengths(&mut reader, 32, &mut Budget::unlimited()).unwrap();
    let stated: Vec<u8> = "00096666344444407987555555367477"
        .bytes()
        .map(|digit| digit - b'0')
        .collect();
    assert_eq!(lengths, stated);
    assert_eq!(reader.offset(), bytes.len());
}

#[test]
fn the_run_codes_repeat_code_lengths_as_table_32_says() {
    let (length_1, repeat, few_zeros, many_zeros) = ("00", "01", "10", "11");
    let table = symbol_id_table(
        &[(1, 2), (32, 2), (33, 2), (34, 2)],
        &[
            length_1, repeat, "01", few_zeros, "111", length_1, many_zeros, "0000000", many_zeros,
            "1111111", length_1,
        ],
    );
    let stated = [
        vec![1; 1 + 4],
        vec![0; 10],
        vec![1],
        vec![0; 11 + 138],
        vec![1],
    ]
    .concat();
    let lengths = symbol_id_code_lengths(
        &mut HuffmanState::new(&table),
        stated.len() as u32,
        &mut Budget::unlimited(),
    );
    assert_eq!(lengths, Ok(stated));
}

#[test]
fn a_symbol_id_table_t88_cannot_decode_is_invalid_data() {
    let text = pack(&[
        STRIPT_MINUS_1,
        DELTA_T_1,
        FIRST_S_3,
        ID_A,
        END_OF_STRIP,
        "00000000",
    ]);
    let region = |table: &[u8]| huffman_region(HUFFMAN_TOP_LEFT, 0, &[], 1, &[table, &text]);
    let (one, two) = ("0", "1");
    let decodable = symbol_id_table(&[(1, 1), (2, 1)], &[one, two]);
    assert!(drawn_by_the_decoder(&a_and_b(), &region(&decodable)).is_ok());
    let (repeat_3, zeros_3) = ("100", "1000");
    let (runcode_0, runcode_1) = ("0", "10");
    for (what, table) in [
        (
            "a repeat before any code length",
            symbol_id_table(&[(1, 1), (32, 1)], &[repeat_3]),
        ),
        (
            "a repeat past SBNUMSYMS",
            symbol_id_table(&[(1, 1), (32, 1)], &["0", repeat_3]),
        ),
        (
            "a run of zeros past SBNUMSYMS",
            symbol_id_table(&[(1, 1), (33, 1)], &["0", zeros_3]),
        ),
        (
            "run codes with more codes than their lengths hold",
            symbol_id_table(&[(1, 1), (2, 1), (3, 1)], &["0", "0"]),
        ),
        (
            "an ID that matches no code",
            symbol_id_table(&[(0, 1), (1, 2)], &[runcode_0, runcode_0]),
        ),
    ] {
        assert!(
            is_invalid_data(&page_with(&a_and_b(), &region(&table))),
            "{what}"
        );
    }
    let last_symbol_only = symbol_id_table(&[(0, 1), (1, 2)], &[runcode_0, runcode_1]);
    assert_eq!(
        drawn_by_the_decoder(&a_and_b(), &region(&last_symbol_only)),
        Ok(drawn(&make_default_params(1), &[(&image(&SYMBOL_B), 3, 0)]))
    );
}

#[test]
fn the_symbol_id_table_and_refined_bitmaps_of_a_huffman_region_are_charged() {
    let region = refined_region(HUFFMAN_TOP_LEFT | REFINE, [-1; 4], 0, TABLE_B14_CODES);
    let slots = 2 * 2 * core::mem::size_of::<Option<Jbig2Image>>();
    let (a_2_rows, b_4_rows, page, region_bitmap) = (2, 4, 2 * 12, 2 * 12);
    let code_lengths = 2;
    let codes = 2 * core::mem::size_of::<usize>();
    let refined_3_and_5_rows = 3 + 5;
    let exact = lists_and_the_page_given(4)
        + references_to_dictionaries(1)
        + slots
        + (a_2_rows + b_4_rows)
        + page
        + region_bitmap
        + code_lengths
        + codes
        + refined_3_and_5_rows;
    let stream = embedded(&page_with(&a_and_b(), &region));
    assert!(decode_embedded_with_limit(&stream, exact).is_ok());
    assert_eq!(
        decode_embedded_with_limit(&stream, exact - 1).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}
