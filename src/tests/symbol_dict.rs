use crate::image::Jbig2Image;
use crate::symbol_dict::{SymbolDict, SymbolDictParams};

fn make_glyph(w: u32, h: u32, fill: u8) -> Jbig2Image {
    let mut img = Jbig2Image::new(w, h);
    if fill != 0 {
        img.clear(1);
    }
    img
}

// --- Step 8.1: 사전 구조 & 관리 ---

#[test]
fn create_empty() {
    let dict = SymbolDict::new(5);
    assert_eq!(dict.n_symbols(), 5);
    // All slots should be None
    for i in 0..5 {
        assert!(dict.glyph(i).is_none());
    }
}

#[test]
fn set_and_get_glyph() {
    let mut dict = SymbolDict::new(3);
    let glyph = make_glyph(4, 4, 1);
    dict.set_glyph(1, glyph);

    assert!(dict.glyph(0).is_none());
    assert!(dict.glyph(1).is_some());
    assert_eq!(dict.glyph(1).unwrap().width, 4);
    assert!(dict.glyph(2).is_none());
}

#[test]
fn cat_two_dicts() {
    let mut d1 = SymbolDict::new(2);
    d1.set_glyph(0, make_glyph(4, 4, 0));
    d1.set_glyph(1, make_glyph(8, 8, 1));

    let mut d2 = SymbolDict::new(1);
    d2.set_glyph(0, make_glyph(6, 6, 0));

    let merged = SymbolDict::cat(&[&d1, &d2]);
    assert_eq!(merged.n_symbols(), 3);
    assert_eq!(merged.glyph(0).unwrap().width, 4);
    assert_eq!(merged.glyph(1).unwrap().width, 8);
    assert_eq!(merged.glyph(2).unwrap().width, 6);
}

#[test]
fn cat_empty_dicts() {
    let d1 = SymbolDict::new(0);
    let d2 = SymbolDict::new(0);
    let merged = SymbolDict::cat(&[&d1, &d2]);
    assert_eq!(merged.n_symbols(), 0);
}

#[test]
fn export_symbols() {
    let mut input = SymbolDict::new(2);
    input.set_glyph(0, make_glyph(4, 4, 0));
    input.set_glyph(1, make_glyph(8, 8, 1));

    let mut new_syms = SymbolDict::new(2);
    new_syms.set_glyph(0, make_glyph(6, 6, 0));
    new_syms.set_glyph(1, make_glyph(10, 10, 1));

    // Export symbols 0 (input), 2 (new[0]), 3 (new[1]) — skip symbol 1
    let flags = vec![true, false, true, true];
    let exported = SymbolDict::export(&input, &new_syms, &flags);

    assert_eq!(exported.n_symbols(), 3);
    assert_eq!(exported.glyph(0).unwrap().width, 4); // input[0]
    assert_eq!(exported.glyph(1).unwrap().width, 6); // new[0]
    assert_eq!(exported.glyph(2).unwrap().width, 10); // new[1]
}

#[test]
fn export_none() {
    let input = SymbolDict::new(2);
    let new_syms = SymbolDict::new(1);
    let flags = vec![false, false, false];
    let exported = SymbolDict::export(&input, &new_syms, &flags);
    assert_eq!(exported.n_symbols(), 0);
}

// --- Step 8.2 / 8.3: 파라미터 파싱 ---

#[test]
fn parse_params_arithmetic() {
    // flags: SDHUFF=0, SDREFAGG=0, SDTEMPLATE=2 (bits 10-11 = 10), SDRTEMPLATE=0
    // bits: 0000_1000_0000_0000 = 0x0800
    let mut data = vec![0x08, 0x00];
    // SDAT for template 2: 2 bytes
    data.extend_from_slice(&[2, 0xFF]); // sdat[0]=2, sdat[1]=-1
                                        // SDNUMEXSYMS = 10
    data.extend_from_slice(&10u32.to_be_bytes());
    // SDNUMNEWSYMS = 5
    data.extend_from_slice(&5u32.to_be_bytes());

    let (params, consumed) = SymbolDictParams::parse(&data).unwrap();
    assert!(!params.sdhuff);
    assert!(!params.sdrefagg);
    assert_eq!(params.sdtemplate, 2);
    assert_eq!(params.sdat[0], 2);
    assert_eq!(params.sdat[1], -1);
    assert_eq!(params.sdnumexsyms, 10);
    assert_eq!(params.sdnumnewsyms, 5);
    assert_eq!(consumed, 2 + 2 + 8); // flags + sdat(2) + exsyms + newsyms
}

#[test]
fn parse_params_huffman() {
    // flags: SDHUFF=1, SDREFAGG=0
    let mut data = vec![0x00, 0x01];
    // No SDAT (huffman mode)
    // SDNUMEXSYMS = 3, SDNUMNEWSYMS = 3
    data.extend_from_slice(&3u32.to_be_bytes());
    data.extend_from_slice(&3u32.to_be_bytes());

    let (params, consumed) = SymbolDictParams::parse(&data).unwrap();
    assert!(params.sdhuff);
    assert_eq!(params.sdnumexsyms, 3);
    assert_eq!(params.sdnumnewsyms, 3);
    assert_eq!(consumed, 2 + 8); // flags + exsyms + newsyms (no sdat)
}

#[test]
fn parse_params_with_refagg() {
    // flags: SDHUFF=0, SDREFAGG=1, SDTEMPLATE=0, SDRTEMPLATE=0
    // → need 8 bytes SDAT + 4 bytes SDRAT
    let mut data = vec![0x00, 0x02]; // SDREFAGG=1
                                     // SDAT for template 0: 8 bytes
    data.extend_from_slice(&[3, 0xFF, 0xFD, 0xFF, 2, 0xFE, 0xFE, 0xFE]);
    // SDRAT for sdrtemplate 0: 4 bytes
    data.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    // SDNUMEXSYMS, SDNUMNEWSYMS
    data.extend_from_slice(&1u32.to_be_bytes());
    data.extend_from_slice(&1u32.to_be_bytes());

    let (params, consumed) = SymbolDictParams::parse(&data).unwrap();
    assert!(params.sdrefagg);
    assert_eq!(params.sdtemplate, 0);
    assert_eq!(params.sdrtemplate, 0);
    assert_eq!(consumed, 2 + 8 + 4 + 8);
}

use std::collections::HashMap;

use super::api::page_rows;
use super::arith::MqEncoder;
use super::arith_int::encode_value;
use super::budget::{
    embedded, end_of_page, is_invalid_data, page_info, referring_segment, segment,
};
use super::generic::{random_image, rows, Rng, FIGURE_H4_A, FIGURE_H4_B};
use super::mmr::{annex_h_segment_data, pack};
use super::refinement::image;
use super::text::dictionary_of;
use super::work::{aggregates_stating, text_data, white_symbol, TOP_LEFT};
use crate::arith::ArithCx;
use crate::budget::Budget;
use crate::decode_embedded;
use crate::error::Jbig2Error;
use crate::generic::GenericRegionParams;
use crate::image::ComposeOp;
use crate::refinement::{refinement_stats_size, RefinementRegionParams};
use crate::symbol_dict::{decode_symbol_dictionary, SymbolTable};
use crate::work::{Allowance, Limits};

pub(super) const FIGURE_H2: [&str; 8] = [
    "####.", "#...#", "#...#", "#...#", "####.", "#....", "#....", "#....",
];

pub(super) struct Coder {
    mq: MqEncoder,
    integers: HashMap<&'static str, [ArithCx; 512]>,
    iaid: Vec<ArithCx>,
    codelen: u32,
    gb: Vec<ArithCx>,
    gr: Vec<ArithCx>,
}

impl Coder {
    pub(super) fn new(codelen: u32) -> Self {
        Coder {
            mq: MqEncoder::new(),
            integers: HashMap::new(),
            iaid: vec![0; 1 << codelen],
            codelen,
            gb: vec![0; 65536],
            gr: vec![0; 8192],
        }
    }

    pub(super) fn int(&mut self, procedure: &'static str, value: Option<i32>) -> &mut Self {
        self.wide(procedure, value.map(i64::from))
    }

    pub(super) fn wide(&mut self, procedure: &'static str, value: Option<i64>) -> &mut Self {
        let contexts = self.integers.entry(procedure).or_insert([0; 512]);
        encode_value(&mut self.mq, contexts, value);
        self
    }

    pub(super) fn id(&mut self, id: u32) -> &mut Self {
        let mut prev = 1usize;
        for i in (0..self.codelen).rev() {
            let d = ((id >> i) & 1) as u8;
            self.mq.encode(&mut self.iaid[prev], d);
            prev = (prev << 1) | usize::from(d);
        }
        self
    }

    pub(super) fn generic(
        &mut self,
        params: &GenericRegionParams,
        image: &Jbig2Image,
    ) -> &mut Self {
        super::generic::encode_into(&mut self.mq, &mut self.gb, params, image);
        self
    }

    pub(super) fn refine(
        &mut self,
        params: &RefinementRegionParams,
        image: &Jbig2Image,
    ) -> &mut Self {
        assert!(self.gr.len() >= refinement_stats_size(params.gr_template));
        super::refinement::encode_into(&mut self.mq, &mut self.gr, params, image);
        self
    }

    pub(super) fn finish(self) -> Vec<u8> {
        self.mq.flush()
    }
}

pub(super) fn segment_data(
    flags: u16,
    at: &[i8],
    exported: u32,
    new: u32,
    coded: &[u8],
) -> Vec<u8> {
    let mut data = flags.to_be_bytes().to_vec();
    data.extend(at.iter().map(|&a| a as u8));
    data.extend_from_slice(&exported.to_be_bytes());
    data.extend_from_slice(&new.to_be_bytes());
    data.extend_from_slice(coded);
    data
}

pub(super) const TEMPLATE_0_AT: [i8; 8] = [3, -1, -3, -1, 2, -2, -2, -2];
pub(super) const TEMPLATE_0_AT_AND_SDRAT: [i8; 12] = [3, -1, -3, -1, 2, -2, -2, -2, -1, -1, -1, -1];
pub(super) const REFINEMENT_AGGREGATE: u16 = 0x0002;

pub(super) fn template_0() -> GenericRegionParams {
    GenericRegionParams {
        mmr: false,
        gb_template: 0,
        tpgdon: false,
        use_skip: false,
        ext_template: false,
        gbat: TEMPLATE_0_AT,
    }
}

pub(super) fn with_budget(budget: &mut Budget) -> Limits<'_> {
    Limits {
        budget,
        allowance: Allowance::unlimited(),
    }
}

fn decode(data: &[u8], input: &[&SymbolDict]) -> crate::Result<SymbolDict> {
    decode_symbol_dictionary(
        data,
        &SymbolTable::new(input),
        &mut with_budget(&mut Budget::unlimited()),
    )
}

fn glyph_rows(dict: &SymbolDict, id: u32) -> Vec<String> {
    rows(dict.glyph(id).unwrap())
}

#[test]
fn annex_h1_direct_coded_dictionary_exports_figure_h4() {
    let dict = decode(annex_h_segment_data(9), &[]).unwrap();
    assert_eq!(dict.n_symbols(), 2);
    assert_eq!(glyph_rows(&dict, 0), FIGURE_H4_A, "Figure H.4 a)");
    assert_eq!(glyph_rows(&dict, 1), FIGURE_H4_B, "Figure H.4 b)");
}

#[test]
fn annex_h1_refinement_aggregate_dictionary_exports_figure_h12() {
    let segment_16 = decode(annex_h_segment_data(16), &[]).unwrap();
    let dict = decode(annex_h_segment_data(17), &[&segment_16]).unwrap();
    assert_eq!(dict.n_symbols(), 3, "one input symbol re-exported, two new");
    assert_eq!(glyph_rows(&dict, 0), FIGURE_H4_B, "Figure H.12 a)");
    assert_eq!(glyph_rows(&dict, 1), FIGURE_H4_A, "Figure H.12 b)");
    let mut figure_h12_c = Jbig2Image::new(14, 6);
    figure_h12_c
        .compose(&image(&FIGURE_H4_B), 0, 0, ComposeOp::Or)
        .unwrap();
    figure_h12_c
        .compose(&image(&FIGURE_H4_A), 8, 0, ComposeOp::Or)
        .unwrap();
    assert_eq!(glyph_rows(&dict, 2), rows(&figure_h12_c), "Figure H.12 c)");
}

#[test]
fn annex_h1_huffman_dictionaries_export_figures_h2_and_h4() {
    let mmr = decode(annex_h_segment_data(0), &[]).unwrap();
    assert_eq!(mmr.n_symbols(), 1);
    assert_eq!(glyph_rows(&mmr, 0), FIGURE_H2, "Figure H.2, MMR-coded");
    let uncompressed = decode(annex_h_segment_data(2), &[]).unwrap();
    assert_eq!(uncompressed.n_symbols(), 2);
    assert_eq!(
        glyph_rows(&uncompressed, 0),
        FIGURE_H4_A,
        "Figure H.4 a), BMSIZE 0"
    );
    assert_eq!(
        glyph_rows(&uncompressed, 1),
        FIGURE_H4_B,
        "Figure H.4 b), BMSIZE 0"
    );
}

fn random_symbols(rng: &mut Rng, sizes: &[(u32, u32)]) -> Vec<Jbig2Image> {
    sizes
        .iter()
        .map(|&(w, h)| random_image(rng, w, h))
        .collect()
}

#[test]
fn direct_coded_height_classes_and_export_flags_decode_what_the_encoder_wrote() {
    let mut rng = Rng(0x19);
    let input_symbols = random_symbols(&mut rng, &[(3, 2), (4, 4)]);
    let mut input = SymbolDict::new(2);
    for (i, symbol) in input_symbols.iter().enumerate() {
        input.set_glyph(i as u32, symbol.clone());
    }
    let classes: [(i32, &[i32]); 3] = [(5, &[4, -1, 3]), (-2, &[7]), (0, &[0, 2])];
    let mut coder = Coder::new(3);
    let mut new = Vec::new();
    let mut height = 0;
    for (dh, widths) in classes {
        coder.int("IADH", Some(dh));
        height += dh;
        let mut width = 0;
        for &dw in widths {
            coder.int("IADW", Some(dw));
            width += dw;
            let symbol = random_image(&mut rng, width as u32, height as u32);
            coder.generic(&template_0(), &symbol);
            new.push(symbol);
        }
        coder.int("IADW", None);
    }
    for run in [1, 3, 2, 2] {
        coder.int("IAEX", Some(run));
    }
    let data = segment_data(0x0000, &TEMPLATE_0_AT, 5, 6, &coder.finish());

    let dict = decode(&data, &[&input]).unwrap();
    let expected = [&input_symbols[1], &new[0], &new[1], &new[4], &new[5]];
    assert_eq!(dict.n_symbols(), 5);
    for (i, symbol) in expected.iter().enumerate() {
        assert_eq!(
            glyph_rows(&dict, i as u32),
            rows(symbol),
            "exported symbol {i}"
        );
    }
}

#[test]
fn refinement_and_aggregation_decode_what_the_encoder_wrote() {
    let mut rng = Rng(0x1919);
    let base = random_image(&mut rng, 5, 4);
    let mut input = SymbolDict::new(1);
    input.set_glyph(0, base.clone());

    let sdrat = [-1, -1, -1, -1];
    let mut coder = Coder::new(2);
    coder.int("IADH", Some(5)).int("IADW", Some(6));
    let refined = random_image(&mut rng, 6, 5);
    coder
        .int("IAAI", Some(1))
        .id(0)
        .int("IARDX", Some(1))
        .int("IARDY", Some(-1));
    coder.refine(
        &RefinementRegionParams {
            gr_template: 0,
            reference: base.clone(),
            reference_dx: 1,
            reference_dy: -1,
            tpgron: false,
            grat: sdrat,
        },
        &refined,
    );
    coder.int("IADW", Some(4));
    coder.int("IAAI", Some(2));
    coder.int("IADT", Some(0)).int("IADT", Some(0));
    coder.int("IAFS", Some(0)).id(1).int("IARI", Some(0));
    coder.int("IADS", Some(-2)).id(0).int("IARI", Some(1));
    let instance = random_image(&mut rng, 4, 3);
    coder.int("IARDW", Some(-1)).int("IARDH", Some(-1));
    coder.int("IARDX", Some(2)).int("IARDY", Some(0));
    coder.refine(
        &RefinementRegionParams {
            gr_template: 0,
            reference: base.clone(),
            reference_dx: (-1i32).div_euclid(2) + 2,
            reference_dy: (-1i32).div_euclid(2),
            tpgron: false,
            grat: sdrat,
        },
        &instance,
    );
    coder.int("IADS", None);
    coder.int("IADW", None);
    coder.int("IAEX", Some(1)).int("IAEX", Some(2));
    let template_2_refinement_template_0 = 0x0802;
    let at = [2, -1, -1, -1, -1, -1];
    let data = segment_data(template_2_refinement_template_0, &at, 2, 2, &coder.finish());

    let dict = decode(&data, &[&input]).unwrap();
    assert_eq!(dict.n_symbols(), 2);
    assert_eq!(glyph_rows(&dict, 0), rows(&refined), "REFAGGNINST 1");
    let mut aggregate = Jbig2Image::new(10, 5);
    aggregate.compose(&refined, 0, 0, ComposeOp::Or).unwrap();
    aggregate
        .compose(&instance, 6 - 1 - 2, 0, ComposeOp::Or)
        .unwrap();
    assert_eq!(glyph_rows(&dict, 1), rows(&aggregate), "REFAGGNINST 2");
}

fn one_symbol_coder(codelen: u32) -> Coder {
    let mut coder = Coder::new(codelen);
    coder.int("IADH", Some(1)).int("IADW", Some(1));
    coder.generic(&template_0(), &Jbig2Image::new(1, 1));
    coder
}

fn is_invalid(result: crate::Result<SymbolDict>) -> bool {
    matches!(result, Err(Jbig2Error::InvalidData(_)))
}

fn is_unsupported(result: crate::Result<SymbolDict>) -> bool {
    matches!(result, Err(Jbig2Error::UnsupportedFeature(_)))
}

fn after_empty_height_classes(empty: usize, symbol: &Jbig2Image) -> Vec<u8> {
    let mut coder = Coder::new(0);
    for _ in 0..empty {
        coder.int("IADH", Some(1)).int("IADW", None);
    }
    let rest = symbol.height as i32 - empty as i32;
    coder
        .int("IADH", Some(rest))
        .int("IADW", Some(symbol.width as i32));
    coder.generic(&template_0(), symbol);
    coder
        .int("IADW", None)
        .int("IAEX", Some(0))
        .int("IAEX", Some(1));
    segment_data(0, &TEMPLATE_0_AT, 1, 1, &coder.finish())
}

#[test]
fn a_height_class_with_no_symbol_adds_its_height_and_decodes() {
    let symbol = image(&["#.", ".#", "##"]);
    let dict = decode(&after_empty_height_classes(1, &symbol), &[]).unwrap();
    assert_eq!(dict.n_symbols(), 1);
    assert_eq!(
        glyph_rows(&dict, 0),
        rows(&symbol),
        "height 1 from the empty class, 2 more from the next"
    );
}

#[test]
fn height_classes_are_limited_to_sdnumnewsyms_and_one() {
    let symbol = image(&["#.", ".#", "##"]);
    let result = decode(&after_empty_height_classes(2, &symbol), &[]);
    assert!(
        matches!(&result, Err(Jbig2Error::InvalidData(m)) if m.contains("height classes")),
        "a third height class for one symbol: {:?}",
        result.err()
    );
}

fn huffman_class(symbol_rows: &[&str]) -> Vec<u8> {
    let table_b4_dh_1 = "0";
    let mut bits = String::from(table_b4_dh_1);
    if let Some(first) = symbol_rows.first() {
        assert_eq!(first.len(), 1);
        let table_b2_dw_1 = "10";
        bits.push_str(table_b2_dw_1);
    }
    let table_b2_oob = "111111";
    let table_b1_bmsize_0 = "00000";
    bits.push_str(table_b2_oob);
    bits.push_str(table_b1_bmsize_0);
    let mut data = bits_to_bytes(&bits);
    for row in symbol_rows {
        data.push(if row.starts_with('#') { 0x80 } else { 0x00 });
    }
    data
}

fn bits_to_bytes(bits: &str) -> Vec<u8> {
    bits.as_bytes()
        .chunks(8)
        .map(|chunk| {
            let byte = chunk
                .iter()
                .fold(0u8, |byte, &bit| (byte << 1) | u8::from(bit == b'1'));
            byte << (8 - chunk.len())
        })
        .collect()
}

fn huffman_after_empty_classes(empty: usize, symbol_rows: &[&str]) -> Vec<u8> {
    let mut coded = Vec::new();
    for _ in 0..empty {
        coded.extend(huffman_class(&[]));
    }
    coded.extend(huffman_class(symbol_rows));
    let table_b1_runs_0_and_1 = "0000000001";
    coded.extend(bits_to_bytes(table_b1_runs_0_and_1));
    let standard_tables = 0x0001;
    segment_data(standard_tables, &[], 1, 1, &coded)
}

#[test]
fn a_huffman_height_class_with_no_symbol_adds_its_height_and_decodes() {
    let symbol = ["#", "."];
    let dict = decode(&huffman_after_empty_classes(1, &symbol), &[]).unwrap();
    assert_eq!(dict.n_symbols(), 1);
    assert_eq!(glyph_rows(&dict, 0), symbol);
}

#[test]
fn huffman_height_classes_are_limited_to_sdnumnewsyms_and_one() {
    let result = decode(&huffman_after_empty_classes(2, &["#", ".", "#"]), &[]);
    assert!(
        matches!(&result, Err(Jbig2Error::InvalidData(m)) if m.contains("height classes")),
        "{:?}",
        result.err()
    );
}

#[test]
fn more_symbols_than_sdnumnewsyms_is_invalid_data() {
    let mut coder = one_symbol_coder(0);
    coder.int("IADW", Some(0));
    coder.generic(&template_0(), &Jbig2Image::new(1, 1));
    coder
        .int("IADW", None)
        .int("IAEX", Some(0))
        .int("IAEX", Some(1));
    let data = segment_data(0, &TEMPLATE_0_AT, 1, 1, &coder.finish());
    assert!(is_invalid(decode(&data, &[])));
}

#[test]
fn a_negative_height_or_width_is_invalid_data() {
    let mut coder = Coder::new(0);
    coder.int("IADH", Some(-1));
    let data = segment_data(0, &TEMPLATE_0_AT, 1, 1, &coder.finish());
    assert!(is_invalid(decode(&data, &[])));

    let mut coder = Coder::new(0);
    coder.int("IADH", Some(1)).int("IADW", Some(-1));
    let data = segment_data(0, &TEMPLATE_0_AT, 1, 1, &coder.finish());
    assert!(is_invalid(decode(&data, &[])));
}

#[test]
fn an_out_of_band_height_class_delta_height_is_invalid_data() {
    let mut coder = Coder::new(0);
    coder.int("IADH", None);
    let data = segment_data(0, &TEMPLATE_0_AT, 1, 1, &coder.finish());
    assert!(is_invalid(decode(&data, &[])));
}

fn exporting(runs: &[i64], exported: u32) -> crate::Result<SymbolDict> {
    let mut coder = one_symbol_coder(0);
    coder.int("IADW", None);
    for &run in runs {
        coder.wide("IAEX", Some(run));
    }
    decode(
        &segment_data(0, &TEMPLATE_0_AT, exported, 1, &coder.finish()),
        &[],
    )
}

#[test]
fn export_runs_must_end_on_the_last_symbol_and_export_sdnumexsyms() {
    assert_eq!(exporting(&[0, 1], 1).unwrap().n_symbols(), 1);
    assert_eq!(exporting(&[1], 0).unwrap().n_symbols(), 0);
    assert!(
        is_invalid(exporting(&[0, 2], 2)),
        "run past the last symbol"
    );
    assert!(is_invalid(exporting(&[-1], 0)), "negative run");
    assert!(
        is_invalid(exporting(&[0, (1 << 32) + 1], 1)),
        "run past 32 bits"
    );
    assert!(is_invalid(exporting(&[0, 1], 0)), "more than SDNUMEXSYMS");
    assert!(is_invalid(exporting(&[1], 1)), "fewer than SDNUMEXSYMS");
}

#[test]
fn export_runs_are_limited_to_the_symbols_and_one() {
    assert_eq!(
        exporting(&[0, 1], 1).unwrap().n_symbols(),
        1,
        "two runs for one symbol"
    );
    assert!(
        is_invalid(exporting(&[0, 0, 0, 1], 1)),
        "four runs for one symbol"
    );
    assert!(
        is_invalid(exporting(&[0, 0, 1], 0)),
        "a third run for one symbol"
    );
}

#[test]
fn an_export_run_past_i32_reaches_the_symbol_after_it() {
    let (symbols, references) = (1 << 16, (1 << 15) + 1);
    let all_but_the_last = (1 << 31) + (1 << 16) - 1;
    let mut dictionary = vec![Jbig2Image::new(1, 1); symbols];
    dictionary[symbols - 1] = image(&["#"]);
    let mut coder = Coder::new(0);
    coder
        .wide("IAEX", Some(all_but_the_last))
        .int("IAEX", Some(1));
    let last_symbol = segment_data(0, &TEMPLATE_0_AT, 1, 0, &coder.finish());
    let mut coder = Coder::new(0);
    coder.int("IADT", Some(0)).int("IADT", Some(1));
    coder.int("IAFS", Some(5)).id(0).int("IADS", None);
    let text = text_data(8, 2, TOP_LEFT, 1, &coder.finish());
    let pages = decode_embedded(&embedded(&[
        page_info(8, 2, 0),
        dictionary_of(&dictionary),
        referring_segment(2, 0, 1, references, &last_symbol),
        segment(3, 6, &[2], &text),
        end_of_page(4),
    ]))
    .unwrap();
    let drawn = page_rows(&pages[0], (0, 0), (8, 2));
    assert_eq!(drawn, ["........", ".....#.."]);
}

fn exporting_of_six_input_symbols(runs: &[i32], exported: u32) -> crate::Result<SymbolDict> {
    let mut input = SymbolDict::new(6);
    (0..6).for_each(|id| input.set_glyph(id, make_glyph(id + 1, 1, 0)));
    let mut coder = Coder::new(0);
    for &run in runs {
        coder.int("IAEX", Some(run));
    }
    decode(
        &segment_data(0, &TEMPLATE_0_AT, exported, 0, &coder.finish()),
        &[&input],
    )
}

#[test]
fn export_runs_are_limited_to_what_the_exported_symbols_need() {
    let alternating = exporting_of_six_input_symbols(&[1, 1, 1, 1, 2], 2).unwrap();
    let widths = [0, 1].map(|id| alternating.glyph(id).unwrap().width);
    assert_eq!(widths, [2, 4], "five runs for two symbols");
    assert!(
        is_invalid(exporting_of_six_input_symbols(&[1, 1, 1, 1, 1, 0, 1], 2)),
        "seven runs for two symbols"
    );
    let every = exporting_of_six_input_symbols(&[0, 1, 0, 1, 0, 1, 0, 3], 6);
    assert!(is_invalid(every), "eight runs for six symbols");
    let every = exporting_of_six_input_symbols(&[0, 2, 0, 2, 0, 2], 6).unwrap();
    assert_eq!(every.n_symbols(), 6);
}

#[test]
fn a_truncated_huffman_dictionary_ends_with_invalid_data() {
    let mut data = annex_h_segment_data(2).to_vec();
    data.truncate(data.len() - 1);
    assert!(is_invalid(decode(&data, &[])));
}

const TEMPLATE_2_REFINEMENT_TEMPLATE_1: u16 = 0x1802;

#[test]
fn aggregation_of_fewer_than_one_instance_is_invalid_data() {
    for instances in [Some(0), Some(-1), None] {
        let mut coder = Coder::new(0);
        coder
            .int("IADH", Some(1))
            .int("IADW", Some(1))
            .int("IAAI", instances);
        coder.int("IADT", Some(0)).int("IADW", None);
        coder.int("IAEX", Some(0)).int("IAEX", Some(1));
        let data = segment_data(
            TEMPLATE_2_REFINEMENT_TEMPLATE_1,
            &[2, -1],
            1,
            1,
            &coder.finish(),
        );
        assert!(is_invalid(decode(&data, &[])), "{instances:?}");
    }
}

#[test]
fn an_instance_count_past_i32_is_read_whole() {
    let (symbols, side, coded_instances) = (1, 1, 2000);
    let segments = |refaggninst| {
        let dictionary = aggregates_stating(refaggninst, symbols, side, coded_instances);
        [white_symbol(side, side), dictionary]
    };
    for refaggninst in [2000, 1 << 31, (1 << 32) - 1] {
        assert_eq!(
            decode_embedded(&embedded(&segments(refaggninst))).map(|_| ()),
            Err(Jbig2Error::ExcessiveWork),
            "{refaggninst}"
        );
    }
    for refaggninst in [2000 - (1 << 32), -(1 << 31), 0, 1 << 32, (1 << 32) + 2000] {
        assert!(is_invalid_data(&segments(refaggninst)), "{refaggninst}");
    }
}

#[test]
fn a_symbol_id_past_the_symbols_decoded_so_far_is_invalid_data() {
    let mut coder = Coder::new(1);
    coder
        .int("IADH", Some(1))
        .int("IADW", Some(1))
        .int("IAAI", Some(1))
        .id(1);
    coder.int("IARDX", Some(0)).int("IARDY", Some(0));
    let data = segment_data(
        TEMPLATE_2_REFINEMENT_TEMPLATE_1,
        &[2, -1],
        2,
        2,
        &coder.finish(),
    );
    assert!(is_invalid(decode(&data, &[])));
}

#[test]
fn a_dictionary_cut_inside_its_parameters_is_invalid_data() {
    let huffman = 0x0001;
    let (template_2, refinement_template_1) = (2 << 10, 1 << 12);
    for (flags, at) in [
        (0, &TEMPLATE_0_AT[..]),
        (template_2, &TEMPLATE_0_AT[..2]),
        (REFINEMENT_AGGREGATE, &TEMPLATE_0_AT_AND_SDRAT),
        (REFINEMENT_AGGREGATE | refinement_template_1, &TEMPLATE_0_AT),
        (huffman, &[]),
    ] {
        let parameters = segment_data(flags, at, 0, 0, &[]);
        let decoded =
            |data: &[u8]| decode_embedded(&segment(0, 0, &[], data)).map(|pages| pages.len());
        assert_eq!(decoded(&parameters), Ok(0), "flags {flags:#06x}");
        for end in 0..parameters.len() {
            assert_eq!(
                decoded(&parameters[..end]),
                Err(Jbig2Error::InvalidData(
                    "symbol dictionary segment too short".into()
                )),
                "flags {flags:#06x}, {end} bytes"
            );
        }
    }
}

#[test]
fn what_the_decoder_does_not_decode_is_unsupported() {
    let context_used = segment_data(0x0100, &TEMPLATE_0_AT, 0, 0, &[0]);
    assert!(is_unsupported(decode(&context_used, &[])));
    let huffman_refinement = segment_data(0x0003, &[-1; 4], 0, 0, &[0]);
    assert!(is_unsupported(decode(&huffman_refinement, &[])));
    for user_table in [0x000D, 0x0031, 0x0041] {
        let data = segment_data(user_table, &[], 0, 0, &[0]);
        assert!(is_unsupported(decode(&data, &[])), "{user_table:#06x}");
    }
}

#[test]
fn a_huffman_dictionary_using_another_s_coding_context_is_invalid_data() {
    let huffman_context_used = segment_data(0x0101, &[], 0, 0, &[0]);
    let result = decode(&huffman_context_used, &[]);
    assert!(is_invalid(result.clone()), "{:?}", result.err());
}

#[test]
fn a_huffman_table_selection_of_2_is_invalid_data() {
    for selection in [0x0009, 0x0021] {
        let data = segment_data(selection, &[], 0, 0, &[0]);
        assert!(is_invalid(decode(&data, &[])), "{selection:#06x}");
    }
}

#[test]
fn a_huffman_collective_bitmap_past_the_end_of_the_data_is_invalid_data() {
    let mut data = annex_h_segment_data(0).to_vec();
    data.truncate(data.len() - 4);
    assert!(is_invalid(decode(&data, &[])));
}

#[test]
fn direct_coded_symbols_share_the_generic_region_contexts() {
    let symbol = Jbig2Image::new(16, 16);
    let mut coder = Coder::new(1);
    coder.int("IADH", Some(16));
    for dw in [16, 0] {
        coder.int("IADW", Some(dw)).generic(&template_0(), &symbol);
    }
    coder
        .int("IADW", None)
        .int("IAEX", Some(0))
        .int("IAEX", Some(2));
    let shared = coder.finish();
    let decoded = decode(&segment_data(0, &TEMPLATE_0_AT, 2, 2, &shared), &[]).unwrap();
    assert_eq!(glyph_rows(&decoded, 1), rows(&symbol));
}

#[test]
fn a_dictionary_of_no_symbols_codes_nothing() {
    for flags in [0x0000, 0x0001] {
        let at: &[i8] = if flags == 0 { &TEMPLATE_0_AT } else { &[] };
        let dict = decode(&segment_data(flags, at, 0, 0, &[]), &[]).unwrap();
        assert_eq!(dict.n_symbols(), 0, "{flags:#06x}");
    }
}

fn spent(data: &[u8], input: &[&SymbolDict]) -> usize {
    let limit = 1 << 20;
    let mut budget = Budget::new(limit);
    decode_symbol_dictionary(
        data,
        &SymbolTable::new(input),
        &mut with_budget(&mut budget),
    )
    .unwrap();
    limit - budget.remaining().unwrap()
}

const SLOT: usize = core::mem::size_of::<Option<Jbig2Image>>();

#[test]
fn every_bitmap_and_slot_of_a_dictionary_is_charged() {
    let mmr_collective_5x8 = 8;
    let two_lists_of_changing_elements = 2 * 4 * core::mem::size_of::<u32>();
    let symbol_5x8 = 8;
    assert_eq!(
        spent(annex_h_segment_data(0), &[]),
        2 * SLOT + mmr_collective_5x8 + two_lists_of_changing_elements + symbol_5x8,
        "Huffman, MMR"
    );

    let uncompressed_collective_12x6 = 2 * 6;
    let symbols_6x6 = 2 * 6;
    assert_eq!(
        spent(annex_h_segment_data(2), &[]),
        4 * SLOT + uncompressed_collective_12x6 + symbols_6x6,
        "Huffman, uncompressed"
    );

    let segment_16 = decode(annex_h_segment_data(16), &[]).unwrap();
    let new_slots = 2 * SLOT;
    let exported_slots = 3 * SLOT;
    let iaid_of_3_symbols = 4;
    let input_copy_6x6 = 6;
    let refined_6x6 = 6;
    let aggregate_14x6 = 2 * 6;
    assert_eq!(
        spent(annex_h_segment_data(17), &[&segment_16]),
        new_slots
            + exported_slots
            + iaid_of_3_symbols
            + input_copy_6x6
            + refined_6x6
            + aggregate_14x6,
        "refinement/aggregate"
    );
}

fn huffman_dictionary_of_mmr_classes(classes: usize) -> Vec<u8> {
    let (table_b4_dh_2, table_b2_dw_10, table_b2_oob) = ("10", "1110111", "111111");
    let table_b1_below_16 = |value: usize| format!("0{value:04b}");
    let white_1_black_1 = "001000111010";
    let vertical_0 = "1";
    let mut coded = Vec::new();
    for class in 1..=classes {
        let rows_after_the_first = 2 * class - 1;
        let bitmap = pack(&[
            &white_1_black_1.repeat(5),
            &vertical_0.repeat(10 * rows_after_the_first),
        ]);
        let bmsize = table_b1_below_16(bitmap.len());
        coded.extend(pack(&[
            table_b4_dh_2,
            table_b2_dw_10,
            table_b2_oob,
            &bmsize,
        ]));
        coded.extend(bitmap);
    }
    coded.extend(pack(&[&table_b1_below_16(0), &table_b1_below_16(classes)]));
    let standard_tables = 0x0001;
    segment_data(standard_tables, &[], classes as u32, classes as u32, &coded)
}

#[test]
fn mmr_height_classes_after_the_first_charge_only_their_bitmaps_and_slots() {
    let one_class = spent(&huffman_dictionary_of_mmr_classes(1), &[]);
    let new_and_exported_slots = 2 * 2 * SLOT;
    let collective_and_symbol_10x4 = 2 * 2 * 4;
    let collective_and_symbol_10x6 = 2 * 2 * 6;
    assert_eq!(
        spent(&huffman_dictionary_of_mmr_classes(3), &[]),
        one_class
            + new_and_exported_slots
            + collective_and_symbol_10x4
            + collective_and_symbol_10x6
    );
}
