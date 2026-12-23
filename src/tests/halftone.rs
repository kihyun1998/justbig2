use super::arith::MqEncoder;
use super::budget::{
    embedded, end_of_page, is_invalid_data, lists_and_the_page_given, page_info, region_info,
    segment,
};
use super::generic::{encode_skipping, rows, Rng};
use super::mmr::{annex_h_segment_data, pack, EOFB};
use super::refinement::image;
use crate::budget::Budget;
use crate::error::Jbig2Error;
use crate::generic::stats_size;
use crate::halftone::{
    decode_gray_scale_image, decode_halftone_region, decode_pattern_dictionary,
    HalftoneRegionParams, PatternDict, PatternDictParams,
};
use crate::image::{ComposeOp, Jbig2Image};
use crate::{decode_embedded, decode_embedded_with_globals, decode_embedded_with_limit};

pub(super) const FIGURE_H11: [&str; 36] = [
    "......................#...#...#.",
    "......#..##..##..##..##.###.###.",
    "..............#..##..##..##..##.",
    ".............................#..",
    "..................#...#...#...#.",
    "..#..##..##..##..##.###.###.###.",
    "..........#..##..##..##..##..###",
    ".........................#...#..",
    "..............#...#...#...#..##.",
    ".##..##..##..##.###.###.###.###.",
    "......#..##..##..##..##..#######",
    ".....................#...#...#..",
    "..........#...#...#...#..##..##.",
    ".##..##..##.###.###.###.###.###.",
    "..#..##..##..##..##..###########",
    ".................#...#...#...##.",
    "......#...#...#...#..##..##..##.",
    ".##..##.###.###.###.###.###.####",
    ".##..##..##..##..###############",
    ".............#...#...#...##..##.",
    "..#...#...#...#..##..##..##.###.",
    ".##.###.###.###.###.###.########",
    ".##..##..##..###################",
    ".........#...#...#...##..##..##.",
    "..#...#...#..##..##..##.###.####",
    "###.###.###.###.###.############",
    ".##..##..#######################",
    ".....#...#...#...##..##..##..##.",
    "..#...#..##..##..##.###.########",
    "###.###.###.###.################",
    ".##..###########################",
    ".#...#...#...##..##..##..##..###",
    "..#..##..##..##.###.############",
    "###.###.###.####################",
    ".###############################",
    ".#...#...##..##..##..##..#######",
];

fn figure_h11_block(ng: usize, mg: usize) -> Vec<String> {
    FIGURE_H11[4 * mg..4 * mg + 4]
        .iter()
        .map(|row| row[4 * ng..4 * ng + 4].to_string())
        .collect()
}

#[test]
fn annex_h1_pattern_dictionaries_hold_the_patterns_figure_h11_draws() {
    for number in [5, 12] {
        let pdict =
            decode_pattern_dictionary(annex_h_segment_data(number), &mut Budget::unlimited())
                .unwrap();
        assert_eq!((pdict.hpw, pdict.hph), (4, 4), "segment {number}");
        assert_eq!(pdict.patterns.len(), 16, "segment {number}");
        for (gray, pattern) in pdict.patterns.iter().enumerate() {
            let ng = gray.min(7);
            assert_eq!(
                rows(pattern),
                figure_h11_block(ng, gray - ng),
                "segment {number}, pattern {gray}"
            );
        }
    }
}

#[test]
fn annex_h1_gray_scale_images_hold_the_values_h1_lists() {
    for number in [6, 13] {
        let data = &annex_h_segment_data(number)[17..];
        let (params, header) = HalftoneRegionParams::parse(data).unwrap();
        assert_eq!((params.hgw, params.hgh), (8, 9), "segment {number}");
        let gray =
            decode_gray_scale_image(&params, 4, None, &data[header..], &mut Budget::unlimited())
                .unwrap();
        let listed: Vec<u32> = (0..9)
            .flat_map(|mg| (0..8).map(move |ng| ng + mg))
            .collect();
        assert_eq!(gray, listed, "segment {number}");
    }
}

const PATTERNS: [[&str; 4]; 4] = [
    ["....", "....", "....", "...."],
    ["#...", "....", "....", "...."],
    ["#...", ".#..", "..#.", "...#"],
    ["####", "####", "####", "####"],
];

fn pattern_dictionary(number: u32, patterns: &[[&str; 4]]) -> Vec<u8> {
    segment(number, 16, &[], &pattern_dictionary_data(patterns))
}

fn pattern_dictionary_data(patterns: &[[impl AsRef<str>; 4]]) -> Vec<u8> {
    let hdpw = patterns[0][0].as_ref().len() as u32;
    let mut collective = Jbig2Image::new(hdpw * patterns.len() as u32, 4);
    for (gray, pattern) in patterns.iter().enumerate() {
        let x = i64::from(hdpw) * gray as i64;
        collective
            .compose(&image(pattern), x, 0, ComposeOp::Or)
            .unwrap();
    }
    let hdpw_at = -(hdpw as i16);
    let table_27_at = [hdpw_at, 0, -3, -1, 2, -2, -2, -2];
    let mut encoder = MqEncoder::new();
    let mut stats = vec![0; stats_size(0)];
    encode_skipping(
        &mut encoder,
        &mut stats,
        0,
        &table_27_at,
        false,
        &collective,
        None,
    );

    let arithmetic_template_0 = 0x00;
    let mut data = vec![arithmetic_template_0, hdpw as u8, 4];
    data.extend_from_slice(&(patterns.len() as u32 - 1).to_be_bytes());
    data.extend_from_slice(&encoder.flush());
    data
}

#[test]
fn a_pattern_wider_than_128_pixels_decodes_with_the_at_pixel_of_table_27() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut row = || -> String {
        (0..200)
            .map(|_| if rng.below(3) == 0 { '#' } else { '.' })
            .collect()
    };
    let patterns: Vec<[String; 4]> = (0..3).map(|_| [row(), row(), row(), row()]).collect();

    let pdict = decode_pattern_dictionary(
        &pattern_dictionary_data(&patterns),
        &mut Budget::unlimited(),
    )
    .unwrap();

    assert_eq!(pdict.patterns.len(), 3);
    for (decoded, pattern) in pdict.patterns.iter().zip(&patterns) {
        assert_eq!(rows(decoded), pattern);
    }
}

#[derive(Default)]
pub(super) struct Grid {
    pub(super) flags: u8,
    pub(super) hgw: u32,
    pub(super) hgh: u32,
    pub(super) hgx: i32,
    pub(super) hgy: i32,
    pub(super) hrx: u16,
}

pub(super) fn halftone_region(
    number: u32,
    referred: &[u8],
    (width, height): (u32, u32),
    grid: &Grid,
    coded: &[u8],
) -> Vec<u8> {
    let mut data = region_info(width, height, 0, 0);
    data.push(grid.flags);
    data.extend_from_slice(&grid.hgw.to_be_bytes());
    data.extend_from_slice(&grid.hgh.to_be_bytes());
    data.extend_from_slice(&grid.hgx.to_be_bytes());
    data.extend_from_slice(&grid.hgy.to_be_bytes());
    data.extend_from_slice(&grid.hrx.to_be_bytes());
    data.extend_from_slice(&0u16.to_be_bytes());
    data.extend_from_slice(coded);
    segment(number, 22, referred, &data)
}

fn encode_gray_scale(
    template: u8,
    gray: &[Vec<u32>],
    bpp: u32,
    skip: Option<&Jbig2Image>,
) -> Vec<u8> {
    let table_c4_at = [if template <= 1 { 3 } else { 2 }, -1, -3, -1, 2, -2, -2, -2];
    let mut encoder = MqEncoder::new();
    let mut stats = vec![0; stats_size(template)];
    for j in (0..bpp).rev() {
        let mut plane = Jbig2Image::new(gray[0].len() as u32, gray.len() as u32);
        for (mg, row) in gray.iter().enumerate() {
            for (ng, &value) in row.iter().enumerate() {
                let gray_coded = (value >> j ^ value >> (j + 1)) & 1;
                plane.set_pixel(ng as u32, mg as u32, gray_coded as u8);
            }
        }
        encode_skipping(
            &mut encoder,
            &mut stats,
            template,
            &table_c4_at,
            false,
            &plane,
            skip,
        );
    }
    encoder.flush()
}

#[test]
fn gray_scale_bitplanes_decode_with_the_at_pixels_of_table_c4() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let gray: Vec<Vec<u32>> = (0..12)
        .map(|_| (0..24).map(|_| rng.below(8) as u32).collect())
        .collect();
    for template in 0..4 {
        let coded = encode_gray_scale(template, &gray, 3, None);
        let params = HalftoneRegionParams {
            htemplate: template,
            ..grid(24, 12)
        };
        let decoded =
            decode_gray_scale_image(&params, 3, None, &coded, &mut Budget::unlimited()).unwrap();
        assert_eq!(decoded, gray.concat(), "template {template}");
    }
}

fn skipping_stream() -> Vec<u8> {
    let edges_skipped = image(&["####", "#..#", "#..#", "####"]);
    let gray = [[0, 0, 0, 0], [0, 1, 2, 0], [0, 3, 0, 0], [0, 0, 0, 0]].map(Vec::from);
    let template_2_with_skip = 2 << 1 | 1 << 3;
    let grid = Grid {
        flags: template_2_with_skip,
        hgw: 4,
        hgh: 4,
        hgx: -4 << 8,
        hgy: -4 << 8,
        hrx: 4 << 8,
    };
    let coded = encode_gray_scale(2, &gray, 2, Some(&edges_skipped));
    let stream = [
        page_info(8, 8, 0),
        pattern_dictionary(1, &PATTERNS),
        halftone_region(2, &[1], (8, 8), &grid, &coded),
        end_of_page(3),
    ];
    embedded(&stream)
}

#[test]
fn grid_positions_drawing_nothing_are_skipped_in_the_bitplanes() {
    let pages = decode_embedded(&skipping_stream()).unwrap();

    let mut expected = Jbig2Image::new(8, 8);
    for (gray, x, y) in [(1, 0, 0), (2, 4, 0), (3, 0, 4), (0, 4, 4)] {
        expected
            .compose(&image(&PATTERNS[gray]), x, y, ComposeOp::Or)
            .unwrap();
    }
    assert_eq!(pages[0].data, expected.data);
}

fn mmr_grid(hgw: u32, hgh: u32) -> HalftoneRegionParams {
    HalftoneRegionParams {
        hmmr: true,
        ..grid(hgw, hgh)
    }
}

#[test]
fn an_mmr_bitplane_without_an_eofb_is_invalid_data() {
    let white_pixel = 0x80;
    let eofb_after_it = [white_pixel, 0x08, 0x00, 0x80];
    let params = mmr_grid(1, 1);
    let decode =
        |coded: &[u8]| decode_gray_scale_image(&params, 1, None, coded, &mut Budget::unlimited());

    assert_eq!(decode(&eofb_after_it), Ok(vec![0]));
    assert!(
        matches!(decode(&[white_pixel]), Err(Jbig2Error::InvalidData(_))),
        "{:?}",
        decode(&[white_pixel])
    );
}

#[test]
fn mmr_bitplanes_after_the_first_charge_nothing_more() {
    let white_1_black_1 = "001000111010";
    let vertical_0 = "1";
    let changing_at_each_of_10_pixels = [white_1_black_1.repeat(5), vertical_0.repeat(10)].concat();
    let plane = pack(&[&changing_at_each_of_10_pixels, EOFB]);
    let spent = |planes: usize| {
        let limit = 1 << 20;
        let mut budget = Budget::new(limit);
        let coded = plane.repeat(planes);
        decode_gray_scale_image(&mmr_grid(10, 2), planes as u32, None, &coded, &mut budget)
            .unwrap();
        limit - budget.remaining().unwrap()
    };
    for planes in [2, 8] {
        assert_eq!(spent(planes), spent(1), "{planes} bitplanes");
    }
}

#[test]
fn a_gray_scale_image_with_no_column_has_no_value() {
    let eofb = [0x00, 0x10, 0x01];
    for (params, coded) in [(grid(0, 3), &[0x00, 0x00][..]), (mmr_grid(0, 3), &eofb[..])] {
        let gray = decode_gray_scale_image(&params, 2, None, coded, &mut Budget::unlimited());
        assert_eq!(gray, Ok(vec![]));
    }
}

// --- Step 10.1: 패턴 사전 ---

#[test]
fn parse_pattern_dict() {
    // flags=0 (HDMMR=0, HDTEMPLATE=0), HDPW=4, HDPH=4, GRAYMAX=3
    let data = [0x00, 4, 4, 0x00, 0x00, 0x00, 0x03];
    let (params, consumed) = PatternDictParams::parse(&data).unwrap();
    assert!(!params.hdmmr);
    assert_eq!(params.hdtemplate, 0);
    assert_eq!(params.hdpw, 4);
    assert_eq!(params.hdph, 4);
    assert_eq!(params.graymax, 3);
    assert_eq!(consumed, 7);
}

#[test]
fn parse_pattern_dict_mmr() {
    let data = [0x01, 8, 8, 0x00, 0x00, 0x00, 0x0F]; // HDMMR=1, 16 patterns
    let (params, _) = PatternDictParams::parse(&data).unwrap();
    assert!(params.hdmmr);
    assert_eq!(params.graymax, 15);
}

#[test]
fn a_pattern_dictionary_header_t88_forbids_is_invalid_data() {
    let header = |flags: u8, hdpw: u8, hdph: u8| [flags, hdpw, hdph, 0, 0, 0, 3];
    let mmr = 0x01;
    let template_3 = 3 << 1;
    for flags in [0x00, mmr, template_3] {
        assert!(
            PatternDictParams::parse(&header(flags, 4, 4)).is_ok(),
            "flags {flags:#04x}"
        );
    }

    let mut forbidden = Vec::new();
    for coding in [0x00, mmr] {
        forbidden.push(("HDPW 0, 7.4.4.1.2", header(coding, 0, 4)));
        forbidden.push(("HDPH 0, 7.4.4.1.3", header(coding, 4, 0)));
    }
    for template in 1..=3 {
        forbidden.push((
            "HDTEMPLATE with HDMMR 1, 7.4.4.1.1",
            header(mmr | template << 1, 4, 4),
        ));
    }
    for bit in 3..=7 {
        forbidden.push(("reserved bit, 7.4.4.1.1", header(1 << bit, 4, 4)));
    }
    for (rule, data) in forbidden {
        assert!(
            matches!(
                PatternDictParams::parse(&data),
                Err(Jbig2Error::InvalidData(_))
            ),
            "{rule}: {data:?}"
        );
    }
    assert!(matches!(
        PatternDictParams::parse(&header(0, 4, 4)[..6]),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[test]
fn a_pattern_dictionary_referring_to_a_segment_is_invalid_data() {
    let page = page_info(8, 4, 0);
    let data = pattern_dictionary_data(&PATTERNS);
    let stream = |referred: &[u8]| {
        [
            page.clone(),
            segment(1, 16, referred, &data),
            end_of_page(2),
        ]
    };

    assert!(decode_embedded(&embedded(&stream(&[]))).is_ok());
    assert!(is_invalid_data(&stream(&[0])));
}

#[test]
fn decode_patterns() {
    // Create a collective bitmap: 4 patterns of 4x4, laid out horizontally = 16x4
    let mut collective = Jbig2Image::new(16, 4);
    // Pattern 0: all white (default)
    // Pattern 1: pixel (0,0) = 1
    collective.set_pixel(4, 0, 1);
    // Pattern 2: pixel (1,1) = 1
    collective.set_pixel(9, 1, 1);
    // Pattern 3: all black in first row
    for x in 12..16 {
        collective.set_pixel(x, 0, 1);
    }

    let pdict = PatternDict::from_collective(&collective, 4, 4, 4);
    assert_eq!(pdict.patterns.len(), 4);
    assert_eq!(pdict.hpw, 4);
    assert_eq!(pdict.hph, 4);

    // Verify patterns
    assert_eq!(pdict.patterns[0].get_pixel(0, 0), 0); // white
    assert_eq!(pdict.patterns[1].get_pixel(0, 0), 1); // black pixel
    assert_eq!(pdict.patterns[2].get_pixel(1, 1), 1);
    assert_eq!(pdict.patterns[3].get_pixel(0, 0), 1);
    assert_eq!(pdict.patterns[3].get_pixel(3, 0), 1);
}

// --- Step 10.2: 하프톤 영역 디코딩 ---

#[test]
fn parse_halftone_region() {
    // flags=0x00, HGW=2, HGH=2, HGX=0, HGY=0, HRX=0x0100(=1.0), HRY=0x0100
    let mut data = vec![0x00]; // flags
    data.extend_from_slice(&2u32.to_be_bytes()); // HGW
    data.extend_from_slice(&2u32.to_be_bytes()); // HGH
    data.extend_from_slice(&0i32.to_be_bytes()); // HGX
    data.extend_from_slice(&0i32.to_be_bytes()); // HGY
    data.extend_from_slice(&0x0100u16.to_be_bytes()); // HRX (1.0 in 8.8)
    data.extend_from_slice(&0x0100u16.to_be_bytes()); // HRY

    let (params, consumed) = HalftoneRegionParams::parse(&data).unwrap();
    assert!(!params.hmmr);
    assert_eq!(params.hgw, 2);
    assert_eq!(params.hgh, 2);
    assert_eq!(params.hgx, 0);
    assert_eq!(params.hgy, 0);
    assert_eq!(params.hrx, 0x0100);
    assert_eq!(params.hry, 0x0100);
    assert_eq!(consumed, 21);
}

fn two_patterns() -> PatternDict {
    let mut collective = Jbig2Image::new(8, 4);
    collective.set_pixel(4, 0, 1);
    PatternDict::from_collective(&collective, 4, 4, 2)
}

pub(super) fn grid(hgw: u32, hgh: u32) -> HalftoneRegionParams {
    HalftoneRegionParams {
        hmmr: false,
        htemplate: 0,
        henableskip: false,
        hcombop: ComposeOp::Or,
        hdefpixel: false,
        hgw,
        hgh,
        hgx: 0,
        hgy: 0,
        hrx: 4 << 8,
        hry: 0,
    }
}

#[test]
fn decode_halftone_simple() {
    let pdict = two_patterns();
    let params = grid(2, 2);

    let mut image = Jbig2Image::new(8, 8);
    let gray_vals = vec![vec![0u32, 1], vec![1, 0]];

    decode_halftone_region(&params, &mut image, &pdict, &gray_vals).unwrap();

    assert_eq!(image.get_pixel(0, 0), 0);
    assert_eq!(image.get_pixel(4, 0), 1);
}

#[test]
fn halftone_with_skip_clips_a_pattern_past_the_region() {
    let mut collective = Jbig2Image::new(4, 4);
    collective.set_pixel(0, 0, 1);
    let pdict = PatternDict::from_collective(&collective, 4, 4, 1);

    let params = HalftoneRegionParams {
        henableskip: true,
        ..grid(3, 1)
    };

    let mut image = Jbig2Image::new(8, 4);
    let gray_vals = vec![vec![0u32], vec![0], vec![0]];

    decode_halftone_region(&params, &mut image, &pdict, &gray_vals).unwrap();
    assert_eq!(image.get_pixel(0, 0), 1);
    assert_eq!(image.get_pixel(4, 0), 1);
}

#[test]
fn halftone_default_pixel() {
    let pdict = PatternDict {
        patterns: vec![Jbig2Image::new(4, 4)],
        hpw: 4,
        hph: 4,
    };

    let params = HalftoneRegionParams {
        hdefpixel: true,
        hrx: 0,
        ..grid(0, 0)
    };

    let mut image = Jbig2Image::new(8, 8);
    decode_halftone_region(&params, &mut image, &pdict, &[]).unwrap();

    assert_eq!(image.get_pixel(0, 0), 1);
    assert_eq!(image.get_pixel(7, 7), 1);
}

#[test]
fn a_default_pixel_of_0_fills_the_region_too() {
    let pdict = two_patterns();
    let params = grid(2, 1);
    let mut image = Jbig2Image::new(8, 8);
    image.clear(1);

    decode_halftone_region(&params, &mut image, &pdict, &[vec![0], vec![0]]).unwrap();

    assert_eq!(image.data, Jbig2Image::new(8, 8).data);
}

#[test]
fn a_gray_value_past_the_last_pattern_is_invalid_data() {
    let pdict = two_patterns();
    let params = grid(2, 1);

    for gray in [2u32, u32::MAX] {
        let mut image = Jbig2Image::new(8, 4);
        let result = decode_halftone_region(&params, &mut image, &pdict, &[vec![0], vec![gray]]);
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "gray value {gray}: {result:?}"
        );
    }

    let mut image = Jbig2Image::new(8, 4);
    decode_halftone_region(&params, &mut image, &pdict, &[vec![0], vec![1]]).unwrap();
    assert_eq!(image.get_pixel(4, 0), 1, "the last pattern is drawn");

    let skipping_the_last_column = HalftoneRegionParams {
        henableskip: true,
        ..grid(3, 1)
    };
    let mut image = Jbig2Image::new(8, 4);
    let result = decode_halftone_region(
        &skipping_the_last_column,
        &mut image,
        &pdict,
        &[vec![0], vec![1], vec![7]],
    );
    assert!(
        matches!(result, Err(Jbig2Error::InvalidData(_))),
        "a position outside the region still needs a pattern: {result:?}"
    );
}

#[test]
fn a_combination_operator_above_4_is_invalid_data() {
    let mut data = vec![0u8; 21];
    for hcombop in 0..=4u8 {
        data[0] = hcombop << 4;
        assert!(
            HalftoneRegionParams::parse(&data).is_ok(),
            "HCOMBOP {hcombop}"
        );
    }
    for hcombop in 5..=7u8 {
        data[0] = hcombop << 4;
        assert!(
            matches!(
                HalftoneRegionParams::parse(&data),
                Err(Jbig2Error::InvalidData(_))
            ),
            "HCOMBOP {hcombop}"
        );
    }
    assert!(matches!(
        HalftoneRegionParams::parse(&data[..20]),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[test]
fn an_mmr_halftone_region_with_a_template_or_skipping_is_invalid_data() {
    let mut data = vec![0u8; 21];
    let hmmr = 0x01;
    let henableskip = 1 << 3;
    for flags in [hmmr, 3 << 1, henableskip, henableskip | 2 << 1] {
        data[0] = flags;
        assert!(
            HalftoneRegionParams::parse(&data).is_ok(),
            "flags {flags:#04x}"
        );
    }
    for flags in [
        hmmr | 1 << 1,
        hmmr | 2 << 1,
        hmmr | 3 << 1,
        hmmr | henableskip,
    ] {
        data[0] = flags;
        assert!(
            matches!(
                HalftoneRegionParams::parse(&data),
                Err(Jbig2Error::InvalidData(_))
            ),
            "flags {flags:#04x}, 7.4.5.1.1"
        );
    }
}

#[test]
fn gray_values_fewer_than_the_grid_are_invalid_data() {
    let pdict = two_patterns();
    let params = grid(2, 2);
    let short_column = [vec![0u32, 1], vec![1]];
    let missing_column = [vec![0u32, 1]];
    for gray_vals in [&short_column[..], &missing_column[..]] {
        let mut image = Jbig2Image::new(8, 8);
        let result = decode_halftone_region(&params, &mut image, &pdict, gray_vals);
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "{gray_vals:?}: {result:?}"
        );
    }

    let skipping_the_last_column = HalftoneRegionParams {
        henableskip: true,
        ..grid(3, 1)
    };
    let mut image = Jbig2Image::new(8, 4);
    let result = decode_halftone_region(
        &skipping_the_last_column,
        &mut image,
        &pdict,
        &[vec![0], vec![1]],
    );
    assert!(
        matches!(result, Err(Jbig2Error::InvalidData(_))),
        "a skipped position still needs its value: {result:?}"
    );
}

#[test]
fn a_refused_region_leaves_the_image_as_it_was() {
    let pdict = two_patterns();
    for hdefpixel in [false, true] {
        let params = HalftoneRegionParams {
            hdefpixel,
            ..grid(2, 1)
        };
        let mut image = Jbig2Image::new(8, 4);
        let result = decode_halftone_region(&params, &mut image, &pdict, &[vec![1], vec![9]]);
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "{result:?}"
        );
        assert_eq!(
            image.data,
            Jbig2Image::new(8, 4).data,
            "HDEFPIXEL {hdefpixel}"
        );
    }
}

fn one_pattern_grid() -> (Grid, Vec<u8>) {
    let grid = Grid {
        flags: 0,
        hgw: 2,
        hgh: 1,
        hgx: 0,
        hgy: 0,
        hrx: 4 << 8,
    };
    let gray = [vec![3, 2]];
    (grid, encode_gray_scale(0, &gray, 2, None))
}

#[test]
fn a_halftone_region_not_referring_to_exactly_one_pattern_dictionary_is_invalid_data() {
    let (grid, coded) = one_pattern_grid();
    let page = page_info(8, 4, 0);
    let dictionary = pattern_dictionary(1, &PATTERNS);
    let second = pattern_dictionary(2, &PATTERNS);
    let region = |referred: &[u8]| halftone_region(3, referred, (8, 4), &grid, &coded);

    let valid = [
        page.clone(),
        dictionary.clone(),
        second.clone(),
        region(&[1]),
        end_of_page(4),
    ];
    assert!(decode_embedded(&embedded(&valid)).is_ok());

    for referred in [&[][..], &[1, 2], &[1, 1], &[0], &[9]] {
        let stream = [
            page.clone(),
            dictionary.clone(),
            second.clone(),
            region(referred),
            end_of_page(4),
        ];
        assert!(is_invalid_data(&stream), "referring to {referred:?}");
    }
}

#[test]
fn a_halftone_region_finds_its_pattern_dictionary_in_the_globals() {
    let (grid, coded) = one_pattern_grid();
    let page = [
        page_info(8, 4, 0),
        halftone_region(3, &[1], (8, 4), &grid, &coded),
        end_of_page(4),
    ];
    let globals = pattern_dictionary(1, &PATTERNS);

    let pages = decode_embedded_with_globals(&embedded(&page), &globals).unwrap();

    let mut expected = Jbig2Image::new(8, 4);
    expected
        .compose(&image(&PATTERNS[3]), 0, 0, ComposeOp::Or)
        .unwrap();
    expected
        .compose(&image(&PATTERNS[2]), 4, 0, ComposeOp::Or)
        .unwrap();
    assert_eq!(pages[0].data, expected.data);
}

#[test]
fn a_pattern_dictionary_of_huge_or_many_patterns_exceeds_the_limit() {
    let mmr_header = |hdpw: u8, hdph: u8, graymax: u32| {
        let mut data = vec![0x01, hdpw, hdph];
        data.extend_from_slice(&graymax.to_be_bytes());
        data
    };
    let limit = 1 << 20;
    for (case, data) in [
        ("huge patterns", mmr_header(255, 255, 99_999)),
        ("many patterns", mmr_header(1, 1, 199_999)),
    ] {
        let stream = [
            page_info(8, 4, 0),
            segment(1, 16, &[], &data),
            end_of_page(2),
        ];
        assert_eq!(
            decode_embedded_with_limit(&embedded(&stream), limit).err(),
            Some(Jbig2Error::LimitExceeded),
            "{case}"
        );
    }
}

#[test]
fn a_halftone_page_charges_each_bitmap_and_the_gray_scale_values() {
    let page = 8;
    let collective = 2 * 4;
    let patterns = 4 * core::mem::size_of::<Jbig2Image>() + 4 * 4;
    let region = 8;
    let hskip = 4;
    let gray_values = 16 * core::mem::size_of::<u32>();
    let bitplanes = 2 * 4;
    let reference = core::mem::size_of::<u32>();
    let need = lists_and_the_page_given(4)
        + reference
        + page
        + collective
        + patterns
        + region
        + hskip
        + gray_values
        + bitplanes;

    assert!(decode_embedded_with_limit(&skipping_stream(), need).is_ok());
    assert_eq!(
        decode_embedded_with_limit(&skipping_stream(), need - 1).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}
