use crate::decode;
use crate::decode_embedded;
use crate::decode_embedded_with_globals;
use crate::decode_embedded_with_limit;
use crate::decode_with_limit;
use crate::decoder::{Decoder, DecoderState, StoredSegment};
use crate::error::{Jbig2Error, Result};
use crate::header::MAGIC;
use crate::image::{ComposeOp, Jbig2Image};
use crate::refinement::{refinement_stats_size, RefinementRegionParams};
use crate::tests::api::page_rows;
use crate::tests::budget::{
    embedded, end_of_page, end_of_stripe, generic_region, is_invalid_data,
    lists_and_the_page_given, lists_of, page_info, region_info, segment, UNKNOWN_HEIGHT,
};
use crate::tests::generic::{rows, Rng};
use crate::tests::image::black;
use crate::tests::mmr::{annex_h_segment_data, annex_h_segments, pack, ANNEX_H, EOFB};
use crate::tests::page::{page_pixels, STRIPES_OF_4};
use crate::tests::refinement::{
    blobs, encode, encode_decisions, params_with_grat, random_params, refined_from, NOMINAL_GRAT,
};
use crate::tests::segment::make_segment_header;
use crate::tests::symbol_dict::{segment_data, template_0, Coder, TEMPLATE_0_AT};
use crate::tests::text::dictionary_of;
use crate::tests::work::{instances, numbered, text_data, TOP_LEFT};

const SEGMENT_HEADER_BYTES: usize = 11;

/// Build a minimal JBIG2 file: file header + page info + end of page + end of file.
fn make_minimal_jbig2(width: u32, height: u32) -> Vec<u8> {
    let mut buf = Vec::new();

    // File header: sequential, 1 page known
    buf.extend_from_slice(&MAGIC);
    buf.push(0x01); // flags: sequential, pages known
    buf.extend_from_slice(&1u32.to_be_bytes());

    // Segment 0: Page Information (type 48)
    // Header: number=0, flags=48, rtscarf=0 refs, page=1, data_length=19
    buf.extend_from_slice(&0u32.to_be_bytes()); // segment number
    buf.push(48); // flags (type = PageInformation)
    buf.push(0x00); // rtscarf: 0 referred-to segments
    buf.push(1); // page association
    buf.extend_from_slice(&19u32.to_be_bytes()); // data length

    // Page info data (19 bytes)
    buf.extend_from_slice(&width.to_be_bytes());
    buf.extend_from_slice(&height.to_be_bytes());
    buf.extend_from_slice(&0u32.to_be_bytes()); // x_resolution
    buf.extend_from_slice(&0u32.to_be_bytes()); // y_resolution
    buf.push(0); // flags
    buf.extend_from_slice(&0u16.to_be_bytes()); // striping (none)

    // Segment 1: End of Page (type 49)
    buf.extend_from_slice(&1u32.to_be_bytes()); // segment number
    buf.push(49); // flags
    buf.push(0x00);
    buf.push(1); // page association
    buf.extend_from_slice(&0u32.to_be_bytes()); // data length = 0

    // Segment 2: End of File (type 51)
    buf.extend_from_slice(&2u32.to_be_bytes());
    buf.push(51);
    buf.push(0x00);
    buf.push(0); // page association = 0
    buf.extend_from_slice(&0u32.to_be_bytes());

    buf
}

#[test]
fn sequential_state_machine() {
    let data = make_minimal_jbig2(8, 8);
    let mut dec = Decoder::new();

    dec.write(&data).unwrap();

    assert_eq!(dec.state, DecoderState::Eof);

    // Should have a completed page
    let page = dec.page_out();
    assert!(page.is_some());
    let img = page.unwrap();
    assert_eq!(img.width, 8);
    assert_eq!(img.height, 8);
}

#[test]
fn embedded_mode() {
    let mut dec = Decoder::new_embedded();
    assert_eq!(dec.state, DecoderState::SequentialHeader);

    // Feed page info segment directly (no file header)
    let mut buf = Vec::new();

    // Segment 0: Page Information
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf.push(48);
    buf.push(0x00);
    buf.push(1);
    buf.extend_from_slice(&19u32.to_be_bytes());

    // Page info data
    buf.extend_from_slice(&16u32.to_be_bytes()); // width
    buf.extend_from_slice(&4u32.to_be_bytes()); // height
    buf.extend_from_slice(&0u32.to_be_bytes()); // x_res
    buf.extend_from_slice(&0u32.to_be_bytes()); // y_res
    buf.push(0);
    buf.extend_from_slice(&0u16.to_be_bytes());

    // End of page
    buf.extend_from_slice(&1u32.to_be_bytes());
    buf.push(49);
    buf.push(0x00);
    buf.push(1);
    buf.extend_from_slice(&0u32.to_be_bytes());

    // End of file
    buf.extend_from_slice(&2u32.to_be_bytes());
    buf.push(51);
    buf.push(0x00);
    buf.push(0);
    buf.extend_from_slice(&0u32.to_be_bytes());

    dec.write(&buf).unwrap();

    let page = dec.page_out();
    assert!(page.is_some());
    let img = page.unwrap();
    assert_eq!(img.width, 16);
    assert_eq!(img.height, 4);
}

#[test]
fn incremental_write() {
    // Feed data byte by byte
    let data = make_minimal_jbig2(4, 4);
    let mut dec = Decoder::new();

    for &b in &data {
        dec.write(&[b]).unwrap();
    }

    assert_eq!(dec.state, DecoderState::Eof);
    assert!(dec.page_out().is_some());
}

#[test]
fn no_page_before_complete() {
    // Feed only file header + page info, but no end of page
    let mut buf = Vec::new();
    buf.extend_from_slice(&MAGIC);
    buf.push(0x01);
    buf.extend_from_slice(&1u32.to_be_bytes());

    let mut dec = Decoder::new();
    dec.write(&buf).unwrap();

    // No completed page yet
    assert!(dec.page_out().is_none());
}

fn generic_region_of(flags: u8, after_flags: &[u8]) -> Vec<u8> {
    let mut data = region_info(16, 16, 0, 0);
    data.push(flags);
    data.extend_from_slice(after_flags);
    embedded(&[
        page_info(16, 16, 0),
        segment(1, 38, &[], &data),
        end_of_page(2),
    ])
}

fn assert_generic_header_bound(flags: u8, adaptive_template_bytes: usize) {
    let too_short = Err(Jbig2Error::InvalidData(
        "generic region segment too short".into(),
    ));
    for present in 0..adaptive_template_bytes {
        assert_eq!(
            decode_embedded(&generic_region_of(flags, &vec![0; present])).map(|_| ()),
            too_short,
            "{} of {} adaptive template bytes",
            present,
            adaptive_template_bytes
        );
    }
    let mut complete = vec![0xFF; adaptive_template_bytes];
    complete.extend_from_slice(&[0x00, 0x00]);
    assert!(decode_embedded(&generic_region_of(flags, &complete)).is_ok());
}

#[test]
fn generic_region_template_0_needs_eight_adaptive_template_bytes() {
    assert_generic_header_bound(0x00, 8);
}

#[test]
fn generic_region_template_0_with_exttemplate_reads_32_adaptive_template_bytes() {
    assert_eq!(
        decode_embedded(&generic_region_of(0x10, &[0xFF; 31])).map(|_| ()),
        Err(Jbig2Error::InvalidData(
            "generic region segment too short".into()
        ))
    );
    let mut complete = vec![0xFF; 32];
    complete.extend_from_slice(&[0x00, 0x00]);
    assert!(matches!(
        decode_embedded(&generic_region_of(0x10, &complete)),
        Err(Jbig2Error::UnsupportedFeature(_))
    ));
}

#[test]
fn generic_region_templates_1_to_3_need_two_adaptive_template_bytes() {
    for flags in [0x02, 0x04, 0x06] {
        assert_generic_header_bound(flags, 2);
    }
}

fn on_page(mut segment: Vec<u8>, page: u8) -> Vec<u8> {
    let page_association_at = 6;
    segment[page_association_at] = page;
    segment
}

fn end_of_file(number: u32) -> Vec<u8> {
    make_segment_header(number, 51, &[], 0, 0)
}

#[test]
fn each_segment_goes_to_the_page_its_page_association_names() {
    let pages = decode_embedded(&embedded(&[
        on_page(page_info(16, 16, 0), 1),
        on_page(page_info(16, 16, 0), 2),
        on_page(generic_region(2, 16, 16, 0, 0), 2),
        on_page(end_of_page(3), 1),
        on_page(end_of_page(4), 2),
    ]))
    .unwrap();
    assert_eq!(pages.len(), 2);
    assert!(!page_pixels(&pages[0]).contains(&1));
    assert!(page_pixels(&pages[1]).contains(&1));

    let alone = decode_embedded(&embedded(&[
        page_info(16, 16, 0),
        generic_region(1, 16, 16, 0, 0),
        end_of_page(2),
    ]))
    .unwrap();
    assert_eq!(page_pixels(&pages[1]), page_pixels(&alone[0]));
}

#[test]
fn segment_acting_on_a_page_outside_its_information_and_end_is_invalid_data() {
    assert!(is_invalid_data(&[
        generic_region(0, 16, 16, 0, 0),
        page_info(16, 16, 0),
        end_of_page(2),
    ]));
    assert!(is_invalid_data(&[
        page_info(16, 16, 0),
        end_of_page(1),
        generic_region(2, 16, 16, 0, 0),
    ]));
    assert!(is_invalid_data(&[
        page_info(16, 16, 0),
        end_of_page(1),
        end_of_page(2),
    ]));
    assert!(is_invalid_data(&[
        page_info(16, 16, 0),
        on_page(generic_region(1, 16, 16, 0, 0), 2),
        end_of_page(2),
    ]));
}

#[test]
fn second_page_information_for_an_open_page_is_ignored() {
    let pages = decode_embedded(&embedded(&[
        page_info(16, 16, 0),
        generic_region(1, 16, 16, 0, 0),
        page_info(8, 8, 0),
        end_of_page(3),
    ]))
    .unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!((pages[0].width, pages[0].height), (16, 16));
    assert!(page_pixels(&pages[0]).contains(&1));
}

#[test]
fn page_information_after_its_end_of_page_is_invalid_data() {
    assert!(is_invalid_data(&[
        page_info(16, 16, 0),
        end_of_page(1),
        page_info(16, 8, 0),
    ]));
}

#[test]
fn page_segments_not_associated_with_a_page_are_invalid_data() {
    assert!(is_invalid_data(&[on_page(page_info(16, 16, 0), 0)]));
    assert!(is_invalid_data(&[
        page_info(16, 16, 0),
        on_page(generic_region(1, 16, 16, 0, 0), 0),
        end_of_page(2),
    ]));
    assert!(is_invalid_data(&[
        page_info(16, 16, 0),
        on_page(end_of_page(1), 0),
    ]));
}

#[test]
fn dictionary_associated_with_a_page_not_begun_is_kept() {
    let symbol_dictionary_of_no_symbols = segment(
        0,
        0,
        &[],
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let pages = decode_embedded(&embedded(&[
        symbol_dictionary_of_no_symbols,
        page_info(16, 16, 0),
        end_of_page(2),
    ]))
    .unwrap();
    assert_eq!(pages.len(), 1);
}

#[test]
fn end_of_file_inside_a_page_is_invalid_data() {
    let stream = embedded(&[page_info(16, 16, 0), end_of_file(1), end_of_page(2)]);
    assert!(matches!(
        decode_embedded(&stream),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[test]
fn nothing_after_the_end_of_file_is_read_or_kept() {
    let mut stream = embedded(&[page_info(16, 16, 0), end_of_page(1), end_of_file(2)]);
    stream.extend_from_slice(&embedded(&[on_page(page_info(16, 16, 0), 2)]));
    let mut decoder = Decoder::new_embedded();
    decoder.write(&stream).unwrap();
    decoder.write(&[0xFF; 64]).unwrap();
    assert_eq!(decoder.state, DecoderState::Eof);
    assert!(decoder.buf.unread().is_empty());
    assert!(decoder.page_out().is_some());
    assert!(decoder.page_out().is_none());
}

#[test]
fn region_with_a_combination_operator_above_4_is_invalid_data() {
    for op in 5..8 {
        let mut region = generic_region(1, 16, 16, 0, 0);
        let region_flags_at = SEGMENT_HEADER_BYTES + 16;
        region[region_flags_at] = op;
        assert!(
            is_invalid_data(&[page_info(16, 16, 0), region, end_of_page(2)]),
            "operator {op}"
        );
    }
}

fn file_of(organization_flags: u8, pages: u32, segments: &[Vec<u8>]) -> Vec<u8> {
    let mut file = MAGIC.to_vec();
    file.push(organization_flags);
    file.extend_from_slice(&pages.to_be_bytes());
    if organization_flags & 1 == 1 {
        file.extend_from_slice(&segments.concat());
    } else {
        for segment in segments {
            file.extend_from_slice(&segment[..SEGMENT_HEADER_BYTES]);
        }
        for segment in segments {
            file.extend_from_slice(&segment[SEGMENT_HEADER_BYTES..]);
        }
    }
    file
}

#[test]
fn random_access_file_decodes_as_its_sequential_twin() {
    let segments = [
        page_info(16, 16, 0),
        generic_region(1, 16, 16, 0, 0),
        end_of_page(2),
        end_of_file(3),
    ];
    let sequential = decode(&file_of(0x01, 1, &segments)).unwrap();
    let random_access = file_of(0x00, 1, &segments);
    assert_ne!(random_access, file_of(0x01, 1, &segments));
    let whole = decode(&random_access).unwrap();

    let mut decoder = Decoder::new();
    for byte in &random_access {
        decoder.write(&[*byte]).unwrap();
    }
    let byte_by_byte = decoder.page().unwrap();

    assert_eq!(sequential.len(), 1);
    assert!(page_pixels(&sequential[0]).contains(&1));
    for page in [&whole[0], &byte_by_byte] {
        assert_eq!((page.width, page.height), (16, 16));
        assert_eq!(page_pixels(page), page_pixels(&sequential[0]));
    }
    assert_eq!(decoder.state, DecoderState::Eof);
}

#[test]
fn an_error_is_returned_by_every_later_write() {
    let color_palette = 54;
    let mut decoder = Decoder::new_embedded();
    let first = decoder.write(&embedded(&[
        page_info(16, 16, 0),
        end_of_page(1),
        on_page(page_info(16, 16, 0), 2),
        segment(3, color_palette, &[], &[]),
    ]));
    assert_eq!(
        first,
        Err(Jbig2Error::UnsupportedFeature(
            "color palette (type 54)".into()
        ))
    );
    let rest = embedded(&[
        on_page(generic_region(4, 16, 16, 0, 0), 2),
        on_page(end_of_page(5), 2),
    ]);
    assert_eq!(decoder.write(&rest), first);
    assert_eq!(decoder.write(&[]), first);
    assert!(decoder.page_out().is_some());
    assert!(decoder.page_out().is_none());
}

#[test]
fn combination_operator_is_checked_before_the_region_is_decoded() {
    let mut region = generic_region(1, 16, 16, 0, 0);
    let region_flags_at = SEGMENT_HEADER_BYTES + 16;
    region[region_flags_at] = 5;
    let page_bytes = 2 * 16;
    let stream = embedded(&[page_info(16, 16, 0), region, end_of_page(2)]);
    assert_eq!(
        crate::decode_embedded_with_limit(&stream, lists_of(2, 1) + page_bytes).map(|_| ()),
        Err(Jbig2Error::InvalidData(
            "external combination operator above 4".into()
        ))
    );
}

#[test]
fn a_dictionary_the_decoder_cannot_decode_is_reported_not_left_empty() {
    let huffman_refinement_aggregate = 0x0003u16;
    let mut dictionary = huffman_refinement_aggregate.to_be_bytes().to_vec();
    dictionary.extend_from_slice(&[0xFF; 4]);
    dictionary.extend_from_slice(&1u32.to_be_bytes());
    dictionary.extend_from_slice(&1u32.to_be_bytes());
    dictionary.push(0);
    let result = decode_embedded(&embedded(&[
        segment(0, 0, &[], &dictionary),
        page_info(16, 16, 0),
        end_of_page(2),
    ]));
    assert!(
        matches!(result, Err(Jbig2Error::UnsupportedFeature(_))),
        "{result:?}"
    );
}

fn extension(number: u32, extension_type: u32) -> Vec<u8> {
    let mut data = extension_type.to_be_bytes().to_vec();
    data.extend_from_slice(b"Title\0An example\0\0");
    segment(number, 62, &[], &data)
}

#[test]
fn an_extension_with_the_necessary_bit_is_unsupported() {
    let page = |extension: Vec<u8>| {
        decode_embedded(&embedded(&[
            page_info(16, 16, 0),
            extension,
            end_of_page(2),
        ]))
    };
    let comment = page(extension(1, 0x2000_0000)).unwrap();
    assert_eq!(comment.len(), 1, "a single-byte coded comment is read past");
    for necessary in [0xA000_0000, 0xE000_0001] {
        assert_eq!(
            page(extension(1, necessary)).map(|pages| pages.len()),
            Err(Jbig2Error::UnsupportedFeature(
                "extension segment marked necessary (T.88 7.4.14)".into()
            )),
            "{necessary:#010x}"
        );
    }
}

#[test]
fn a_necessary_extension_without_the_reserved_bit_is_invalid_data() {
    assert!(is_invalid_data(&[
        page_info(16, 16, 0),
        extension(1, 0x8000_0000),
        end_of_page(2),
    ]));
}

#[test]
fn an_extension_shorter_than_its_type_field_is_invalid_data() {
    assert!(is_invalid_data(&[
        page_info(16, 16, 0),
        segment(1, 62, &[], &[0xA0, 0x00, 0x00]),
        end_of_page(2),
    ]));
}

const REGIONS_NOT_DECODED: [(u8, &str); 4] = [
    (4, "intermediate text region (type 4)"),
    (20, "intermediate halftone region (type 20)"),
    (36, "intermediate generic region (type 36)"),
    (40, "intermediate generic refinement region (type 40)"),
];

const REFERRING_REFINEMENTS_NOT_DECODED: [(u8, &str); 2] = [
    (
        IMMEDIATE_REFINEMENT,
        "immediate generic refinement region (type 42) referring to a segment",
    ),
    (
        IMMEDIATE_LOSSLESS_REFINEMENT,
        "immediate lossless generic refinement region (type 43) referring to a segment",
    ),
];

#[test]
fn a_region_the_decoder_does_not_decode_is_unsupported() {
    for (seg_type, name) in REGIONS_NOT_DECODED {
        for referred in [&[][..], &[1]] {
            assert_eq!(
                decode_embedded(&embedded(&[
                    page_info(16, 16, 0),
                    generic_region(1, 16, 16, 0, 0),
                    segment(2, seg_type, referred, &region_info(16, 16, 0, 0)),
                    end_of_page(3),
                ]))
                .map(|pages| pages.len()),
                Err(Jbig2Error::UnsupportedFeature(name.into())),
                "referring to {referred:?}"
            );
        }
    }
}

const IMMEDIATE_REFINEMENT: u8 = 42;
const IMMEDIATE_LOSSLESS_REFINEMENT: u8 = 43;
const REPLACE: u8 = 4;
const REGION_FLAGS_AT: usize = 16;
const REFINEMENT_FLAGS_AT: usize = 17;
const TEMPLATE_1: u8 = 0x01;
const TPGRON: u8 = 0x02;

fn refinement_info(width: u32, height: u32, x: u32, y: u32) -> Vec<u8> {
    let mut data = region_info(width, height, x, y);
    data[REGION_FLAGS_AT] = REPLACE;
    data
}

fn default_black(mut page_info: Vec<u8>) -> Vec<u8> {
    let page_flags_at = SEGMENT_HEADER_BYTES + 16;
    page_info[page_flags_at] = 0x04;
    page_info
}

#[test]
fn a_refinement_region_reads_the_page_outside_its_area_as_0() {
    let sltp = 0b0000_001000;
    let coded = encode_decisions(
        &[
            (sltp, 1),
            (0b0000_001111, 1),
            (0b0001_011111, 0),
            (0b0000_011010, 1),
            (sltp, 0),
            (0b0100_101111, 0),
            (0b0101_111010, 0),
            (sltp, 0),
            (0b0010_101100, 1),
            (0b0101_111100, 0),
            (0b1000_111000, 1),
        ],
        refinement_stats_size(1),
    );
    let mut data = refinement_info(3, 3, 1, 1);
    data.push(TEMPLATE_1 | TPGRON);
    data.extend_from_slice(&coded);
    for seg_type in [IMMEDIATE_REFINEMENT, IMMEDIATE_LOSSLESS_REFINEMENT] {
        let pages = decode_embedded(&embedded(&[
            default_black(page_info(5, 5, 0)),
            segment(1, seg_type, &[], &data),
            end_of_page(2),
        ]))
        .unwrap();
        assert_eq!(
            page_rows(&pages[0], (0, 0), (5, 5)),
            ["#####", "##.##", "#.#.#", "##.##", "#####"],
            "type {seg_type}"
        );
    }
}

#[test]
fn an_immediate_refinement_region_referring_to_a_segment_is_unsupported() {
    let data = white_refinement(16, 16, 0, 0);
    for (seg_type, name) in REFERRING_REFINEMENTS_NOT_DECODED {
        let after = |page: Vec<Vec<u8>>, referred: &[u8]| {
            let refinement = segment(2, seg_type, referred, &data);
            decode_embedded(&embedded(&[page.concat(), refinement, end_of_page(3)]))
                .map(|pages| pages.len())
        };
        let page = || vec![page_info(16, 16, 0), generic_region(1, 16, 16, 0, 0)];
        assert_eq!(after(page(), &[]), Ok(1));
        for referred in [&[1][..], &[0, 1]] {
            assert_eq!(
                after(page(), referred),
                Err(Jbig2Error::UnsupportedFeature(name.into())),
                "referring to {referred:?}"
            );
        }
        for referred in [&[][..], &[1]] {
            let on_no_page = after(vec![], referred);
            assert!(
                matches!(on_no_page, Err(Jbig2Error::InvalidData(_))),
                "{on_no_page:?}"
            );
        }
    }
}

fn refinement_data(
    params: &RefinementRegionParams,
    refined: &Jbig2Image,
    x: u32,
    y: u32,
) -> Vec<u8> {
    let mut data = refinement_info(refined.width, refined.height, x, y);
    data.push(params.gr_template | u8::from(params.tpgron) << 1);
    if params.gr_template == 0 {
        data.extend(params.grat.map(|at| at as u8));
    }
    data.extend_from_slice(&encode(params, refined));
    data
}

fn white_refinement(width: u32, height: u32, x: u32, y: u32) -> Vec<u8> {
    let params = RefinementRegionParams {
        reference: Jbig2Image::new(width, height),
        ..params_with_grat(0, NOMINAL_GRAT)
    };
    refinement_data(&params, &Jbig2Image::new(width, height), x, y)
}

fn drawn(number: u32, image: &Jbig2Image) -> Vec<u8> {
    let mut data = region_info(image.width, image.height, 0, 0);
    data[REGION_FLAGS_AT] = REPLACE;
    let arithmetic_template_0 = 0x00;
    data.push(arithmetic_template_0);
    data.extend(TEMPLATE_0_AT.map(|at| at as u8));
    let mut coder = Coder::new(0);
    coder.generic(&template_0(), image);
    data.extend_from_slice(&coder.finish());
    segment(number, 38, &[], &data)
}

struct RefinedPage {
    info: Vec<u8>,
    drawn: Jbig2Image,
    ends: Vec<Vec<u8>>,
    before: Jbig2Image,
}

impl RefinedPage {
    fn refined_at(
        &self,
        rng: &mut Rng,
        case: u32,
        (x, y): (u32, u32),
        (width, height): (u32, u32),
    ) {
        let mut reference = Jbig2Image::new(width, height);
        for row in 0..height {
            for column in 0..width {
                let value = self.before.get_pixel(x + column, y + row);
                reference.set_pixel(column, row, value);
            }
        }
        let params = RefinementRegionParams {
            reference,
            reference_dx: 0,
            reference_dy: 0,
            ..random_params(rng, (case % 2) as u8, case % 4 >= 2)
        };
        let refined = refined_from(rng, &params, width, height);
        let mut expected = self.before.clone();
        for row in 0..height {
            for column in 0..width {
                expected.set_pixel(x + column, y + row, refined.get_pixel(column, row));
            }
        }

        let refinement = refinement_data(&params, &refined, x, y);
        let mut stream = vec![
            self.info.clone(),
            drawn(1, &self.drawn),
            segment(2, IMMEDIATE_REFINEMENT, &[], &refinement),
        ];
        stream.extend_from_slice(&self.ends);
        let pages = decode_embedded(&embedded(&stream)).unwrap();
        let size = (self.before.width, self.before.height);
        assert_eq!((pages[0].width, pages[0].height), size);
        assert_eq!(
            page_rows(&pages[0], (0, 0), size),
            rows(&expected),
            "case {case}: {width}x{height} at ({x}, {y}), {params:?}"
        );
    }
}

#[test]
fn a_refinement_region_replaces_the_part_of_the_page_it_covers() {
    let mut rng = Rng(26);
    for case in 0..200 {
        let before = blobs(&mut rng, 30, 12);
        let info = page_info(30, 12, 0);
        let page = RefinedPage {
            info: if case % 8 >= 4 {
                default_black(info)
            } else {
                info
            },
            drawn: before.clone(),
            ends: vec![end_of_page(3)],
            before,
        };
        let at = (rng.below(34) as u32, rng.below(14) as u32);
        let size = (1 + rng.below(40) as u32, 1 + rng.below(16) as u32);
        page.refined_at(&mut rng, case, at, size);
    }
}

#[test]
fn rows_a_page_of_unknown_height_does_not_hold_are_refined_from_its_default_pixel_value() {
    let mut rng = Rng(27);
    for case in 0..64 {
        let black = case % 8 >= 4;
        let rows_held = 1 + case % 3;
        let drawn = blobs(&mut rng, 20, rows_held);
        let mut before = Jbig2Image::new(20, 8);
        before.clear(u8::from(black));
        before.compose(&drawn, 0, 0, ComposeOp::Replace).unwrap();
        let info = page_info(20, UNKNOWN_HEIGHT, 0x8008);
        let page = RefinedPage {
            info: if black { default_black(info) } else { info },
            drawn,
            ends: vec![end_of_stripe(3, 7), end_of_page(4)],
            before,
        };
        let at = (rng.below(22) as u32, rng.below(6) as u32);
        let size = (1 + rng.below(24) as u32, 8 - at.1);
        page.refined_at(&mut rng, case, at, size);
    }
}

fn refining(data: &[u8]) -> Result<usize> {
    decode_embedded(&embedded(&[
        page_info(16, 16, 0),
        segment(1, IMMEDIATE_REFINEMENT, &[], data),
        end_of_page(2),
    ]))
    .map(|pages| pages.len())
}

#[test]
fn a_refinement_region_of_the_page_not_combined_by_replace_is_invalid_data() {
    let mut data = white_refinement(16, 16, 0, 0);
    assert_eq!(refining(&data), Ok(1));
    for op in (0..8).filter(|&op| op != REPLACE) {
        data[REGION_FLAGS_AT] = op;
        let result = refining(&data);
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "operator {op}: {result:?}"
        );
    }
}

#[test]
fn a_reserved_refinement_region_flag_is_invalid_data() {
    let data = white_refinement(16, 16, 0, 0);
    for bit in 2..8 {
        let mut data = data.clone();
        data[REFINEMENT_FLAGS_AT] |= 1 << bit;
        let result = refining(&data);
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "bit {bit}: {result:?}"
        );
    }
}

#[test]
fn a_refinement_region_shorter_than_its_header_is_invalid_data() {
    let mut template_1 = white_refinement(16, 16, 0, 0);
    template_1[REFINEMENT_FLAGS_AT] = TEMPLATE_1;
    for (data, header_bytes) in [(white_refinement(16, 16, 0, 0), 22), (template_1, 18)] {
        for present in 0..header_bytes {
            assert_eq!(
                refining(&data[..present]),
                Err(Jbig2Error::InvalidData(
                    "generic refinement region segment too short".into()
                )),
                "{present} of {header_bytes} bytes"
            );
        }
        assert_eq!(refining(&data[..header_bytes + 1]), Ok(1));
    }
}

#[test]
fn a_refinement_region_charges_its_reference_and_its_bitmap() {
    let (page_bytes, reference_bytes, region_bytes) = (2 * 16, 2 * 12, 3 * 20);
    let stream = embedded(&[
        page_info(16, 16, 0),
        segment(
            1,
            IMMEDIATE_REFINEMENT,
            &[],
            &white_refinement(24, 20, 1, 4),
        ),
        end_of_page(2),
    ]);
    let exact = lists_and_the_page_given(3) + page_bytes + reference_bytes + region_bytes;
    let decoded = |limit| decode_embedded_with_limit(&stream, limit).map(|pages| pages.len());
    assert_eq!(decoded(exact), Ok(1));
    assert_eq!(decoded(exact - 1), Err(Jbig2Error::LimitExceeded));
}

#[test]
fn a_refinement_region_the_stripe_rules_refuse_leaves_the_page_as_it_was() {
    let striped = || page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4);
    let two_rows = || generic_region(1, 8, 2, 0, 0);
    for (before, height, y) in [
        (vec![striped(), two_rows()], 1, 5),
        (vec![striped(), two_rows(), end_of_stripe(2, 2)], 2, 2),
    ] {
        let mut decoder = Decoder::new_embedded();
        decoder.write(&embedded(&before)).unwrap();
        let data = white_refinement(8, height, 0, y);
        let result = decoder.write(&segment(3, IMMEDIATE_REFINEMENT, &[], &data));
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "{result:?}"
        );
        let held = decoder.pages[0].page.image.as_ref().unwrap();
        assert_eq!(held.height, 2);
    }
    assert!(is_invalid_data(&[
        striped(),
        end_of_stripe(1, 3),
        segment(2, IMMEDIATE_REFINEMENT, &[], &white_refinement(8, 1, 8, 4)),
        end_of_page(3),
    ]));
}

#[test]
fn a_reserved_segment_type_is_invalid_data() {
    let defined_by_7_3 = [
        0, 4, 6, 7, 16, 20, 22, 23, 36, 38, 39, 40, 42, 43, 48, 49, 50, 51, 52, 53, 54, 62,
    ];
    let deferred_non_retain = 0x80;
    for reserved in (0..64).filter(|seg_type| !defined_by_7_3.contains(seg_type)) {
        assert_eq!(
            decode_embedded(&embedded(&[
                page_info(16, 16, 0),
                segment(1, deferred_non_retain | reserved, &[], &[]),
                end_of_page(2),
            ]))
            .map(|pages| pages.len()),
            Err(Jbig2Error::InvalidData(format!(
                "reserved segment type {reserved} (T.88 7.3)"
            )))
        );
    }
}

#[test]
fn a_profile_code_table_or_unnecessary_extension_is_read_past() {
    let drawn = |read_past: Option<Vec<u8>>, globals: &[u8]| {
        let mut segments = vec![page_info(16, 16, 0)];
        segments.extend(read_past);
        segments.extend([generic_region(2, 16, 16, 0, 0), end_of_page(3)]);
        decode_embedded_with_globals(&embedded(&segments), globals)
            .map(|pages| page_pixels(&pages[0]))
    };
    let alone = drawn(None, &[]);
    assert!(alone.as_ref().unwrap().contains(&1));
    let no_profile = 0u32.to_be_bytes();
    for read_past in [
        segment(1, 52, &[], &no_profile),
        segment(1, 53, &[], &[0; 9]),
        extension(1, 0x2000_0000),
    ] {
        let seg_type = read_past[4];
        assert_eq!(drawn(None, &read_past), alone, "type {seg_type} in globals");
        assert_eq!(drawn(Some(read_past), &[]), alone, "type {seg_type}");
    }
}

#[test]
fn a_region_the_decoder_does_not_decode_outside_its_open_page_is_invalid_data() {
    let outside = Err(Jbig2Error::InvalidData(
        "segment associated with a page outside its page information and end of page".into(),
    ));
    for (seg_type, _) in REGIONS_NOT_DECODED {
        let region = segment(2, seg_type, &[], &region_info(16, 16, 0, 0));
        for segments in [
            vec![region.clone()],
            vec![page_info(16, 16, 0), end_of_page(1), region],
        ] {
            assert_eq!(
                decode_embedded(&embedded(&segments)).map(|pages| pages.len()),
                outside,
                "type {seg_type}"
            );
        }
    }
}

#[test]
fn the_first_of_an_invalid_and_an_unsupported_segment_decides_the_error() {
    let reserved = |number| segment(number, 1, &[], &[]);
    let unsupported = |number| segment(number, 40, &[], &region_info(16, 16, 0, 0));
    let error = |first, second| {
        decode_embedded(&embedded(&[
            page_info(16, 16, 0),
            first,
            second,
            end_of_page(3),
        ]))
        .map(|pages| pages.len())
    };
    assert_eq!(
        error(reserved(1), unsupported(2)),
        Err(Jbig2Error::InvalidData(
            "reserved segment type 1 (T.88 7.3)".into()
        ))
    );
    assert_eq!(
        error(unsupported(1), reserved(2)),
        Err(Jbig2Error::UnsupportedFeature(
            "intermediate generic refinement region (type 40)".into()
        ))
    );
}

const UNKNOWN_DATA_LENGTH: u32 = 0xFFFF_FFFF;
const ANNEX_H_MMR_REGION: u32 = 4;
const ANNEX_H_ARITHMETIC_REGION: u32 = 11;

const ANNEX_H_MMR_BITS_OF_ALL_ROWS: usize = 204;
const ANNEX_H_MMR_BITS_OF_THE_FIRST_20_ROWS: usize = 108;

fn annex_h_region_as_published_at_origin(number: u32) -> Vec<u8> {
    let mut data = annex_h_segment_data(number).to_vec();
    let region_x_and_y = 8..16;
    data[region_x_and_y].fill(0);
    data
}

fn annex_h_region_at_origin(number: u32) -> Vec<u8> {
    let data = annex_h_region_as_published_at_origin(number);
    if number == ANNEX_H_MMR_REGION {
        ended_by_eofb(&data, ANNEX_H_MMR_BITS_OF_ALL_ROWS)
    } else {
        data
    }
}

fn ended_by_eofb(region: &[u8], coded_bits: usize) -> Vec<u8> {
    let header_bytes = 18;
    let bits: String = region[header_bytes..]
        .iter()
        .map(|byte| format!("{byte:08b}"))
        .collect();
    let mut data = region[..header_bytes].to_vec();
    data.extend_from_slice(&pack(&[&bits[..coded_bits], EOFB]));
    data
}

fn immediate_generic_region_of_unknown_length(number: u32, data: &[u8]) -> Vec<u8> {
    let mut region = make_segment_header(number, 38, &[], 1, UNKNOWN_DATA_LENGTH);
    region.extend_from_slice(data);
    region
}

fn ended_by_row_count(data: &[u8], row_count: u32) -> Vec<u8> {
    let mut data = data.to_vec();
    if data[17] & 1 == 1 {
        data.extend_from_slice(&[0x00, 0x00]);
    } else {
        assert_eq!(data[data.len() - 2..], [0xFF, 0xAC]);
    }
    data.extend_from_slice(&row_count.to_be_bytes());
    data
}

fn on_54_by_44_page(region: Vec<u8>) -> [Vec<u8>; 3] {
    [page_info(54, 44, 0), region, end_of_page(2)]
}

fn of_known_length(data: &[u8]) -> Vec<u8> {
    segment(1, 38, &[], data)
}

fn of_unknown_length(data: &[u8], row_count: u32) -> Vec<u8> {
    immediate_generic_region_of_unknown_length(1, &ended_by_row_count(data, row_count))
}

fn decoded_one_byte_per_write(stream: &[u8], mut decoder: Decoder) -> crate::Page {
    for byte in stream {
        decoder.write(&[*byte]).unwrap();
    }
    decoder.page().unwrap()
}

#[test]
fn input_that_ends_inside_a_segment_of_an_open_page_is_invalid_data() {
    let region = generic_region(1, 16, 16, 0, 0);
    for present in SEGMENT_HEADER_BYTES..region.len() {
        assert!(
            is_invalid_data(&[page_info(16, 16, 0), region[..present].to_vec()]),
            "{present} of {} bytes",
            region.len()
        );
    }

    let data = annex_h_region_at_origin(ANNEX_H_ARITHMETIC_REGION);
    let end_sequence_bytes = 2;
    let unended = &data[..data.len() - end_sequence_bytes];
    assert!(is_invalid_data(&[
        page_info(54, 44, 0),
        immediate_generic_region_of_unknown_length(1, unended),
    ]));
}

#[test]
fn every_page_open_where_the_input_ends_is_given() {
    let pages = decode_embedded(&embedded(&[
        on_page(page_info(16, 16, 0), 1),
        on_page(page_info(8, 8, 0), 2),
        on_page(page_info(4, 4, 0), 3),
        on_page(end_of_page(3), 2),
    ]))
    .unwrap();
    let widths: Vec<u32> = pages.iter().map(|page| page.width).collect();
    assert_eq!(widths, [16, 8, 4]);
}

#[test]
fn trailing_bytes_too_few_for_a_segment_header_are_ignored() {
    let end_marker = [0xFF, 0xAB];
    let header_of_a_region = &generic_region(1, 16, 16, 0, 0)[..SEGMENT_HEADER_BYTES];
    let long_form_count_without_its_segment_numbers =
        [0, 0, 0, 1, 38, 0xE0, 0, 0, 200, 0, 0, 0, 0, 0, 0];
    for trailing in [
        &b"\n"[..],
        &end_marker,
        &header_of_a_region[..10],
        &long_form_count_without_its_segment_numbers,
    ] {
        let stream = [&page_info(16, 16, 0), trailing].concat();
        assert_eq!(
            decode_embedded(&stream).map(|pages| pages.len()),
            Ok(1),
            "{trailing:02X?}"
        );
    }
}

#[test]
fn input_that_ends_inside_a_segment_with_no_page_open_keeps_the_pages_before_it() {
    let cut_page_information = &on_page(page_info(8, 8, 0), 2)[..20];
    let complete = [page_info(16, 16, 0), end_of_page(1)].concat();
    assert_eq!(
        decode_embedded(&[&complete, cut_page_information].concat()).map(|pages| pages.len()),
        Ok(1)
    );
    assert_eq!(
        decode_embedded(cut_page_information).map(|pages| pages.len()),
        Ok(0)
    );
}

#[test]
fn an_unknown_height_page_open_where_the_input_ends_takes_its_height_from_its_end_row() {
    let page = || page_info(0x1_0000, UNKNOWN_HEIGHT, STRIPES_OF_4);
    let exact = lists_and_the_page_given(2) + 4 * 0x1_0000 / 8;
    let ended_at_row_3 = embedded(&[page(), end_of_stripe(1, 3)]);
    let height = |limit| {
        decode_embedded_with_limit(&ended_at_row_3, limit)
            .map(|pages| pages.iter().map(|page| page.height).collect::<Vec<_>>())
    };
    assert_eq!(height(exact), Ok(vec![4]));
    assert_eq!(height(exact - 1), Err(Jbig2Error::LimitExceeded));

    assert!(is_invalid_data(&[page()]));
    let right_of_the_page = 0x1_0000;
    assert!(is_invalid_data(&[
        page(),
        end_of_stripe(1, 3),
        generic_region(2, 8, 1, right_of_the_page, 4),
    ]));
}

#[test]
fn only_finish_gives_the_open_page_of_a_file() {
    let without_end_of_page = file_of(0x01, 1, &[page_info(16, 16, 0)]);
    assert_eq!(decode(&without_end_of_page).map(|pages| pages.len()), Ok(0));
    assert_eq!(
        decode_with_limit(&without_end_of_page, usize::MAX).map(|pages| pages.len()),
        Ok(0)
    );
    let mut decoder = Decoder::new();
    decoder.write(&without_end_of_page).unwrap();
    decoder.finish().unwrap();
    assert!(decoder.page().is_some());
}

#[test]
fn a_random_access_file_that_ends_inside_the_data_of_an_open_page_is_invalid_data() {
    let region = generic_region(1, 16, 16, 0, 0);
    let region_data_bytes = region.len() - SEGMENT_HEADER_BYTES;
    let file = file_of(
        0x00,
        1,
        &[page_info(16, 16, 0), region, end_of_page(2), end_of_file(3)],
    );
    for missing in [1, region_data_bytes] {
        let mut decoder = Decoder::new();
        decoder.write(&file[..file.len() - missing]).unwrap();
        assert!(
            matches!(decoder.finish(), Err(Jbig2Error::InvalidData(_))),
            "{missing} bytes missing"
        );
        assert!(decoder.page().is_none());
    }
}

#[test]
fn finish_completes_the_page_of_a_stream_written_a_byte_at_a_time() {
    let mut decoder = Decoder::new_embedded();
    let (globals, [first_page, ..]) = annex_h_globals_and_pages_as_a_pdf_stores_them();
    decoder.set_globals(&globals).unwrap();
    for byte in first_page {
        decoder.write(&[byte]).unwrap();
        assert!(decoder.page().is_none());
    }
    decoder.finish().unwrap();
    let page = decoder.page().unwrap();
    assert_eq!(
        page_pixels(&page),
        page_pixels(&decode(ANNEX_H).unwrap()[0])
    );

    decoder.finish().unwrap();
    assert!(decoder.page().is_none());
}

#[test]
fn nothing_written_after_finish_is_read_or_kept() {
    let mut decoder = Decoder::new_embedded();
    let first_bytes_of_a_header = [0, 0, 0];
    decoder.write(&page_info(16, 16, 0)).unwrap();
    decoder.write(&first_bytes_of_a_header).unwrap();
    decoder.finish().unwrap();
    assert!(decoder.buf.unread().is_empty());
    decoder
        .write(&embedded(&[
            on_page(page_info(8, 8, 0), 2),
            on_page(end_of_page(2), 2),
        ]))
        .unwrap();
    assert!(decoder.buf.unread().is_empty());
    decoder.finish().unwrap();
    assert_eq!(decoder.page().map(|page| page.width), Some(16));
    assert!(decoder.page().is_none());
}

#[test]
fn an_error_from_finish_is_returned_by_every_later_call() {
    let mut decoder = Decoder::new_embedded();
    decoder
        .write(&embedded(&[
            page_info(16, 16, 0),
            end_of_page(1),
            on_page(page_info(16, 16, 0), 2),
        ]))
        .unwrap();
    let region = on_page(generic_region(3, 16, 16, 0, 0), 2);
    let (written, missing) = region.split_at(region.len() - 1);
    decoder.write(written).unwrap();
    let first = decoder.finish();
    assert!(
        matches!(first, Err(Jbig2Error::InvalidData(_))),
        "{first:?}"
    );
    assert_eq!(decoder.write(missing), first);
    assert_eq!(decoder.finish(), first);
    assert!(decoder.page().is_some());
    assert!(decoder.page().is_none());
}

#[test]
fn finish_after_a_failed_write_returns_its_error_and_completes_no_page() {
    let color_palette = 54;
    let mut decoder = Decoder::new_embedded();
    let first = decoder.write(&embedded(&[
        page_info(16, 16, 0),
        segment(1, color_palette, &[], &[]),
    ]));
    assert!(matches!(first, Err(Jbig2Error::UnsupportedFeature(_))));
    assert_eq!(decoder.finish(), first);
    assert!(decoder.page().is_none());
}

fn annex_h_globals_and_pages_as_a_pdf_stores_them() -> (Vec<u8>, [Vec<u8>; 3]) {
    let (end_of_page, end_of_file) = (49, 51);
    let mut globals = Vec::new();
    let mut pages = [vec![], vec![], vec![]];
    for (header, bytes) in annex_h_segments() {
        if [end_of_page, end_of_file].contains(&header.type_number()) {
            continue;
        }
        if header.page_association == 0 {
            globals.extend_from_slice(bytes);
        } else {
            pages[header.page_association as usize - 1].extend_from_slice(bytes);
        }
    }
    (globals, pages)
}

#[test]
fn each_page_of_annex_h1_decodes_as_a_pdf_stores_it() {
    let file = decode(ANNEX_H).unwrap();
    let (globals, streams) = annex_h_globals_and_pages_as_a_pdf_stores_them();
    assert_eq!(file.len(), streams.len());
    for (stream, expected) in streams.iter().zip(&file) {
        let pages = decode_embedded_with_globals(stream, &globals).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(
            (pages[0].width, pages[0].height),
            (expected.width, expected.height)
        );
        assert_eq!(page_pixels(&pages[0]), page_pixels(expected));
    }
}

fn page_drawn_with(
    globals: Vec<StoredSegment>,
    stream: &[u8],
) -> (Result<Vec<u8>>, Vec<StoredSegment>) {
    let mut decoder = Decoder::new_embedded();
    decoder.set_global_segments(globals);
    let decoded = decoder.write(stream).and_then(|()| decoder.finish());
    let taken_back = decoder.take_global_segments();
    let pixels = decoded.map(|()| page_pixels(&decoder.page().unwrap()));
    (pixels, taken_back)
}

#[test]
fn global_segments_taken_back_from_each_decoder_decode_every_page_of_annex_h1() {
    let file = decode(ANNEX_H).unwrap();
    let (globals, streams) = annex_h_globals_and_pages_as_a_pdf_stores_them();
    assert!(streams.iter().all(|s| decode_embedded(s).is_err()));
    let mut cached = Decoder::parse_globals(&globals).unwrap();
    for (stream, expected) in streams.iter().zip(&file) {
        let (pixels, taken_back) = page_drawn_with(cached, stream);
        assert_eq!(pixels, Ok(page_pixels(expected)));
        cached = taken_back;
    }
}

#[test]
fn global_segments_taken_back_after_a_failed_decode_still_decode() {
    let page = |referred: &[u8]| {
        embedded(&[&[page_info(8, 8, 0)], &by_a_text_region(referred)[..]].concat())
    };
    let good = page(&[BLACK, THREE_WHITE]);
    let fails_in_write = page(&[BLACK, THREE_WHITE, MISSING]);
    let fails_in_finish = &good[..good.len() - 1];

    let globals = embedded(&two_dictionaries_and_a_tables_segment());
    let mut cached = Decoder::parse_globals(&globals).unwrap();
    for failing in [&fails_in_write[..], fails_in_finish] {
        let (failed, taken_back) = page_drawn_with(cached, failing);
        assert!(
            matches!(failed, Err(Jbig2Error::InvalidData(_))),
            "{failed:?}"
        );
        let (pixels, taken_back) = page_drawn_with(taken_back, &good);
        assert_eq!(pixels, Ok(vec![1; 64]));
        cached = taken_back;
    }
}

#[test]
fn global_segments_loaded_with_set_globals_are_taken_back_too() {
    let (globals, [first_page, second_page, _]) = annex_h_globals_and_pages_as_a_pdf_stores_them();
    let expected = page_pixels(&decode(ANNEX_H).unwrap()[1]);
    let mut decoder = Decoder::new_embedded();
    decoder.set_globals(&globals).unwrap();
    decoder.write(&first_page).unwrap();
    let (pixels, _) = page_drawn_with(decoder.take_global_segments(), &second_page);
    assert_eq!(pixels, Ok(expected));
}

#[test]
fn a_decoder_whose_global_segments_were_taken_has_none() {
    let globals = embedded(&two_dictionaries_and_a_tables_segment());
    for referring in [by_a_text_region, by_a_symbol_dictionary] {
        let mut decoder = Decoder::new_embedded();
        assert!(decoder.take_global_segments().is_empty());
        decoder.set_globals(&globals).unwrap();
        decoder.write(&page_info(8, 8, 0)).unwrap();
        assert_eq!(decoder.take_global_segments().len(), 3);
        assert!(decoder.take_global_segments().is_empty());
        let after = decoder.write(&embedded(&referring(&[BLACK, THREE_WHITE])));
        assert!(
            matches!(after, Err(Jbig2Error::InvalidData(_))),
            "{after:?}"
        );
    }
}

#[test]
fn a_region_of_unknown_length_decodes_as_its_known_length_twin() {
    for (number, mmr) in [
        (ANNEX_H_MMR_REGION, true),
        (ANNEX_H_ARITHMETIC_REGION, false),
    ] {
        let data = &annex_h_region_at_origin(number);
        assert_eq!(data[17] & 1 == 1, mmr);
        let known = decode_embedded(&embedded(&on_54_by_44_page(of_known_length(data)))).unwrap();
        assert_eq!(known.len(), 1);
        let expected = page_pixels(&known[0]);
        assert!(expected.contains(&1));

        let segments = on_54_by_44_page(of_unknown_length(data, 44));
        let stream = embedded(&segments);
        let whole = decode_embedded(&stream).unwrap();
        let byte_by_byte = decoded_one_byte_per_write(&stream, Decoder::new_embedded());
        let mut with_end_of_file = segments.to_vec();
        with_end_of_file.push(end_of_file(3));
        let random_access =
            decoded_one_byte_per_write(&file_of(0x00, 1, &with_end_of_file), Decoder::new());

        assert_eq!(whole.len(), 1, "region {number}");
        for page in [&whole[0], &byte_by_byte, &random_access] {
            assert_eq!((page.width, page.height), (54, 44), "region {number}");
            assert_eq!(page_pixels(page), expected, "region {number}");
        }
    }
}

#[test]
fn a_region_of_unknown_length_holds_the_rows_its_row_count_gives() {
    let row_count = 20;
    for number in [ANNEX_H_MMR_REGION, ANNEX_H_ARITHMETIC_REGION] {
        let data = &annex_h_region_at_origin(number);
        let all_rows =
            decode_embedded(&embedded(&on_54_by_44_page(of_known_length(data)))).unwrap();
        let all_rows = page_pixels(&all_rows[0]);
        let first_rows = if number == ANNEX_H_MMR_REGION {
            ended_by_eofb(
                &annex_h_region_as_published_at_origin(number),
                ANNEX_H_MMR_BITS_OF_THE_FIRST_20_ROWS,
            )
        } else {
            data.to_vec()
        };
        let stream = embedded(&on_54_by_44_page(of_unknown_length(&first_rows, row_count)));
        let pages = decode_embedded(&stream).unwrap();
        let byte_by_byte = decoded_one_byte_per_write(&stream, Decoder::new_embedded());

        let split = 54 * row_count as usize;
        assert!(all_rows[split..].contains(&1), "region {number}");
        for page in [&pages[0], &byte_by_byte] {
            let pixels = page_pixels(page);
            assert_eq!(pixels[..split], all_rows[..split], "region {number}");
            assert!(!pixels[split..].contains(&1), "region {number}");
        }
    }
}

#[test]
fn a_row_count_above_the_region_height_is_invalid_data() {
    for number in [ANNEX_H_MMR_REGION, ANNEX_H_ARITHMETIC_REGION] {
        let data = &annex_h_region_at_origin(number);
        assert!(
            is_invalid_data(&on_54_by_44_page(of_unknown_length(data, 45))),
            "region {number}"
        );
    }
}

#[test]
fn an_end_sequence_in_the_adaptive_template_bytes_does_not_end_the_data() {
    let mut data = annex_h_region_at_origin(ANNEX_H_ARITHMETIC_REGION);
    let gbatx1_at = 18;
    data[gbatx1_at..gbatx1_at + 2].copy_from_slice(&[0xFF, 0xAC]);
    let known = decode_embedded(&embedded(&on_54_by_44_page(of_known_length(&data)))).unwrap();
    let unknown = decode_embedded(&embedded(&on_54_by_44_page(of_unknown_length(&data, 44))));
    assert_eq!(
        unknown.map(|pages| page_pixels(&pages[0])),
        Ok(page_pixels(&known[0]))
    );
}

#[test]
fn an_unknown_data_length_on_another_segment_type_is_invalid_data() {
    let immediate_lossless_generic_region = 39;
    for (seg_type, data) in [
        (
            immediate_lossless_generic_region,
            ended_by_row_count(&annex_h_region_at_origin(ANNEX_H_ARITHMETIC_REGION), 44),
        ),
        (49, vec![]),
        (0, vec![0; 18]),
    ] {
        let mut segment = make_segment_header(1, seg_type, &[], 1, UNKNOWN_DATA_LENGTH);
        segment.extend_from_slice(&data);
        assert!(
            is_invalid_data(&[page_info(54, 44, 0), segment, end_of_page(2)]),
            "type {seg_type}"
        );
    }
    let mut page_information = page_info(54, 44, 0);
    page_information[7..11].copy_from_slice(&UNKNOWN_DATA_LENGTH.to_be_bytes());
    assert!(is_invalid_data(&[page_information, end_of_page(1)]));
}

#[test]
fn regions_of_unknown_length_one_after_another_each_end_at_their_own_end_sequence() {
    let longer_first = [ANNEX_H_MMR_REGION, ANNEX_H_ARITHMETIC_REGION];
    let regions = longer_first.map(annex_h_region_at_origin);
    assert!(regions[0].len() > regions[1].len());
    let known = decode_embedded(&embedded(&[
        page_info(54, 44, 0),
        of_known_length(&regions[0]),
        of_known_length(&regions[1]),
        end_of_page(3),
    ]))
    .unwrap();
    let stream = embedded(&[
        page_info(54, 44, 0),
        of_unknown_length(&regions[0], 44),
        of_unknown_length(&regions[1], 44),
        end_of_page(3),
    ]);
    let whole = decode_embedded(&stream).unwrap();
    let byte_by_byte = decoded_one_byte_per_write(&stream, Decoder::new_embedded());
    for page in [&whole[0], &byte_by_byte] {
        assert_eq!(page_pixels(page), page_pixels(&known[0]));
    }
}

#[test]
fn arithmetic_data_of_only_its_end_marker_decodes_as_its_known_length_twin() {
    let template_0 = 0x00;
    let mut data = region_info(9, 2, 0, 0);
    data.push(template_0);
    data.extend_from_slice(&[3, 0xFF, 0xFD, 0xFF, 2, 0xFE, 0xFE, 0xFE]);
    data.extend_from_slice(&[0xFF, 0xAC]);
    let on_page =
        |region| decode_embedded(&embedded(&[page_info(9, 2, 0), region, end_of_page(2)]));
    let known = on_page(of_known_length(&data)).unwrap();
    assert!(page_pixels(&known[0]).contains(&1));
    assert_eq!(
        on_page(of_unknown_length(&data, 2)).map(|pages| page_pixels(&pages[0])),
        Ok(page_pixels(&known[0]))
    );
    assert_eq!(
        on_page(of_unknown_length(&data, 0)).map(|pages| page_pixels(&pages[0])),
        Ok(vec![0; 18])
    );
}

#[test]
fn an_mmr_region_of_unknown_length_without_an_eofb_is_invalid_data() {
    let (horizontal, white_0, black_9) = ("001", "00110101", "000100");
    let mmr = 0x01;
    let mut row_of_black = region_info(9, 1, 0, 0);
    row_of_black.push(mmr);
    let row_of_black_with_eofb = [
        row_of_black.clone(),
        pack(&[horizontal, white_0, black_9, EOFB]),
    ]
    .concat();
    row_of_black.extend_from_slice(&pack(&[horizontal, white_0, black_9]));
    let on_page =
        |region| decode_embedded(&embedded(&[page_info(9, 1, 0), region, end_of_page(2)]));

    assert_eq!(
        on_page(of_unknown_length(&row_of_black_with_eofb, 1)).map(|pages| page_pixels(&pages[0])),
        Ok(vec![1; 9])
    );
    let mut one_row_of_two = region_info(9, 2, 0, 0);
    one_row_of_two.push(mmr);
    one_row_of_two.extend_from_slice(&pack(&[horizontal, white_0, black_9, EOFB]));
    assert_eq!(
        decode_embedded(&embedded(&[
            page_info(9, 2, 0),
            of_unknown_length(&one_row_of_two, 2),
            end_of_page(2),
        ]))
        .map(|pages| page_pixels(&pages[0])),
        Ok([[1; 9], [0; 9]].concat())
    );
    assert_eq!(row_of_black.last(), Some(&0x00));
    assert!(matches!(
        on_page(of_unknown_length(&row_of_black, 1)),
        Err(Jbig2Error::InvalidData(_))
    ));
    let annex_h_without_eofb = annex_h_region_as_published_at_origin(ANNEX_H_MMR_REGION);
    assert_ne!(annex_h_without_eofb.last(), Some(&0x00));
    assert!(is_invalid_data(&on_54_by_44_page(of_unknown_length(
        &annex_h_without_eofb,
        44
    ))));
}

const PAGE_INFO: u8 = 0;
const BLACK: u8 = 1;
const THREE_WHITE: u8 = 2;
const TABLES: u8 = 3;
const REFERRING: u8 = 4;
const MISSING: u8 = 99;

fn two_dictionaries_and_a_tables_segment() -> Vec<Vec<u8>> {
    let white = || Jbig2Image::new(8, 8);
    vec![
        dictionary_of(&[black(8, 8)]),
        numbered(
            dictionary_of(&[white(), white(), white()]),
            THREE_WHITE.into(),
        ),
        segment(TABLES.into(), 53, &[], &[0; 9]),
    ]
}

fn first_symbol_drawn(number: u8, id_bits: u32, referred: &[u8]) -> Vec<u8> {
    let coded = instances(1, (id_bits, 0), 0, 0);
    let data = text_data(8, 8, TOP_LEFT, 1, &coded);
    segment(number.into(), 6, referred, &data)
}

fn by_a_text_region(referred: &[u8]) -> Vec<Vec<u8>> {
    vec![first_symbol_drawn(REFERRING, 2, referred)]
}

fn by_a_symbol_dictionary(referred: &[u8]) -> Vec<Vec<u8>> {
    let mut coder = Coder::new(0);
    for run in [0, 1, 3] {
        coder.int("IAEX", Some(run));
    }
    let data = segment_data(0, &TEMPLATE_0_AT, 1, 0, &coder.finish());
    vec![
        segment(REFERRING.into(), 0, referred, &data),
        first_symbol_drawn(REFERRING + 1, 0, &[REFERRING]),
    ]
}

fn black_pixels(globals: &[Vec<u8>], segments: &[Vec<u8>]) -> Result<usize> {
    let stream = [&[page_info(8, 8, 0)], segments].concat();
    let pages = decode_embedded_with_globals(&embedded(&stream), &embedded(globals))?;
    Ok(page_pixels(&pages[0]).iter().filter(|&&p| p == 1).count())
}

fn assert_refers_only_to_dictionaries_and_tables(
    referring: fn(&[u8]) -> Vec<Vec<u8>>,
    refused: &[&[u8]],
) {
    let before = two_dictionaries_and_a_tables_segment();
    for referred in [
        &[BLACK, THREE_WHITE][..],
        &[TABLES, BLACK, THREE_WHITE],
        &[BLACK, TABLES, THREE_WHITE],
    ] {
        let in_the_stream = [&before[..], &referring(referred)].concat();
        assert_eq!(black_pixels(&[], &in_the_stream), Ok(64), "{referred:?}");
        assert_eq!(
            black_pixels(&before, &referring(referred)),
            Ok(64),
            "{referred:?} in the globals"
        );
    }
    for &referred in refused {
        let result = black_pixels(&[], &[&before[..], &referring(referred)].concat());
        assert!(
            matches!(result, Err(Jbig2Error::InvalidData(_))),
            "{referred:?}: {result:?}"
        );
    }
}

#[test]
fn a_text_region_refers_only_to_symbol_dictionaries_and_tables() {
    assert_refers_only_to_dictionaries_and_tables(
        by_a_text_region,
        &[
            &[MISSING, THREE_WHITE],
            &[PAGE_INFO, THREE_WHITE],
            &[REFERRING, THREE_WHITE],
            &[BLACK, THREE_WHITE, MISSING],
        ],
    );
}

#[test]
fn a_symbol_dictionary_refers_only_to_symbol_dictionaries_and_tables() {
    assert_refers_only_to_dictionaries_and_tables(
        by_a_symbol_dictionary,
        &[
            &[MISSING, BLACK, THREE_WHITE],
            &[PAGE_INFO, BLACK, THREE_WHITE],
            &[REFERRING, BLACK, THREE_WHITE],
            &[BLACK, THREE_WHITE, MISSING],
        ],
    );
}
