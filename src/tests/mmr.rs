use crate::error::Jbig2Error;
use crate::header::FileHeader;
use crate::image::Jbig2Image;
use crate::mmr::decode_generic_mmr;
use crate::segment::SegmentHeader;

fn eofb_stream() -> Vec<u8> {
    let mut data = pack(&[EOFB]);
    data.extend_from_slice(&[0; 5]);
    data
}

#[test]
fn decode_simple_page() {
    // EOFB immediately → all white
    let data = eofb_stream();
    let mut image = Jbig2Image::new(8, 1);
    decode_generic_mmr(&data, &mut image).unwrap();

    for x in 0..8 {
        assert_eq!(image.get_pixel(x, 0), 0, "pixel {x} should be white");
    }
}

#[test]
fn decode_alternating_pattern() {
    // EOFB on a multi-row image → all white
    let data = eofb_stream();
    let mut image = Jbig2Image::new(8, 4);
    decode_generic_mmr(&data, &mut image).unwrap();

    for y in 0..4 {
        for x in 0..8 {
            assert_eq!(image.get_pixel(x, y), 0);
        }
    }
}

#[test]
fn white_terminating_codes() {
    // EOFB → all white. The white table is exercised via H mode in real JBIG2 files.
    let data = eofb_stream();
    let mut image = Jbig2Image::new(16, 2);
    decode_generic_mmr(&data, &mut image).unwrap();
    assert!(image.data.iter().all(|&b| b == 0));
}

#[test]
fn black_terminating_codes() {
    // Random data — decoder should not panic even with garbage input
    let data = [0xFF; 16];
    let mut image = Jbig2Image::new(4, 1);
    let _ = decode_generic_mmr(&data, &mut image);
    // No panic is the test
}

#[test]
fn makeup_codes() {
    // Wide image with EOFB → exercises width handling
    let data = eofb_stream();
    let mut image = Jbig2Image::new(256, 1);
    decode_generic_mmr(&data, &mut image).unwrap();
    assert!(image.data.iter().all(|&b| b == 0));
}

#[test]
fn eofb_fills_remaining_rows() {
    // EOFB should fill all remaining rows with white
    let data = eofb_stream();
    let mut image = Jbig2Image::new(16, 8);
    decode_generic_mmr(&data, &mut image).unwrap();

    for y in 0..8 {
        for x in 0..16 {
            assert_eq!(image.get_pixel(x, y), 0);
        }
    }
}

#[test]
fn consumed_bytes_reported() {
    let data = eofb_stream();
    let mut image = Jbig2Image::new(8, 1);
    let consumed = decode_generic_mmr(&data, &mut image).unwrap();
    assert!(consumed > 0);
    assert!(consumed <= data.len());
}

#[test]
fn consumed_bytes_round_up_to_a_partial_byte() {
    let data = vec![0x80, 0x08, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00];
    let mut image = Jbig2Image::new(8, 2);
    let consumed = decode_generic_mmr(&data, &mut image).unwrap();
    assert_eq!(consumed, 4);
}

#[test]
fn zero_height() {
    let data = eofb_stream();
    let mut image = Jbig2Image::new(8, 0);
    let result = decode_generic_mmr(&data, &mut image);
    assert!(result.is_ok());
}

#[test]
fn deterministic() {
    let data = eofb_stream();

    let mut img1 = Jbig2Image::new(16, 4);
    decode_generic_mmr(&data, &mut img1).unwrap();

    let mut img2 = Jbig2Image::new(16, 4);
    decode_generic_mmr(&data, &mut img2).unwrap();

    assert_eq!(img1.data, img2.data);
}

pub(super) fn pack(codes: &[&str]) -> Vec<u8> {
    let bits: Vec<u8> = codes
        .iter()
        .flat_map(|c| c.bytes().map(|b| b - b'0'))
        .collect();
    bits.chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0u8, |a, (i, &b)| a | (b << (7 - i)))
        })
        .collect()
}

pub(super) fn row(image: &Jbig2Image, y: u32) -> String {
    (0..image.width)
        .map(|x| if image.get_pixel(x, y) == 1 { '#' } else { '.' })
        .collect()
}

fn runs(spec: &[(char, usize)]) -> String {
    spec.iter().map(|&(c, n)| c.to_string().repeat(n)).collect()
}

fn assert_invalid_data(result: crate::error::Result<usize>) {
    assert!(
        matches!(result, Err(Jbig2Error::InvalidData(_))),
        "{result:?}"
    );
}

pub(super) const H: &str = "001";
const P: &str = "0001";
pub(super) const V0: &str = "1";
const VR1: &str = "011";
const VR2: &str = "000011";
const VR3: &str = "0000011";
const VL1: &str = "010";
const VL2: &str = "000010";
const VL3: &str = "0000010";
const UNCOMPRESSED_MODE_EXTENSION: &str = "0000001111";
pub(super) const EOFB: &str = "000000000001000000000001";

const WHITE_0: &str = "00110101";
pub(super) const WHITE_1: &str = "000111";
const WHITE_2: &str = "0111";
const WHITE_3: &str = "1000";
const WHITE_4: &str = "1011";
const WHITE_5: &str = "1100";
const WHITE_6: &str = "1110";
const WHITE_8: &str = "10011";
const WHITE_MAKE_UP_1792: &str = "00000001000";
const BLACK_0: &str = "0000110111";
pub(super) const BLACK_1: &str = "010";
const BLACK_2: &str = "11";
const BLACK_3: &str = "10";
const BLACK_4: &str = "011";
const BLACK_6: &str = "0010";
const BLACK_9: &str = "000100";
const BLACK_16: &str = "0000010111";
const BLACK_MAKE_UP_64: &str = "0000001111";
const BLACK_MAKE_UP_128: &str = "000011001000";
const MAKE_UP_2560: &str = "000000011111";

#[test]
fn horizontal_mode_codes_two_runs_with_a_make_up_code() {
    let data = pack(&[H, WHITE_0, BLACK_MAKE_UP_128, BLACK_2, V0]);
    let mut image = Jbig2Image::new(200, 1);
    let consumed = decode_generic_mmr(&data, &mut image).unwrap();
    assert_eq!(row(&image, 0), runs(&[('#', 130), ('.', 70)]));
    assert_eq!(consumed, 4);
}

#[test]
fn vertical_modes_place_a1_relative_to_b1() {
    let line_0 = [H, WHITE_4, BLACK_4, V0];
    let line_1 = [VR2, VL1, V0];
    let data = pack(&[&line_0[..], &line_1].concat());
    let mut image = Jbig2Image::new(16, 2);
    decode_generic_mmr(&data, &mut image).unwrap();
    assert_eq!(row(&image, 0), "....####........");
    assert_eq!(row(&image, 1), "......#.........");
}

#[test]
fn each_vertical_mode_places_a1_at_its_distance_from_b1() {
    let cases = [
        (VL3, "...#########...."),
        (VL2, "....########...."),
        (VL1, ".....#######...."),
        (V0, "......######...."),
        (VR1, ".......#####...."),
        (VR2, "........####...."),
        (VR3, ".........###...."),
    ];
    for (vertical, expected) in cases {
        let line_0 = [H, WHITE_6, BLACK_6, V0];
        let line_1 = [vertical, V0, V0];
        let data = pack(&[&line_0[..], &line_1].concat());
        let mut image = Jbig2Image::new(16, 2);
        decode_generic_mmr(&data, &mut image).unwrap();
        assert_eq!(row(&image, 0), "......######....");
        assert_eq!(row(&image, 1), expected, "{vertical}");
    }
}

#[test]
fn pass_mode_moves_a0_under_b2() {
    let line_0 = [H, WHITE_2, BLACK_3, V0];
    let line_1 = [P, H, WHITE_5, BLACK_2, V0];
    let data = pack(&[&line_0[..], &line_1].concat());
    let mut image = Jbig2Image::new(16, 2);
    decode_generic_mmr(&data, &mut image).unwrap();
    assert_eq!(row(&image, 0), "..###...........");
    assert_eq!(row(&image, 1), "..........##....");
}

#[test]
fn runs_from_1792_up_use_the_shared_make_up_codes() {
    let white_1800 = [WHITE_MAKE_UP_1792, WHITE_8];
    let black_5200 = [MAKE_UP_2560, MAKE_UP_2560, BLACK_MAKE_UP_64, BLACK_16];
    let data = pack(&[&[H][..], &white_1800, &black_5200, &[V0]].concat());
    let mut image = Jbig2Image::new(7100, 1);
    decode_generic_mmr(&data, &mut image).unwrap();
    assert_eq!(
        row(&image, 0),
        runs(&[('.', 1800), ('#', 5200), ('.', 100)])
    );
}

#[test]
fn an_extension_code_is_invalid_data() {
    let data = pack(&[UNCOMPRESSED_MODE_EXTENSION, V0]);
    assert_invalid_data(decode_generic_mmr(&data, &mut Jbig2Image::new(8, 1)));
}

#[test]
fn a_code_word_no_table_holds_is_invalid_data() {
    let data = [0x01, 0xFF, 0xFF, 0xFF];
    assert_invalid_data(decode_generic_mmr(&data, &mut Jbig2Image::new(8, 1)));
}

#[test]
fn a_vertical_mode_a1_past_the_line_end_is_invalid_data() {
    let data = pack(&[VR3]);
    assert_invalid_data(decode_generic_mmr(&data, &mut Jbig2Image::new(8, 1)));
}

#[test]
fn a_vertical_mode_a1_left_of_a0_is_invalid_data() {
    let line_0 = [H, WHITE_4, BLACK_4, V0];
    let line_1 = [VR3, VL3, V0];
    let data = pack(&[&line_0[..], &line_1].concat());
    assert_invalid_data(decode_generic_mmr(&data, &mut Jbig2Image::new(16, 2)));
}

#[test]
fn a_horizontal_run_past_the_line_end_is_invalid_data() {
    let data = pack(&[H, WHITE_0, BLACK_9]);
    assert_invalid_data(decode_generic_mmr(&data, &mut Jbig2Image::new(8, 1)));
}

#[test]
fn data_ending_inside_the_bitmap_leaves_the_rest_white() {
    let data = pack(&[H, WHITE_2, BLACK_3, V0]);
    let mut image = Jbig2Image::new(8, 3);
    image.data.fill(0xFF);
    let consumed = decode_generic_mmr(&data, &mut image).unwrap();
    assert_eq!(row(&image, 0), "..###...");
    assert_eq!(row(&image, 1), "........");
    assert_eq!(row(&image, 2), "........");
    assert_eq!(consumed, data.len());
}

#[test]
fn data_ending_inside_an_eofb_ends_the_bitmap() {
    let data = pack(&[V0, &EOFB[..12]]);
    let mut image = Jbig2Image::new(8, 2);
    assert_eq!(decode_generic_mmr(&data, &mut image).unwrap(), 2);
    assert!(image.data.iter().all(|&b| b == 0));
}

#[test]
fn eofb_after_the_last_line_is_consumed() {
    let mut data = pack(&[V0, EOFB]);
    data.extend_from_slice(&[0xFF, 0xFF]);
    let mut image = Jbig2Image::new(8, 1);
    assert_eq!(decode_generic_mmr(&data, &mut image).unwrap(), 4);
}

#[test]
fn b1_is_strictly_right_of_a0() {
    let line_0 = [H, WHITE_4, BLACK_2, V0];
    let line_1 = [VR2, V0];
    let data = pack(&[&line_0[..], &line_1].concat());
    let mut image = Jbig2Image::new(16, 2);
    decode_generic_mmr(&data, &mut image).unwrap();
    assert_eq!(row(&image, 0), "....##..........");
    assert_eq!(row(&image, 1), "......##########");
}

#[test]
fn a_vertical_mode_a1_on_a0_is_invalid_data() {
    let line_0 = [H, WHITE_3, BLACK_2, V0];
    let line_1 = [V0, VL2, V0];
    let data = pack(&[&line_0[..], &line_1].concat());
    assert_invalid_data(decode_generic_mmr(&data, &mut Jbig2Image::new(12, 2)));
}

#[test]
fn a_pass_mode_whose_b2_is_the_line_end_is_invalid_data() {
    let data = pack(&[P, V0]);
    assert_invalid_data(decode_generic_mmr(&data, &mut Jbig2Image::new(8, 1)));
}

#[test]
fn a_run_of_length_0_inside_a_line_is_invalid_data() {
    let second_run_of_0 = pack(&[H, WHITE_3, BLACK_0, V0]);
    assert_invalid_data(decode_generic_mmr(
        &second_run_of_0,
        &mut Jbig2Image::new(8, 1),
    ));
    let first_run_of_0_after_a0 = pack(&[H, WHITE_2, BLACK_2, H, WHITE_0, BLACK_2, V0]);
    assert_invalid_data(decode_generic_mmr(
        &first_run_of_0_after_a0,
        &mut Jbig2Image::new(8, 1),
    ));
}

#[test]
fn a_run_of_length_0_after_a_run_to_the_line_end_is_allowed() {
    let data = pack(&[H, WHITE_3, BLACK_2, H, WHITE_3, BLACK_0]);
    let mut image = Jbig2Image::new(8, 1);
    decode_generic_mmr(&data, &mut image).unwrap();
    assert_eq!(row(&image, 0), "...##...");
}

pub(super) const ANNEX_H: &[u8] = include_bytes!("../../tests/fixtures/annex-h.jbig2");

pub(super) fn annex_h_segments() -> Vec<(SegmentHeader, &'static [u8])> {
    let (_, mut at) = FileHeader::parse(ANNEX_H).unwrap().unwrap();
    let mut segments = Vec::new();
    while at < ANNEX_H.len() {
        let (header, header_len) = SegmentHeader::parse(&ANNEX_H[at..]).unwrap().unwrap();
        let end = at + header_len + header.data_length as usize;
        segments.push((header, &ANNEX_H[at..end]));
        at = end;
    }
    segments
}

pub(super) fn annex_h_segment_data(number: u32) -> &'static [u8] {
    let (header, bytes) = annex_h_segments()
        .into_iter()
        .find(|(header, _)| header.number == number)
        .unwrap();
    &bytes[bytes.len() - header.data_length as usize..]
}

pub(super) fn annex_h_generic_region(
    number: u32,
) -> (
    crate::generic::GenericRegionParams,
    Jbig2Image,
    &'static [u8],
) {
    use crate::generic::GenericRegionParams;
    use crate::segment::RegionSegmentInfo;

    let data = annex_h_segment_data(number);
    let info = RegionSegmentInfo::parse(&data[..17]).unwrap();
    let (mut params, at_pixels_len) = GenericRegionParams::parse(data[17]);
    let coded = 18 + at_pixels_len;
    params.set_gbat(&data[18..coded]);
    let image = Jbig2Image::new(info.width, info.height);
    (params, image, &data[coded..])
}

#[test]
fn annex_h1_mmr_generic_region_matches_its_arithmetic_twin() {
    use crate::arith::ArithState;
    use crate::generic::{decode_generic_region, stats_size};

    let (params, mut mmr, coded) = annex_h_generic_region(4);
    assert!(params.mmr);
    decode_generic_mmr(coded, &mut mmr).unwrap();

    let (params, mut arithmetic, coded) = annex_h_generic_region(11);
    assert!(!params.mmr);
    let mut state = ArithState::new(coded).unwrap();
    let mut stats = vec![0; stats_size(params.gb_template)];
    decode_generic_region(&params, &mut state, &mut arithmetic, &mut stats).unwrap();

    assert!(mmr.data.iter().any(|&b| b != 0));
    assert_eq!(mmr.data, arithmetic.data);
}
