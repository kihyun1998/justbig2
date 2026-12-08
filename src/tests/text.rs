use super::generic::rows;
use super::refinement::image;
use super::symbol_dict::Coder;
use crate::arith::ArithState;
use crate::error::{Jbig2Error, Result};
use crate::image::{ComposeOp, Jbig2Image};
use crate::refinement::RefinementRegionParams;
use crate::symbol_dict::SymbolDict;
use crate::text::{decode_text_region, RefCorner, TextRegionParams};

const TEST_STREAM: &[u8] = &[
    0x84, 0xC7, 0x3B, 0xFC, 0xE1, 0xA1, 0x43, 0x04, 0x02, 0x20, 0x00, 0x00, 0x41, 0x0D, 0xBB, 0x86,
    0xF4, 0x31, 0x7F, 0xFF, 0x88, 0xFF, 0x37, 0x47, 0x1A, 0xDB, 0x6A, 0xDF, 0xFF, 0xAC, 0x00, 0x00,
];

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
fn a_negative_cur_t_is_invalid_data() {
    let dict = symbols_a_and_b();
    let instance_t = |curt| {
        let mut coder = Coder::new(1);
        coder.int("IADT", Some(-1));
        coder
            .int("IADT", Some(1))
            .int("IAFS", Some(4))
            .int("IAIT", Some(curt))
            .id(0);
        coder.int("IADS", None);
        let mut params = make_default_params(1);
        params.logsbstrips = 1;
        params.sbstrips = 2;
        decode(&params, &coder.finish(), &[&dict])
    };
    assert!(instance_t(0).is_ok());
    let result = instance_t(-1);
    assert!(
        matches!(&result, Err(Jbig2Error::InvalidData(m)) if m.contains("CURT")),
        "{:?}",
        result.err()
    );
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

    let mut as_ = ArithState::new(TEST_STREAM).unwrap();
    let mut image = Jbig2Image::new(8, 8);

    let result = decode_text_region(&params, &mut as_, &mut image, &[&dict], 4);
    assert!(matches!(result, Err(Jbig2Error::UnsupportedFeature(_))));
}

#[test]
fn the_iaid_context_and_each_refined_bitmap_are_charged() {
    use crate::budget::Budget;
    use crate::text::decode_text_region_with_budget;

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
    decode_text_region_with_budget(&params, &mut state, &mut region, &[&dict], 2, &mut budget)
        .unwrap();
    let iaid_of_2_symbols = 2;
    let refined_5x3 = 3;
    assert_eq!(
        limit - budget.remaining().unwrap(),
        iaid_of_2_symbols + refined_5x3
    );
}
