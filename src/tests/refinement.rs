use super::arith::MqEncoder;
use super::generic::{figure_bits, pixel, rows, Rng, FIGURE_H4_A, FIGURE_H4_B};
use super::mmr::annex_h_segment_data;
use crate::arith::{ArithCx, ArithState};
use crate::arith_iaid::ArithIaidCtx;
use crate::arith_int::ArithIntCtx;
use crate::error::{Jbig2Error, Result};
use crate::image::Jbig2Image;
use crate::refinement::{decode_refinement_region, refinement_stats_size, RefinementRegionParams};

const TEST_STREAM: &[u8] = &[
    0x84, 0xC7, 0x3B, 0xFC, 0xE1, 0xA1, 0x43, 0x04, 0x02, 0x20, 0x00, 0x00, 0x41, 0x0D, 0xBB, 0x86,
    0xF4, 0x31, 0x7F, 0xFF, 0x88, 0xFF, 0x37, 0x47, 0x1A, 0xDB, 0x6A, 0xDF, 0xFF, 0xAC, 0x00, 0x00,
];

fn make_reference(w: u32, h: u32) -> Jbig2Image {
    let mut img = Jbig2Image::new(w, h);
    // Put some pattern in reference
    for x in 0..w.min(8) {
        img.set_pixel(x, 0, (x & 1) as u8);
    }
    img
}

fn make_params_t0(reference: Jbig2Image) -> RefinementRegionParams {
    RefinementRegionParams {
        gr_template: 0,
        reference,
        reference_dx: 0,
        reference_dy: 0,
        tpgron: false,
        grat: [-1, -1, -1, -1],
    }
}

fn make_params_t1(reference: Jbig2Image) -> RefinementRegionParams {
    RefinementRegionParams {
        gr_template: 1,
        reference,
        reference_dx: 0,
        reference_dy: 0,
        tpgron: false,
        grat: [0; 4],
    }
}

// --- Step 7.1: Template 0 & 1 ---

#[test]
fn template0_refine() {
    let reference = make_reference(8, 4);
    let params = make_params_t0(reference);
    let mut as_ = ArithState::new(TEST_STREAM).unwrap();
    let mut image = Jbig2Image::new(8, 4);
    let mut gr_stats = vec![0u8; refinement_stats_size(0)];

    let result = decode_refinement_region(&params, &mut as_, &mut image, &mut gr_stats);
    assert!(result.is_ok());
}

#[test]
fn template1_refine() {
    let reference = make_reference(8, 4);
    let params = make_params_t1(reference);
    let mut as_ = ArithState::new(TEST_STREAM).unwrap();
    let mut image = Jbig2Image::new(8, 4);
    let mut gr_stats = vec![0u8; refinement_stats_size(1)];

    let result = decode_refinement_region(&params, &mut as_, &mut image, &mut gr_stats);
    assert!(result.is_ok());
}

#[test]
fn template0_deterministic() {
    let ref1 = make_reference(8, 4);
    let ref2 = make_reference(8, 4);
    let params1 = make_params_t0(ref1);
    let params2 = make_params_t0(ref2);

    let mut as1 = ArithState::new(TEST_STREAM).unwrap();
    let mut img1 = Jbig2Image::new(8, 4);
    let mut stats1 = vec![0u8; refinement_stats_size(0)];
    decode_refinement_region(&params1, &mut as1, &mut img1, &mut stats1).unwrap();

    let mut as2 = ArithState::new(TEST_STREAM).unwrap();
    let mut img2 = Jbig2Image::new(8, 4);
    let mut stats2 = vec![0u8; refinement_stats_size(0)];
    decode_refinement_region(&params2, &mut as2, &mut img2, &mut stats2).unwrap();

    assert_eq!(img1.data, img2.data);
}

#[test]
fn with_offset() {
    // Reference offset should shift the reference pixels
    let reference = make_reference(8, 4);
    let mut params = make_params_t1(reference);
    params.reference_dx = 1;
    params.reference_dy = 1;

    let mut as_ = ArithState::new(TEST_STREAM).unwrap();
    let mut image = Jbig2Image::new(8, 4);
    let mut gr_stats = vec![0u8; refinement_stats_size(1)];

    decode_refinement_region(&params, &mut as_, &mut image, &mut gr_stats).unwrap();
}

#[test]
fn stats_size_values() {
    assert_eq!(refinement_stats_size(0), 8192);
    assert_eq!(refinement_stats_size(1), 1024);
}

// --- Step 7.2: TPGRON ---

#[test]
fn tpgron_prediction() {
    let reference = make_reference(8, 4);
    let mut params = make_params_t1(reference);
    params.tpgron = true;

    let mut as_ = ArithState::new(TEST_STREAM).unwrap();
    let mut image = Jbig2Image::new(8, 4);
    let mut gr_stats = vec![0u8; refinement_stats_size(1)];

    let result = decode_refinement_region(&params, &mut as_, &mut image, &mut gr_stats);
    assert!(result.is_ok());
}

#[test]
fn tpgron_template0() {
    let reference = make_reference(8, 4);
    let mut params = make_params_t0(reference);
    params.tpgron = true;

    let mut as_ = ArithState::new(TEST_STREAM).unwrap();
    let mut image = Jbig2Image::new(8, 4);
    let mut gr_stats = vec![0u8; refinement_stats_size(0)];

    decode_refinement_region(&params, &mut as_, &mut image, &mut gr_stats).unwrap();
}

#[test]
fn tpgron_implicit_value_uniform_ref() {
    // All-white reference → implicit values should all be 0
    let reference = Jbig2Image::new(8, 4); // all zeros
    let mut params = make_params_t1(reference);
    params.tpgron = true;

    let mut as_ = ArithState::new(TEST_STREAM).unwrap();
    let mut image = Jbig2Image::new(8, 4);
    let mut gr_stats = vec![0u8; refinement_stats_size(1)];

    decode_refinement_region(&params, &mut as_, &mut image, &mut gr_stats).unwrap();
}

fn annex_h1_symbol_dictionary_17() -> (ArithState<'static>, [u8; 4]) {
    let data = annex_h_segment_data(17);
    assert_eq!(
        data[..2],
        [0x08, 0x02],
        "refinement/aggregate, SDRTEMPLATE 0"
    );
    let sdrat = [data[4], data[5], data[6], data[7]];
    (ArithState::new(&data[16..]).unwrap(), sdrat)
}

pub(super) fn image(rows: &[impl AsRef<str>]) -> Jbig2Image {
    let mut image = Jbig2Image::new(rows[0].as_ref().len() as u32, rows.len() as u32);
    for (y, line) in rows.iter().enumerate() {
        for (x, cell) in line.as_ref().chars().enumerate() {
            image.set_pixel(x as u32, y as u32, u8::from(cell == '#'));
        }
    }
    image
}

#[test]
fn annex_h1_symbol_dictionary_refines_figure_h12_a_into_b() {
    let (mut state, sdrat) = annex_h1_symbol_dictionary_17();
    assert_eq!(sdrat, [0xFF; 4], "RA1 and RA2 at (-1, -1)");
    let (mut iadh, mut iadw, mut iaai) =
        (ArithIntCtx::new(), ArithIntCtx::new(), ArithIntCtx::new());
    let (mut iardx, mut iardy) = (ArithIntCtx::new(), ArithIntCtx::new());
    let mut iaid = ArithIaidCtx::new(2).unwrap();

    assert_eq!(iadh.decode(&mut state).unwrap(), Some(6));
    assert_eq!(iadw.decode(&mut state).unwrap(), Some(6));
    assert_eq!(iaai.decode(&mut state).unwrap(), Some(1));
    assert_eq!(iaid.decode(&mut state).unwrap(), 0);
    assert_eq!(iardx.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iardy.decode(&mut state).unwrap(), Some(0));

    let params = RefinementRegionParams {
        gr_template: 0,
        reference: image(&FIGURE_H4_B),
        reference_dx: 0,
        reference_dy: 0,
        tpgron: false,
        grat: sdrat.map(|b| b as i8),
    };
    let mut refined = Jbig2Image::new(6, 6);
    let mut stats = vec![0; refinement_stats_size(0)];
    decode_refinement_region(&params, &mut state, &mut refined, &mut stats).unwrap();
    assert_eq!(rows(&refined), FIGURE_H4_A, "Figure H.12 b)");

    assert_eq!(iadw.decode(&mut state).unwrap(), Some(8));
    assert_eq!(iaai.decode(&mut state).unwrap(), Some(2));
}

const FIGURE_H2: [&str; 8] = [
    "####.", "#...#", "#...#", "#...#", "####.", "#....", "#....", "#....",
];

#[test]
fn annex_h1_text_region_refines_figure_h12_b_into_h2() {
    let data = annex_h_segment_data(18);
    assert_eq!(data[17..19], [0x8C, 0x12], "SBREFINE, SBRTEMPLATE 1");
    let mut state = ArithState::new(&data[23..]).unwrap();
    let mut iadt = ArithIntCtx::new();
    let mut iafs = ArithIntCtx::new();
    let mut iads = ArithIntCtx::new();
    let mut iari = ArithIntCtx::new();
    let mut iardw = ArithIntCtx::new();
    let mut iardh = ArithIntCtx::new();
    let mut iardx = ArithIntCtx::new();
    let mut iardy = ArithIntCtx::new();
    let mut iaid = ArithIaidCtx::new(2).unwrap();

    assert_eq!(iadt.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iadt.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iafs.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iaid.decode(&mut state).unwrap(), 1);
    assert_eq!(iari.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iads.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iaid.decode(&mut state).unwrap(), 0);
    assert_eq!(iari.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iads.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iaid.decode(&mut state).unwrap(), 1);
    assert_eq!(iari.decode(&mut state).unwrap(), Some(1));
    assert_eq!(iardw.decode(&mut state).unwrap(), Some(-1));
    assert_eq!(iardh.decode(&mut state).unwrap(), Some(2));
    assert_eq!(iardx.decode(&mut state).unwrap(), Some(1));
    assert_eq!(iardy.decode(&mut state).unwrap(), Some(-2));

    let params = RefinementRegionParams {
        gr_template: 1,
        reference: image(&FIGURE_H4_A),
        reference_dx: (-1i32).div_euclid(2) + 1,
        reference_dy: 2i32.div_euclid(2) - 2,
        tpgron: false,
        grat: [0; 4],
    };
    assert_eq!((params.reference_dx, params.reference_dy), (0, -1));
    let mut refined = Jbig2Image::new(5, 8);
    let mut stats = vec![0; refinement_stats_size(1)];
    decode_refinement_region(&params, &mut state, &mut refined, &mut stats).unwrap();
    assert_eq!(rows(&refined), FIGURE_H2, "Figure H.2");

    assert_eq!(iads.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iaid.decode(&mut state).unwrap(), 2);
    assert_eq!(iari.decode(&mut state).unwrap(), Some(0));
    assert_eq!(iads.decode(&mut state).unwrap(), None);
}

fn encode_decisions(decisions: &[(usize, u8)], contexts: usize) -> Vec<u8> {
    let mut encoder = MqEncoder::new();
    let mut stats = vec![0; contexts];
    for &(cx, d) in decisions {
        encoder.encode(&mut stats[cx], d);
    }
    encoder.flush()
}

#[test]
fn tpgron_predicts_pixels_whose_reference_neighbourhood_is_uniform() {
    let reference = image(&["######", "######", "######", "######", "#####."]);
    let sltp = 0b0000_001000;
    let data = encode_decisions(
        &[
            (sltp, 1),
            (sltp, 1),
            (0b0110_111111, 1),
            (0b1111_111111, 0),
            (0b1110_111111, 0),
            (0b1100_111111, 1),
            (sltp, 1),
            (0b0101_111110, 0),
        ],
        refinement_stats_size(1),
    );
    let params = RefinementRegionParams {
        gr_template: 1,
        reference,
        reference_dx: -1,
        reference_dy: -1,
        tpgron: true,
        grat: [0; 4],
    };
    let mut state = ArithState::new(&data).unwrap();
    let mut refined = Jbig2Image::new(4, 3);
    let mut stats = vec![0; refinement_stats_size(1)];
    decode_refinement_region(&params, &mut state, &mut refined, &mut stats).unwrap();
    assert_eq!(rows(&refined), ["####", "#..#", "###."]);
}

const TEMPLATES: [([&str; 2], [&str; 3]); 2] = [
    (["1XX", "XO "], ["2XX", "XXX", "XXX"]),
    (["XXX", "XO "], [" X ", "XXX", " XX"]),
];

const SLTP_FIGURES: [([&str; 2], [&str; 3]); 2] = [
    (["000", "0O "], ["000", "010", "000"]),
    (["000", "0O "], [" 0 ", "010", " 00"]),
];

const NOMINAL_GRAT: [i8; 4] = [-1, -1, -1, -1];

#[derive(Clone, Copy)]
enum Source {
    Region,
    Reference,
}

fn template_pixels(params: &RefinementRegionParams) -> Vec<(Source, i64, i64)> {
    let (region, reference) = &TEMPLATES[usize::from(params.gr_template)];
    let at = |i: usize| (i64::from(params.grat[i]), i64::from(params.grat[i + 1]));
    let mut pixels = Vec::new();
    for (dy, line) in (-1..=0).zip(region) {
        for (column, cell) in line.chars().enumerate() {
            match cell {
                'X' => pixels.push((Source::Region, column as i64 - 1, dy)),
                '1' => pixels.push((Source::Region, at(0).0, at(0).1)),
                _ => {}
            }
        }
    }
    for (dy, line) in (-1..=1).zip(reference) {
        for (column, cell) in line.chars().enumerate() {
            match cell {
                'X' => pixels.push((Source::Reference, column as i64 - 1, dy)),
                '2' => pixels.push((Source::Reference, at(2).0, at(2).1)),
                _ => {}
            }
        }
    }
    pixels
}

fn sltp_context(template: u8) -> usize {
    let (region, reference) = &SLTP_FIGURES[usize::from(template)];
    figure_bits(region.concat().chars().chain(reference.concat().chars()))
}

fn reference_pixel(params: &RefinementRegionParams, x: i64, y: i64) -> u8 {
    let x = x - i64::from(params.reference_dx);
    let y = y - i64::from(params.reference_dy);
    pixel(&params.reference, x, y)
}

fn context(params: &RefinementRegionParams, region: &Jbig2Image, x: i64, y: i64) -> usize {
    template_pixels(params)
        .iter()
        .fold(0, |cx, &(source, dx, dy)| {
            let value = match source {
                Source::Region => pixel(region, x + dx, y + dy),
                Source::Reference => reference_pixel(params, x + dx, y + dy),
            };
            cx << 1 | usize::from(value)
        })
}

fn tpgr_value(params: &RefinementRegionParams, x: i64, y: i64) -> Option<u8> {
    let centre = reference_pixel(params, x, y);
    let uniform = (-1..=1)
        .flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
        .all(|(dx, dy)| reference_pixel(params, x + dx, y + dy) == centre);
    uniform.then_some(centre)
}

fn encode(params: &RefinementRegionParams, image: &Jbig2Image) -> Vec<u8> {
    let mut encoder = MqEncoder::new();
    let mut stats = vec![0; refinement_stats_size(params.gr_template)];
    encode_into(&mut encoder, &mut stats, params, image);
    encoder.flush()
}

pub(super) fn encode_into(
    encoder: &mut MqEncoder,
    stats: &mut [ArithCx],
    params: &RefinementRegionParams,
    image: &Jbig2Image,
) {
    let mut ltp = false;
    for y in 0..i64::from(image.height) {
        if params.tpgron {
            let typical = (0..i64::from(image.width)).all(|x| {
                tpgr_value(params, x, y).map_or(true, |value| value == pixel(image, x, y))
            });
            let sltp = typical != ltp;
            encoder.encode(&mut stats[sltp_context(params.gr_template)], u8::from(sltp));
            ltp = typical;
        }
        for x in 0..i64::from(image.width) {
            if ltp && tpgr_value(params, x, y).is_some() {
                continue;
            }
            let cx = context(params, image, x, y);
            encoder.encode(&mut stats[cx], pixel(image, x, y));
        }
    }
}

fn try_decode(
    params: &RefinementRegionParams,
    data: &[u8],
    image: &mut Jbig2Image,
    contexts: usize,
) -> Result<()> {
    let mut state = ArithState::new(data).unwrap();
    let mut stats = vec![0; contexts];
    decode_refinement_region(params, &mut state, image, &mut stats)
}

fn decode(params: &RefinementRegionParams, data: &[u8], width: u32, height: u32) -> Jbig2Image {
    let mut image = Jbig2Image::new(width, height);
    let contexts = refinement_stats_size(params.gr_template);
    try_decode(params, data, &mut image, contexts).unwrap();
    image
}

fn blobs(rng: &mut Rng, width: u32, height: u32) -> Jbig2Image {
    let mut image = Jbig2Image::new(width, height);
    if rng.below(4) == 0 {
        image.clear(1);
    }
    for _ in 0..rng.below(8) {
        let (left, top) = (rng.below(u64::from(width)), rng.below(u64::from(height)));
        let (w, h) = (1 + rng.below(12), 1 + rng.below(6));
        let value = rng.below(2) as u8;
        for y in top..(top + h).min(u64::from(height)) {
            for x in left..(left + w).min(u64::from(width)) {
                image.set_pixel(x as u32, y as u32, value);
            }
        }
    }
    image
}

fn refined_from(
    rng: &mut Rng,
    params: &RefinementRegionParams,
    width: u32,
    height: u32,
) -> Jbig2Image {
    let mut image = Jbig2Image::new(width, height);
    let noise = rng.below(5);
    for y in 0..height {
        for x in 0..width {
            let flip = u8::from(rng.below(32) < noise);
            image.set_pixel(x, y, reference_pixel(params, x.into(), y.into()) ^ flip);
        }
    }
    image
}

fn offset(rng: &mut Rng) -> i32 {
    match rng.below(8) {
        0 => [i32::MIN, i32::MAX, -300, 300][rng.below(4) as usize],
        _ => rng.below(9) as i32 - 4,
    }
}

fn random_params(rng: &mut Rng, template: u8, tpgron: bool) -> RefinementRegionParams {
    let mut grat = NOMINAL_GRAT;
    if template == 0 && rng.below(2) == 0 {
        let (x, y) = rng.at_pixel();
        grat[0] = x;
        grat[1] = y;
    }
    if template == 0 && rng.below(2) == 0 {
        let wide = rng.below(4) == 0;
        for at in &mut grat[2..] {
            *at = if wide {
                rng.below(256) as u8 as i8
            } else {
                rng.below(7) as i8 - 3
            };
        }
    }
    let (width, height) = (1 + rng.below(40) as u32, 1 + rng.below(14) as u32);
    RefinementRegionParams {
        gr_template: template,
        reference: blobs(rng, width, height),
        reference_dx: offset(rng),
        reference_dy: offset(rng),
        tpgron,
        grat,
    }
}

#[test]
fn the_sltp_contexts_are_figures_14_and_15_gathered_as_the_template_is() {
    assert_eq!(sltp_context(1), 0b0000001000, "6.3.5.6 3) c) iii) EXAMPLE");
    for template in 0..2u8 {
        let (region, reference) = &SLTP_FIGURES[usize::from(template)];
        let params = RefinementRegionParams {
            gr_template: template,
            reference: image(&reference.map(|line| line.replace('1', "#"))),
            reference_dx: 0,
            reference_dy: 0,
            tpgron: true,
            grat: NOMINAL_GRAT,
        };
        let refined = image(&region.map(|line| line.replace('1', "#")));
        let cx = context(&params, &refined, 1, 1);
        assert_eq!(cx, sltp_context(template), "template {template}");
    }
}

#[test]
fn decodes_what_the_test_encoder_wrote() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for case in 0..800 {
        let params = random_params(&mut rng, (case % 2) as u8, case % 4 >= 2);
        let width = 1 + rng.below(40) as u32;
        let height = 1 + rng.below(14) as u32;
        let image = refined_from(&mut rng, &params, width, height);

        let coded = encode(&params, &image);
        let decoded = decode(&params, &coded, width, height);
        assert_eq!(rows(&decoded), rows(&image), "case {case}: {params:?}");
    }
}

#[test]
fn tpgron_predicts_rows_in_the_test_encoder_data() {
    let mut rng = Rng(5);
    let mut predicted = 0;
    for case in 0..200 {
        let mut params = random_params(&mut rng, (case % 2) as u8, true);
        params.reference_dx = rng.below(5) as i32 - 2;
        params.reference_dy = rng.below(5) as i32 - 2;
        let (width, height) = (params.reference.width, params.reference.height);
        let image = refined_from(&mut rng, &params, width, height);
        predicted += (0..i64::from(height))
            .filter(|&y| {
                (0..i64::from(width))
                    .all(|x| tpgr_value(&params, x, y).map_or(true, |v| v == pixel(&image, x, y)))
                    && (0..i64::from(width)).any(|x| tpgr_value(&params, x, y).is_some())
            })
            .count();

        let coded = encode(&params, &image);
        assert_eq!(
            rows(&decode(&params, &coded, width, height)),
            rows(&image),
            "case {case}"
        );
    }
    assert!(predicted > 200, "{predicted} rows with predicted pixels");
}

#[test]
fn pixels_decoded_in_the_sltp_context_share_it_with_sltp() {
    for template in 0..2u8 {
        let mut reference = Jbig2Image::new(40, 12);
        for y in (1..12).step_by(3) {
            for x in (1..40).step_by(4) {
                reference.set_pixel(x, y, 1);
            }
        }
        let params = RefinementRegionParams {
            gr_template: template,
            reference,
            reference_dx: 0,
            reference_dy: 0,
            tpgron: true,
            grat: NOMINAL_GRAT,
        };
        let mut image = Jbig2Image::new(40, 12);
        for y in (1..12).step_by(3) {
            for x in (1..40).step_by(8) {
                image.set_pixel(x, y, 1);
            }
        }
        let shared = (0..12)
            .flat_map(|y| (0..40).map(move |x| (x, y)))
            .filter(|&(x, y)| context(&params, &image, x, y) == sltp_context(template))
            .count();
        assert!(
            shared >= 8,
            "template {template}: {shared} pixels in the SLTP context"
        );

        let coded = encode(&params, &image);
        assert_eq!(
            rows(&decode(&params, &coded, 40, 12)),
            rows(&image),
            "template {template}"
        );
    }
}

#[test]
fn every_pixel_of_the_region_is_written() {
    let mut rng = Rng(11);
    for template in 0..2u8 {
        for tpgron in [false, true] {
            let params = random_params(&mut rng, template, tpgron);
            let image = refined_from(&mut rng, &params, 21, 9);
            let coded = encode(&params, &image);
            let mut decoded = Jbig2Image::new(21, 9);
            decoded.clear(1);
            let contexts = refinement_stats_size(template);
            try_decode(&params, &coded, &mut decoded, contexts).unwrap();
            assert_eq!(
                rows(&decoded),
                rows(&image),
                "template {template}, TPGRON {tpgron}"
            );
        }
    }
}

fn params_with_grat(template: u8, grat: [i8; 4]) -> RefinementRegionParams {
    RefinementRegionParams {
        gr_template: template,
        reference: Jbig2Image::new(8, 4),
        reference_dx: 0,
        reference_dy: 0,
        tpgron: false,
        grat,
    }
}

#[test]
fn a_template_above_1_is_invalid_data() {
    let params = params_with_grat(2, NOMINAL_GRAT);
    let result = try_decode(&params, TEST_STREAM, &mut Jbig2Image::new(8, 4), 8192);
    assert!(
        matches!(result, Err(Jbig2Error::InvalidData(_))),
        "{result:?}"
    );
}

#[test]
fn too_few_contexts_is_an_internal_error() {
    for template in 0..2u8 {
        let params = params_with_grat(template, NOMINAL_GRAT);
        let contexts = refinement_stats_size(template) - 1;
        let result = try_decode(&params, TEST_STREAM, &mut Jbig2Image::new(8, 4), contexts);
        assert!(
            matches!(result, Err(Jbig2Error::InternalError(_))),
            "{result:?}"
        );
    }
}

#[test]
fn ra1_outside_figure_7_is_invalid_data() {
    for (x, y) in [
        (0, 0),
        (1, 0),
        (127, 0),
        (0, 1),
        (-1, 1),
        (5, 3),
        (-128, 127),
    ] {
        let params = params_with_grat(0, [x, y, -1, -1]);
        let result = try_decode(&params, TEST_STREAM, &mut Jbig2Image::new(8, 4), 8192);
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "RA1 ({x}, {y}): {result:?}"
        );
    }
}

#[test]
fn ra1_anywhere_in_figure_7_and_ra2_anywhere_are_accepted() {
    let ra1 = [
        (-1, 0),
        (-128, 0),
        (0, -1),
        (127, -1),
        (-128, -128),
        (127, -128),
    ];
    let ra2 = [(0, 0), (127, 127), (-128, -128), (5, 3), (0, 1)];
    for (x1, y1) in ra1 {
        for (x2, y2) in ra2 {
            let params = params_with_grat(0, [x1, y1, x2, y2]);
            let result = try_decode(&params, TEST_STREAM, &mut Jbig2Image::new(8, 4), 8192);
            assert!(
                result.is_ok(),
                "RA1 ({x1}, {y1}), RA2 ({x2}, {y2}): {result:?}"
            );
        }
    }
}

#[test]
fn grat_is_not_read_by_template_1() {
    let params = params_with_grat(1, [0, 0, 0, 0]);
    let result = try_decode(&params, TEST_STREAM, &mut Jbig2Image::new(8, 4), 1024);
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn tpgron_reads_the_reference_outside_its_bounds_as_0() {
    let sltp = 0b0000_001000;
    let data = encode_decisions(
        &[
            (sltp, 1),
            (sltp, 1),
            (0b0000_000000, 1),
            (0b0001_000000, 0),
            (0b0000_000000, 1),
            (0b0001_000000, 0),
        ],
        refinement_stats_size(1),
    );
    let params = RefinementRegionParams {
        gr_template: 1,
        reference: image(&["...."]),
        reference_dx: 0,
        reference_dy: 0,
        tpgron: true,
        grat: [0; 4],
    };
    let mut refined = Jbig2Image::new(4, 2);
    refined.clear(1);
    try_decode(&params, &data, &mut refined, refinement_stats_size(1)).unwrap();
    assert_eq!(rows(&refined), ["....", "#.#."]);
}

#[test]
fn tpgron_decodes_a_pixel_whose_neighbourhood_is_not_uniform() {
    let sltp = 0b0000_001000;
    let data = encode_decisions(
        &[(sltp, 1), (0b0000_000001, 0), (sltp, 0), (0b0000_000100, 0)],
        refinement_stats_size(1),
    );
    let params = RefinementRegionParams {
        gr_template: 1,
        reference: image(&["############", "......######"]),
        reference_dx: 1,
        reference_dy: 1,
        tpgron: true,
        grat: [0; 4],
    };
    let mut refined = Jbig2Image::new(1, 2);
    try_decode(&params, &data, &mut refined, refinement_stats_size(1)).unwrap();
    assert_eq!(rows(&refined), [".", "."]);
}
