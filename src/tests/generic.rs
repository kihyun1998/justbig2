use super::arith::MqEncoder;
use super::mmr::{annex_h_generic_region, annex_h_segment_data, row};
use crate::arith::{ArithCx, ArithState};
use crate::arith_int::ArithIntCtx;
use crate::error::{Jbig2Error, Result};
use crate::generic::{decode_generic_region, stats_size, GenericRegionParams};
use crate::image::Jbig2Image;
use crate::mmr::decode_generic_mmr;

use super::arith::TEST_STREAM;

const NOMINAL_AT: [[i8; 8]; 4] = [
    [3, -1, -3, -1, 2, -2, -2, -2],
    [3, -1, 0, 0, 0, 0, 0, 0],
    [2, -1, 0, 0, 0, 0, 0, 0],
    [2, -1, 0, 0, 0, 0, 0, 0],
];

fn make_default_params(template: u8) -> GenericRegionParams {
    GenericRegionParams {
        mmr: false,
        gb_template: template,
        tpgdon: false,
        use_skip: false,
        ext_template: false,
        gbat: NOMINAL_AT[usize::from(template)],
    }
}

fn at_pixels(template: u8) -> usize {
    if template == 0 {
        4
    } else {
        1
    }
}

fn try_decode(
    params: &GenericRegionParams,
    data: &[u8],
    image: &mut Jbig2Image,
    contexts: usize,
) -> Result<()> {
    let mut state = ArithState::new(data).unwrap();
    let mut stats = vec![0; contexts];
    decode_generic_region(params, &mut state, image, &mut stats)
}

fn decode(params: &GenericRegionParams, data: &[u8], width: u32, height: u32) -> Jbig2Image {
    let mut image = Jbig2Image::new(width, height);
    try_decode(params, data, &mut image, stats_size(params.gb_template)).unwrap();
    image
}

pub(super) fn rows(image: &Jbig2Image) -> Vec<String> {
    (0..image.height).map(|y| row(image, y)).collect()
}

#[test]
fn parse_params() {
    let flags = 0b0000_0101; // MMR=1, GBTEMPLATE=2, TPGDON=0
    let (p, gbat_size) = GenericRegionParams::parse(flags);
    assert!(p.mmr);
    assert_eq!(p.gb_template, 2);
    assert!(!p.tpgdon);
    assert_eq!(gbat_size, 0); // MMR → no GBAT

    let flags2 = 0b0000_1000; // MMR=0, GBTEMPLATE=0, TPGDON=1
    let (p2, gbat_size2) = GenericRegionParams::parse(flags2);
    assert!(!p2.mmr);
    assert_eq!(p2.gb_template, 0);
    assert!(p2.tpgdon);
    assert_eq!(gbat_size2, 8);

    let flags3 = 0b0000_0010; // MMR=0, GBTEMPLATE=1
    let (_, gbat_size3) = GenericRegionParams::parse(flags3);
    assert_eq!(gbat_size3, 2);
}

#[test]
fn exttemplate_is_bit_4_and_lengthens_template_0_at_flags() {
    let (params, at_flags) = GenericRegionParams::parse(0b0001_0000);
    assert!(params.ext_template);
    assert_eq!((params.gb_template, at_flags), (0, 32));

    for (flags, length) in [(0b0001_0010, 2), (0b0001_0110, 2), (0b0001_0001, 0)] {
        let (params, at_flags) = GenericRegionParams::parse(flags);
        assert!(params.ext_template);
        assert_eq!(at_flags, length, "{flags:#010b}");
    }
    assert!(!GenericRegionParams::parse(0b1110_1111).0.ext_template);
}

#[test]
fn template_0_with_exttemplate_is_unsupported() {
    let mut params = make_default_params(0);
    params.ext_template = true;
    let result = try_decode(&params, TEST_STREAM, &mut Jbig2Image::new(8, 4), 1 << 16);
    assert!(
        matches!(result, Err(Jbig2Error::UnsupportedFeature(_))),
        "{result:?}"
    );
}

#[test]
fn exttemplate_leaves_templates_1_to_3_as_they_are() {
    for template in 1..4u8 {
        let mut params = make_default_params(template);
        let without = decode(&params, TEST_STREAM, 16, 4);
        params.ext_template = true;
        assert_eq!(decode(&params, TEST_STREAM, 16, 4).data, without.data);
    }
}

#[test]
fn set_gbat_reads_signed_bytes_in_order() {
    let mut params = make_default_params(0);
    params.set_gbat(&[0xFD, 0xFF, 0x02, 0x80, 0x7F, 0x00, 0x01, 0xFE]);
    assert_eq!(params.gbat, [-3, -1, 2, -128, 127, 0, 1, -2]);

    let mut params = make_default_params(1);
    params.set_gbat(&[0x05, 0xFB]);
    assert_eq!(params.gbat, [5, -5, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn template0_basic() {
    decode(&make_default_params(0), TEST_STREAM, 8, 4);
}

#[test]
fn template0_deterministic() {
    let params = make_default_params(0);
    assert_eq!(
        decode(&params, TEST_STREAM, 8, 4).data,
        decode(&params, TEST_STREAM, 8, 4).data
    );
}

#[test]
fn template0_with_moved_at_pixel() {
    let mut params = make_default_params(0);
    params.gbat[0] = 2;
    decode(&params, TEST_STREAM, 8, 4);
}

#[test]
fn template1_basic() {
    decode(&make_default_params(1), TEST_STREAM, 16, 4);
}

#[test]
fn template2_basic() {
    decode(&make_default_params(2), TEST_STREAM, 16, 4);
}

#[test]
fn template3_basic() {
    decode(&make_default_params(3), TEST_STREAM, 16, 4);
}

#[test]
fn tpgd_skip_identical_rows() {
    let mut params = make_default_params(2);
    params.tpgdon = true;
    decode(&params, TEST_STREAM, 8, 8);
}

#[test]
fn tpgd_all_templates() {
    for t in 0..4u8 {
        let mut params = make_default_params(t);
        params.tpgdon = true;
        try_decode(
            &params,
            TEST_STREAM,
            &mut Jbig2Image::new(8, 4),
            stats_size(t),
        )
        .unwrap_or_else(|e| panic!("TPGD template {t} failed: {e}"));
    }
}

#[test]
fn mmr_mode_decode() {
    // EOFB-only stream → all white via MMR
    let data = vec![0x00, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut image = Jbig2Image::new(16, 4);
    decode_generic_mmr(&data, &mut image).unwrap();

    for y in 0..4 {
        for x in 0..16 {
            assert_eq!(image.get_pixel(x, y), 0);
        }
    }
}

#[test]
fn stats_size_values() {
    assert_eq!(stats_size(0), 65536);
    assert_eq!(stats_size(1), 8192);
    assert_eq!(stats_size(2), 1024);
    assert_eq!(stats_size(3), 1024);
}

#[test]
fn zero_width_image() {
    decode(&make_default_params(0), TEST_STREAM, 0, 4);
}

#[test]
fn a_template_above_3_is_invalid_data() {
    let params = make_default_params(0);
    for template in [4, 7, 255] {
        let mut params = params.clone();
        params.gb_template = template;
        let result = try_decode(&params, TEST_STREAM, &mut Jbig2Image::new(8, 4), 1 << 16);
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "{template}: {result:?}"
        );
    }
}

#[test]
fn too_few_contexts_is_an_internal_error() {
    for template in 0..4 {
        let params = make_default_params(template);
        let contexts = stats_size(template) - 1;
        let result = try_decode(&params, TEST_STREAM, &mut Jbig2Image::new(8, 4), contexts);
        assert!(
            matches!(result, Err(Jbig2Error::InternalError(_))),
            "{template}: {result:?}"
        );
    }
}

#[test]
fn an_at_pixel_outside_figure_7_is_invalid_data() {
    for template in 0..4u8 {
        for at in 0..at_pixels(template) {
            for (x, y) in [(0, 0), (1, 0), (127, 0), (0, 1), (-1, 1), (-128, 127)] {
                let mut params = make_default_params(template);
                params.gbat[2 * at] = x;
                params.gbat[2 * at + 1] = y;
                let mut image = Jbig2Image::new(8, 4);
                let result = try_decode(&params, TEST_STREAM, &mut image, stats_size(template));
                assert!(
                    matches!(result, Err(Jbig2Error::InvalidData(_))),
                    "template {template} A{} at ({x}, {y}): {result:?}",
                    at + 1
                );
            }
        }
    }
}

#[test]
fn an_at_pixel_anywhere_in_figure_7_is_accepted() {
    for template in 0..4u8 {
        for (x, y) in [
            (-1, 0),
            (-128, 0),
            (-128, -128),
            (127, -128),
            (127, -1),
            (0, -1),
        ] {
            let mut params = make_default_params(template);
            params.gbat[0] = x;
            params.gbat[1] = y;
            decode(&params, TEST_STREAM, 8, 4);
        }
    }
}

#[test]
fn at_pixels_unused_by_templates_1_to_3_are_not_checked() {
    for template in 1..4u8 {
        let mut params = make_default_params(template);
        params.gbat[2..].copy_from_slice(&[0, 0, 1, 0, 0, 1]);
        decode(&params, TEST_STREAM, 8, 4);
    }
}

#[test]
fn annex_h1_generic_region_decodes_to_figure_h6() {
    let (params, image, coded) = annex_h_generic_region(11);
    assert_eq!((params.gb_template, params.tpgdon), (0, true));
    assert_eq!(params.gbat, NOMINAL_AT[0]);

    let image = decode(&params, coded, image.width, image.height);

    assert_eq!(rows(&image), figure_h6());
}

pub(super) fn figure_h6() -> Vec<String> {
    let edge = "#".repeat(54);
    let side = format!("##{}##", ".".repeat(50));
    let mut figure_h6 = vec![edge.clone(); 2];
    figure_h6.extend(vec![side; 40]);
    figure_h6.extend(vec![edge; 2]);
    figure_h6
}

pub(super) const FIGURE_H4_A: [&str; 6] =
    [".####.", "#....#", "#.....", "#.....", "#....#", ".####."];

pub(super) const FIGURE_H4_B: [&str; 6] =
    [".####.", ".....#", ".#####", "#....#", "#....#", ".#####"];

struct SymbolDictionary {
    state: ArithState<'static>,
    iadh: ArithIntCtx,
    iadw: ArithIntCtx,
    iaex: ArithIntCtx,
    params: GenericRegionParams,
    stats: Vec<u8>,
}

impl SymbolDictionary {
    fn new(number: u32) -> Self {
        let data = annex_h_segment_data(number);
        assert_eq!(
            data[..2],
            [0x08, 0x00],
            "arithmetic, SDTEMPLATE 2, no refinement"
        );
        let mut params = make_default_params(2);
        params.set_gbat(&data[2..4]);
        SymbolDictionary {
            state: ArithState::new(&data[12..]).unwrap(),
            iadh: ArithIntCtx::new(),
            iadw: ArithIntCtx::new(),
            iaex: ArithIntCtx::new(),
            params,
            stats: vec![0; stats_size(2)],
        }
    }

    fn bitmap(&mut self, width: u32, height: u32) -> Vec<String> {
        let mut image = Jbig2Image::new(width, height);
        decode_generic_region(&self.params, &mut self.state, &mut image, &mut self.stats).unwrap();
        rows(&image)
    }
}

#[test]
fn annex_h1_third_page_symbol_decodes_as_h1_describes() {
    let mut dict = SymbolDictionary::new(16);
    assert_eq!(dict.params.gbat[..2], [2, -1]);

    assert_eq!(dict.iadh.decode(&mut dict.state).unwrap(), Some(6));
    assert_eq!(dict.iadw.decode(&mut dict.state).unwrap(), Some(6));
    assert_eq!(dict.bitmap(6, 6), FIGURE_H4_B, "Figure H.12 a)");
    assert_eq!(dict.iadw.decode(&mut dict.state).unwrap(), None);
    assert_eq!(dict.iaex.decode(&mut dict.state).unwrap(), Some(0));
    assert_eq!(dict.iaex.decode(&mut dict.state).unwrap(), Some(1));
}

#[test]
fn annex_h1_second_page_symbols_share_their_contexts() {
    let mut dict = SymbolDictionary::new(9);

    assert_eq!(dict.iadh.decode(&mut dict.state).unwrap(), Some(6));
    assert_eq!(dict.iadw.decode(&mut dict.state).unwrap(), Some(6));
    assert_eq!(dict.bitmap(6, 6), FIGURE_H4_A);
    assert_eq!(dict.iadw.decode(&mut dict.state).unwrap(), Some(0));
    assert_eq!(dict.bitmap(6, 6), FIGURE_H4_B);
    assert_eq!(dict.iadw.decode(&mut dict.state).unwrap(), None);
    assert_eq!(dict.iaex.decode(&mut dict.state).unwrap(), Some(0));
    assert_eq!(dict.iaex.decode(&mut dict.state).unwrap(), Some(2));
}

#[test]
fn annex_h1_pattern_dictionary_template_3_matches_its_mmr_twin() {
    let arithmetic = annex_h_segment_data(12);
    let mmr = annex_h_segment_data(5);
    assert_eq!(arithmetic[..7], [0x06, 4, 4, 0, 0, 0, 15], "HDTEMPLATE 3");
    assert_eq!(mmr[..7], [0x01, 4, 4, 0, 0, 0, 15], "HDMMR");

    let mut params = make_default_params(3);
    params.gbat[..2].copy_from_slice(&[-4, 0]);
    let image = decode(&params, &arithmetic[7..], 64, 4);

    let mut twin = Jbig2Image::new(64, 4);
    decode_generic_mmr(&mmr[7..], &mut twin).unwrap();
    assert!(twin.data.iter().any(|&b| b != 0));
    assert_eq!(rows(&image), rows(&twin), "Figure H.7");
}

const TEMPLATES: [[&str; 3]; 4] = [
    ["  4XXX3 ", " 2XXXXX1", "XXXXO   "],
    ["  XXXX ", " XXXXX1", "XXXO   "],
    [" XXX ", "XXXX1", "XXO  "],
    ["", " XXXXX1", "XXXXO  "],
];

const SLTP_FIGURES: [[&str; 3]; 4] = [
    ["  10011 ", " 0110010", "0101O   "],
    ["  0011 ", " 110010", "101O   "],
    [" 001 ", "11001", "01O  "],
    ["", " 011001", "0101O  "],
];

fn origin(figure: &[&str; 3]) -> i64 {
    figure[2].find('O').unwrap() as i64
}

fn template_pixels(template: u8, gbat: &[i16; 8]) -> Vec<(i64, i64)> {
    let figure = &TEMPLATES[usize::from(template)];
    let mut pixels = Vec::new();
    for (dy, line) in (-2..=0).zip(figure) {
        for (column, cell) in line.chars().enumerate() {
            let dx = column as i64 - origin(figure);
            match cell {
                'X' => pixels.push((dx, dy)),
                '1'..='4' => {
                    let at = 2 * (cell as usize - '1' as usize);
                    pixels.push((i64::from(gbat[at]), i64::from(gbat[at + 1])));
                }
                _ => {}
            }
        }
    }
    pixels
}

pub(super) fn sltp_context(template: u8) -> usize {
    figure_bits(SLTP_FIGURES[usize::from(template)].concat().chars())
}

pub(super) fn figure_bits(figure: impl Iterator<Item = char>) -> usize {
    figure
        .filter(|c| matches!(c, '0' | '1'))
        .fold(0, |cx, c| cx << 1 | usize::from(c == '1'))
}

pub(super) fn pixel(image: &Jbig2Image, x: i64, y: i64) -> u8 {
    match (u32::try_from(x), u32::try_from(y)) {
        (Ok(x), Ok(y)) => image.get_pixel(x, y),
        _ => 0,
    }
}

fn context(pixels: &[(i64, i64)], image: &Jbig2Image, x: i64, y: i64) -> usize {
    pixels.iter().fold(0, |cx, &(dx, dy)| {
        cx << 1 | usize::from(pixel(image, x + dx, y + dy))
    })
}

fn encode(params: &GenericRegionParams, image: &Jbig2Image) -> Vec<u8> {
    let mut encoder = MqEncoder::new();
    let mut stats = vec![0; stats_size(params.gb_template)];
    encode_into(&mut encoder, &mut stats, params, image);
    encoder.flush()
}

pub(super) fn encode_into(
    encoder: &mut MqEncoder,
    stats: &mut [ArithCx],
    params: &GenericRegionParams,
    image: &Jbig2Image,
) {
    let gbat = params.gbat.map(i16::from);
    encode_skipping(
        encoder,
        stats,
        params.gb_template,
        &gbat,
        params.tpgdon,
        image,
        None,
    );
}

pub(super) fn encode_skipping(
    encoder: &mut MqEncoder,
    stats: &mut [ArithCx],
    gb_template: u8,
    gbat: &[i16; 8],
    tpgdon: bool,
    image: &Jbig2Image,
    skip: Option<&Jbig2Image>,
) {
    let pixels = template_pixels(gb_template, gbat);
    let mut ltp = false;
    for y in 0..i64::from(image.height) {
        if tpgdon {
            let typical =
                (0..i64::from(image.width)).all(|x| pixel(image, x, y) == pixel(image, x, y - 1));
            let sltp = typical != ltp;
            encoder.encode(&mut stats[sltp_context(gb_template)], u8::from(sltp));
            ltp = typical;
            if ltp {
                continue;
            }
        }
        for x in 0..i64::from(image.width) {
            if skip.is_some_and(|skip| pixel(skip, x, y) == 1) {
                assert_eq!(pixel(image, x, y), 0, "a skipped pixel is 0");
                continue;
            }
            let cx = context(&pixels, image, x, y);
            encoder.encode(&mut stats[cx], pixel(image, x, y));
        }
    }
}

pub(super) struct Rng(pub(super) u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub(super) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    pub(super) fn at_pixel(&mut self) -> (i8, i8) {
        loop {
            let (x, y) = if self.below(2) == 0 {
                (self.below(9) as i8 - 4, -(self.below(3) as i8))
            } else {
                (self.below(256) as u8 as i8, -(self.below(129) as i16) as i8)
            };
            if y < 0 || x < 0 {
                return (x, y);
            }
        }
    }
}

pub(super) fn random_image(rng: &mut Rng, width: u32, height: u32) -> Jbig2Image {
    let mut image = Jbig2Image::new(width, height);
    let density = rng.below(8);
    for y in 0..height {
        if y > 0 && rng.below(3) == 0 {
            for x in 0..width {
                image.set_pixel(x, y, image.get_pixel(x, y - 1));
            }
            continue;
        }
        for x in 0..width {
            image.set_pixel(x, y, u8::from(rng.below(8) < density));
        }
    }
    image
}

#[test]
fn the_sltp_contexts_are_figures_8_to_11_gathered_as_the_template_is() {
    assert_eq!(sltp_context(2), 0b0011100101, "6.2.5.7 EXAMPLE");
    for template in 0..4u8 {
        let figure = &SLTP_FIGURES[usize::from(template)];
        let mut image = Jbig2Image::new(8, 3);
        for (y, line) in figure.iter().enumerate() {
            for (x, cell) in line.chars().enumerate() {
                image.set_pixel(x as u32, y as u32, u8::from(cell == '1'));
            }
        }
        let pixels = template_pixels(template, &NOMINAL_AT[usize::from(template)].map(i16::from));
        let cx = context(&pixels, &image, origin(figure), 2);
        assert_eq!(cx, sltp_context(template), "template {template}");
    }
}

#[test]
fn decodes_what_the_test_encoder_wrote() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for case in 0..600 {
        let template = (case % 4) as u8;
        let mut params = make_default_params(template);
        params.tpgdon = case % 8 >= 4;
        for at in 0..at_pixels(template) {
            if rng.below(2) == 0 {
                let (x, y) = rng.at_pixel();
                params.gbat[2 * at] = x;
                params.gbat[2 * at + 1] = y;
            }
        }
        let width = 1 + rng.below(70) as u32;
        let height = 1 + rng.below(12) as u32;
        let image = random_image(&mut rng, width, height);

        let coded = encode(&params, &image);
        let decoded = decode(&params, &coded, width, height);
        assert_eq!(rows(&decoded), rows(&image), "case {case}: {params:?}");
    }
}

#[test]
fn every_pixel_of_the_region_is_written() {
    for template in 0..4u8 {
        for tpgdon in [false, true] {
            let mut params = make_default_params(template);
            params.tpgdon = tpgdon;
            let mut rng = Rng(u64::from(template) + 1);
            for image in [random_image(&mut rng, 21, 9), Jbig2Image::new(21, 9)] {
                let coded = encode(&params, &image);
                let mut decoded = Jbig2Image::new(21, 9);
                decoded.clear(1);
                try_decode(&params, &coded, &mut decoded, stats_size(template)).unwrap();
                assert_eq!(
                    rows(&decoded),
                    rows(&image),
                    "template {template}, TPGDON {tpgdon}"
                );
            }
        }
    }
}

#[test]
fn at_pixels_that_extend_a_row_of_the_template() {
    let cases: [(u8, [i8; 8]); 4] = [
        (0, [3, -1, -3, -1, -4, -1, -2, -2]),
        (0, [-5, 0, 3, -2, 2, -2, -2, -2]),
        (1, [-4, 0, 0, 0, 0, 0, 0, 0]),
        (3, [-5, 0, 0, 0, 0, 0, 0, 0]),
    ];
    let mut rng = Rng(7);
    for (template, gbat) in cases {
        for tpgdon in [false, true] {
            let mut params = make_default_params(template);
            params.gbat = gbat;
            params.tpgdon = tpgdon;
            let image = random_image(&mut rng, 67, 11);
            let coded = encode(&params, &image);
            let decoded = decode(&params, &coded, 67, 11);
            assert_eq!(rows(&decoded), rows(&image), "{params:?}");
        }
    }
}

#[test]
fn pixels_decoded_in_the_sltp_context_share_it_with_sltp() {
    for template in 0..4u8 {
        let figure = &SLTP_FIGURES[usize::from(template)];
        let mut image = Jbig2Image::new(72, 9);
        for top in [0, 3, 6] {
            for left in (0..64).step_by(9) {
                for (dy, line) in figure.iter().enumerate() {
                    for (dx, cell) in line.chars().enumerate() {
                        let value = u8::from(cell == '1' || (cell == 'O' && left % 2 == 0));
                        image.set_pixel(left + dx as u32, top + dy as u32, value);
                    }
                }
            }
        }
        let mut params = make_default_params(template);
        params.tpgdon = true;
        let pixels = template_pixels(template, &params.gbat.map(i16::from));
        let shared = (0..9)
            .flat_map(|y| (0..72).map(move |x| (x, y)))
            .filter(|&(x, y)| context(&pixels, &image, x, y) == sltp_context(template))
            .count();
        assert!(
            shared >= 8,
            "template {template}: {shared} pixels in the SLTP context"
        );

        let coded = encode(&params, &image);
        assert_eq!(
            rows(&decode(&params, &coded, 72, 9)),
            rows(&image),
            "template {template}"
        );
    }
}
