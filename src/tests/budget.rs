use core::mem::size_of;

use crate::budget::Budget;
use crate::decoder::{Decoder, PANIC_ON_DISPATCH};
use crate::error::Jbig2Error;
use crate::halftone::PatternDict;
use crate::header::MAGIC;
use crate::image::Jbig2Image;
use crate::symbol_dict::SymbolDict;
use crate::tests::segment::make_segment_header;
use crate::tests::symbol_dict::{segment_data, template_0, Coder, TEMPLATE_0_AT};
use crate::{
    decode, decode_embedded, decode_embedded_with_globals, decode_embedded_with_globals_and_limit,
    decode_embedded_with_limit, decode_with_limit, Page,
};

const MIB: usize = 1 << 20;
pub(super) const UNKNOWN_HEIGHT: u32 = 0xFFFF_FFFF;

pub(super) fn segment(number: u32, seg_type: u8, referred: &[u8], data: &[u8]) -> Vec<u8> {
    let mut buf = make_segment_header(number, seg_type, referred, 1, data.len() as u32);
    buf.extend_from_slice(data);
    buf
}

pub(super) fn page_info(width: u32, height: u32, striping: u16) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&width.to_be_bytes());
    data.extend_from_slice(&height.to_be_bytes());
    data.extend_from_slice(&[0; 8]);
    data.push(0);
    data.extend_from_slice(&striping.to_be_bytes());
    segment(0, 48, &[], &data)
}

pub(super) fn region_info(width: u32, height: u32, x: u32, y: u32) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&width.to_be_bytes());
    data.extend_from_slice(&height.to_be_bytes());
    data.extend_from_slice(&x.to_be_bytes());
    data.extend_from_slice(&y.to_be_bytes());
    data.push(0);
    data
}

pub(super) fn generic_region(number: u32, width: u32, height: u32, x: u32, y: u32) -> Vec<u8> {
    let mut data = region_info(width, height, x, y);
    let arithmetic_template_0 = 0x00;
    data.push(arithmetic_template_0);
    data.extend_from_slice(&[3, 0xFF, 0xFD, 0xFF, 2, 0xFE, 0xFE, 0xFE]);
    data.extend_from_slice(&[0x00, 0x00]);
    segment(number, 38, &[], &data)
}

fn text_region(number: u32, width: u32, height: u32) -> Vec<u8> {
    text_region_at(number, width, height, 0)
}

pub(super) fn text_region_at(number: u32, width: u32, height: u32, y: u32) -> Vec<u8> {
    segment(number, 6, &[], &text_region_data(width, height, y))
}

fn text_region_data(width: u32, height: u32, y: u32) -> Vec<u8> {
    let mut data = region_info(width, height, 0, y);
    let arithmetic_no_refinement = 0u16;
    let instances = 0u32;
    data.extend_from_slice(&arithmetic_no_refinement.to_be_bytes());
    data.extend_from_slice(&instances.to_be_bytes());
    let mut coder = Coder::new(0);
    coder.int("IADT", Some(0));
    data.extend_from_slice(&coder.finish());
    data
}

fn symbol_dictionary_header(n_new: u32, n_exported: u32) -> Vec<u8> {
    let arithmetic_template_0 = 0u16;
    segment_data(
        arithmetic_template_0,
        &TEMPLATE_0_AT,
        n_exported,
        n_new,
        &[],
    )
}

pub(super) fn symbol_dictionary(number: u32, n_new: u32) -> Vec<u8> {
    let mut data = symbol_dictionary_header(n_new, n_new);
    if n_new > 0 {
        let mut coder = Coder::new(0);
        let params = template_0();
        let white = Jbig2Image::new(1, 1);
        coder.int("IADH", Some(1));
        for dw in core::iter::once(1)
            .chain(core::iter::repeat(0))
            .take(n_new as usize)
        {
            coder.int("IADW", Some(dw)).generic(&params, &white);
        }
        coder.int("IADW", None);
        coder.int("IAEX", Some(0)).int("IAEX", Some(n_new as i32));
        data.extend_from_slice(&coder.finish());
    }
    segment(number, 0, &[], &data)
}

fn dictionary_bytes(n: usize) -> usize {
    2 * slot_bytes(n) + n
}

pub(super) fn end_of_stripe(number: u32, end_row: u32) -> Vec<u8> {
    segment(number, 50, &[], &end_row.to_be_bytes())
}

pub(super) fn end_of_page(number: u32) -> Vec<u8> {
    segment(number, 49, &[], &[])
}

pub(super) fn embedded(segments: &[Vec<u8>]) -> Vec<u8> {
    segments.concat()
}

pub(super) fn is_invalid_data(segments: &[Vec<u8>]) -> bool {
    matches!(
        decode_embedded(&embedded(segments)),
        Err(Jbig2Error::InvalidData(_))
    )
}

fn file(segments: &[Vec<u8>]) -> Vec<u8> {
    let mut buf = MAGIC.to_vec();
    buf.push(0x01);
    buf.extend_from_slice(&1u32.to_be_bytes());
    buf.extend_from_slice(&segments.concat());
    buf
}

pub(super) fn charged(decode: impl FnOnce(&mut Budget)) -> usize {
    let mut budget = Budget::new(MIB);
    decode(&mut budget);
    MIB - budget.remaining().unwrap()
}

fn slot_bytes(n: usize) -> usize {
    n * size_of::<Option<Jbig2Image>>()
}

pub(super) fn lists_of(segments: u8, pages: u8) -> usize {
    let no_pixels = &page_info(0, 0, 0)[11..];
    let profile = 52;
    let mut decoder = Decoder::new_embedded_with_limit(MIB);
    for number in 0..segments {
        let (seg_type, page, data) = if number < pages {
            (48, number + 1, no_pixels)
        } else {
            (profile, 1, &[][..])
        };
        let mut segment =
            make_segment_header(number.into(), seg_type, &[], page, data.len() as u32);
        segment.extend_from_slice(data);
        decoder.write(&segment).unwrap();
    }
    decoder.finish().unwrap();
    MIB - decoder.budget.remaining().unwrap()
}

pub(super) fn lists_and_the_page_given(segments: u8) -> usize {
    lists_of(segments, 1) + size_of::<Page>()
}

pub(super) fn references_to_dictionaries(n: usize) -> usize {
    n * (size_of::<u32>() + size_of::<(u64, &SymbolDict)>())
}

#[test]
fn widest_image_stride_does_not_overflow() {
    let img = Jbig2Image::try_new(u32::MAX, 0, &mut Budget::unlimited()).unwrap();
    assert_eq!(img.stride, 0x2000_0000);
    assert!(img.data.is_empty());
}

#[test]
fn image_size_overflowing_u32_is_invalid_data() {
    let result = Jbig2Image::try_new(u32::MAX, 8, &mut Budget::unlimited());
    assert!(
        matches!(result, Err(Jbig2Error::InvalidData(_))),
        "{:?}",
        result.map(|i| i.data.len())
    );
}

#[test]
fn image_charges_exactly_its_bytes() {
    let mut budget = Budget::new(8);
    let img = Jbig2Image::try_new(9, 4, &mut budget).unwrap();
    assert_eq!(img.data.len(), 8);
    assert_eq!(budget.remaining(), Some(0));

    let mut short = Budget::new(7);
    assert_eq!(
        Jbig2Image::try_new(9, 4, &mut short).map(|_| ()),
        Err(Jbig2Error::LimitExceeded)
    );
    assert_eq!(short.remaining(), Some(7));
}

#[test]
fn resize_overflowing_u32_is_invalid_data() {
    let mut img = Jbig2Image::new(u32::MAX, 1);
    let result = img.try_resize(u32::MAX, 8, false, &mut Budget::unlimited());
    assert!(matches!(result, Err(Jbig2Error::InvalidData(_))));
    assert_eq!(img.height, 1);
}

#[test]
fn resize_growth_charges_only_the_new_rows() {
    let mut img = Jbig2Image::new(8, 4);
    let mut budget = Budget::new(100);
    img.try_resize(8, 5, false, &mut budget).unwrap();
    assert_eq!(img.data.len(), 5);
    assert_eq!(budget.remaining(), Some(99));
}

#[test]
fn resize_growth_fails_when_the_new_rows_do_not_fit() {
    let mut img = Jbig2Image::new(8, 4);
    let mut budget = Budget::new(1);
    img.try_resize(8, 5, true, &mut budget).unwrap();
    assert_eq!(img.data, [0, 0, 0, 0, 0xFF]);
    assert_eq!(budget.remaining(), Some(0));

    let mut empty = Budget::new(0);
    assert_eq!(
        img.try_resize(8, 6, false, &mut empty),
        Err(Jbig2Error::LimitExceeded)
    );
    assert_eq!(img.height, 5);
    assert_eq!(img.data.len(), 5);
}

#[test]
fn resize_growth_row_by_row_reallocates_rarely_under_an_exact_limit() {
    let rows = 1000;
    let mut img = Jbig2Image::new(8, 1);
    let mut budget = Budget::new(rows as usize - 1);
    let mut capacity_changes = 0;
    for height in 2..=rows {
        let before = img.data.capacity();
        img.try_resize(8, height, false, &mut budget).unwrap();
        if img.data.capacity() != before {
            capacity_changes += 1;
        }
    }
    assert_eq!(img.data.len(), rows as usize);
    assert_eq!(budget.remaining(), Some(0));
    assert!(capacity_changes <= 20, "{} reallocations", capacity_changes);
}

#[test]
fn resize_to_another_stride_charges_the_new_buffer() {
    let mut img = Jbig2Image::new(8, 4);
    let mut budget = Budget::new(8);
    img.try_resize(16, 4, false, &mut budget).unwrap();
    assert_eq!(budget.remaining(), Some(0));
    assert_eq!(
        img.try_resize(24, 4, false, &mut budget),
        Err(Jbig2Error::LimitExceeded)
    );
    assert_eq!(img.stride, 2);
}

#[test]
fn symbol_dict_charges_its_slots() {
    let mut budget = Budget::new(slot_bytes(3));
    let dict = SymbolDict::try_new(3, &mut budget).unwrap();
    assert_eq!(dict.n_symbols(), 3);
    assert_eq!(budget.remaining(), Some(0));
    assert_eq!(
        SymbolDict::try_new(1, &mut budget).map(|_| ()),
        Err(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn a_full_list_charges_its_whole_new_room_and_one_with_room_nothing() {
    let mut budget = Budget::new(1000);
    let mut list: Vec<u32> = Vec::new();
    let left: Vec<_> = (0..9)
        .map(|item| {
            budget.make_room(&mut list).unwrap();
            list.push(item);
            budget.remaining().unwrap()
        })
        .collect();
    assert_eq!(left, [984, 984, 984, 984, 952, 952, 952, 952, 888]);
    assert_eq!(list.capacity(), 16);

    let mut short = Budget::new(15);
    let mut list: Vec<u32> = Vec::new();
    assert_eq!(short.make_room(&mut list), Err(Jbig2Error::LimitExceeded));
    assert_eq!((list.capacity(), short.remaining()), (0, Some(15)));
}

#[test]
fn huge_pattern_exceeds_the_limit() {
    let collective = Jbig2Image::new(8, 8);
    let result =
        PatternDict::try_from_collective(&collective, 4096, 4096, 1, &mut Budget::new(MIB));
    assert_eq!(result.map(|_| ()), Err(Jbig2Error::LimitExceeded));
}

#[test]
fn many_patterns_exceed_the_limit_together() {
    let collective = Jbig2Image::new(8, 8);
    let n = 1000;
    let slots = n * size_of::<Jbig2Image>();
    let per_pattern = 8 * Jbig2Image::new(8, 8).stride as usize;

    let mut enough = Budget::new(slots + n * per_pattern);
    let pdict = PatternDict::try_from_collective(&collective, 8, 8, n as u32, &mut enough).unwrap();
    assert_eq!(pdict.patterns.len(), n);
    assert_eq!(enough.remaining(), Some(0));

    let mut short = Budget::new(slots + n * per_pattern - 1);
    let result = PatternDict::try_from_collective(&collective, 8, 8, n as u32, &mut short);
    assert_eq!(result.map(|_| ()), Err(Jbig2Error::LimitExceeded));
}

#[test]
fn pattern_columns_overflowing_u32_are_invalid_data() {
    let collective = Jbig2Image::new(8, 8);
    let result = PatternDict::try_from_collective(
        &collective,
        0x1_0000,
        0,
        0x1_0000,
        &mut Budget::unlimited(),
    );
    assert!(matches!(result, Err(Jbig2Error::InvalidData(_))));
}

#[test]
fn huge_page_exceeds_the_limit() {
    let stream = [page_info(0x1_0000, 0x1_0000, 0), end_of_page(1)];
    assert_eq!(
        decode_embedded_with_limit(&embedded(&stream), MIB).err(),
        Some(Jbig2Error::LimitExceeded)
    );
    assert_eq!(
        decode_with_limit(&file(&stream), MIB).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn huge_generic_region_exceeds_the_limit() {
    let stream = embedded(&[
        page_info(16, 16, 0),
        generic_region(1, 1024, 1024, 0, 0),
        end_of_page(2),
    ]);
    assert_eq!(
        decode_embedded_with_limit(&stream, 64 * 1024).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn huge_text_region_exceeds_the_limit() {
    let stream = embedded(&[
        page_info(16, 16, 0),
        text_region(1, 0x1_0000, 0x1_0000),
        end_of_page(2),
    ]);
    assert_eq!(
        decode_embedded_with_limit(&stream, MIB).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn huge_symbol_count_exceeds_the_limit() {
    let stream = embedded(&[
        segment(0, 0, &[], &symbol_dictionary_header(1_000_000, 0)),
        page_info(16, 16, 0),
        end_of_page(2),
    ]);
    assert_eq!(
        decode_embedded_with_limit(&stream, MIB).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn striped_page_growth_counts_against_the_limit() {
    let stripe_of_4_rows = 0x8004;
    let stream = embedded(&[
        page_info(8, UNKNOWN_HEIGHT, stripe_of_4_rows),
        text_region_at(1, 8, 1, 4),
        end_of_stripe(2, 4),
        end_of_page(3),
    ]);
    let region_bytes = 1;
    let iaid_bytes = 1;
    let growth_bytes = 5;
    let exact = lists_and_the_page_given(4) + region_bytes + iaid_bytes + growth_bytes;
    let pages = decode_embedded_with_limit(&stream, exact).unwrap();
    assert_eq!(pages[0].height, 5);
    assert_eq!(
        decode_embedded_with_limit(&stream, exact - 1).err(),
        Some(Jbig2Error::LimitExceeded)
    );

    let largest_stripe = 0xFFFF;
    let far = embedded(&[
        page_info(0x1_0000, UNKNOWN_HEIGHT, largest_stripe),
        text_region_at(1, 8, 1, 0x7FFF),
        end_of_stripe(2, 0x7FFF),
        end_of_page(3),
    ]);
    assert_eq!(
        decode_embedded_with_limit(&far, MIB).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn globals_and_stream_share_one_limit() {
    let globals = embedded(&[symbol_dictionary(0, 1000)]);
    let stream = embedded(&[page_info(64, 64, 0), end_of_page(2)]);
    let page_bytes = 8 * 64;
    let globals_bytes = lists_of(1, 0) + dictionary_bytes(1000);
    let both = globals_bytes + lists_and_the_page_given(2) + page_bytes;

    assert!(decode_embedded_with_globals_and_limit(&stream, &globals, both).is_ok());
    assert_eq!(
        decode_embedded_with_globals_and_limit(&stream, &globals, both - 1).err(),
        Some(Jbig2Error::LimitExceeded)
    );
    assert_eq!(
        decode_embedded_with_globals_and_limit(&stream, &globals, globals_bytes - 1).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn annex_h_decodes_the_same_under_a_sufficient_limit() {
    let data = include_bytes!("../../tests/fixtures/annex-h.jbig2");
    let unlimited = decode(data).unwrap();
    let limited = decode_with_limit(data, 64 * MIB).unwrap();
    assert_eq!(unlimited.len(), limited.len());
    for (a, b) in unlimited.iter().zip(&limited) {
        assert_eq!((a.width, a.height, &a.data), (b.width, b.height, &b.data));
    }
    assert_eq!(
        decode_with_limit(data, 0).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn page_size_overflow_is_an_error_without_a_limit() {
    let stream = [page_info(u32::MAX, 8, 0), end_of_page(1)];
    assert!(matches!(
        decode_embedded(&embedded(&stream)),
        Err(Jbig2Error::InvalidData(_))
    ));
    assert!(matches!(
        decode(&file(&stream)),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[test]
fn region_size_overflow_is_an_error_without_a_limit() {
    let generic = embedded(&[
        page_info(16, 16, 0),
        generic_region(1, u32::MAX, 8, 0, 0),
        end_of_page(2),
    ]);
    assert!(matches!(
        decode_embedded(&generic),
        Err(Jbig2Error::InvalidData(_))
    ));

    let text = embedded(&[
        page_info(16, 16, 0),
        text_region(1, u32::MAX, 8),
        end_of_page(2),
    ]);
    assert!(matches!(
        decode_embedded_with_globals(&text, &[]),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[test]
fn striped_growth_leaves_the_rest_of_the_limit_to_later_regions() {
    let stream = embedded(&[
        page_info(8, UNKNOWN_HEIGHT, 0x8004),
        text_region_at(1, 8, 1, 4),
        text_region_at(2, 8, 3, 0),
        end_of_stripe(3, 4),
        end_of_page(4),
    ]);
    let growth_bytes = 5;
    let region_bytes = 1 + 3;
    let iaid_bytes = 1 + 1;
    let exact = lists_and_the_page_given(5) + growth_bytes + region_bytes + iaid_bytes;
    assert!(decode_embedded_with_limit(&stream, exact).is_ok());
    assert_eq!(
        decode_embedded_with_limit(&stream, exact - 1).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

pub(super) fn referring_segment(
    number: u32,
    seg_type: u8,
    refers_to: u8,
    times: u32,
    data: &[u8],
) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&number.to_be_bytes());
    buf.push(seg_type);
    buf.extend_from_slice(&(0xE000_0000 | times).to_be_bytes());
    buf.extend(core::iter::repeat(0u8).take((times as usize + 1).div_ceil(8)));
    buf.extend(core::iter::repeat(refers_to).take(times as usize));
    buf.push(1);
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(data);
    buf
}

#[test]
fn symbol_count_summed_over_text_region_references_overflowing_u32_is_invalid_data() {
    let text = text_region_data(16, 16, 0);
    let stream = embedded(&[
        symbol_dictionary(0, 1 << 16),
        page_info(16, 16, 0),
        referring_segment(2, 6, 0, 1 << 16, &text),
        end_of_page(3),
    ]);
    assert!(matches!(
        decode_embedded(&stream),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[test]
fn symbol_count_summed_over_dictionary_references_overflowing_u32_is_invalid_data() {
    let mut dict = Vec::new();
    dict.extend_from_slice(&0u16.to_be_bytes());
    dict.extend_from_slice(&[0u8; 8]);
    dict.extend_from_slice(&0u32.to_be_bytes());
    dict.extend_from_slice(&0u32.to_be_bytes());
    let stream = embedded(&[
        symbol_dictionary(0, 1 << 16),
        referring_segment(1, 0, 0, 1 << 16, &dict),
    ]);
    assert!(matches!(
        decode_embedded(&stream),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[test]
fn iaid_context_of_a_text_region_counts_against_the_limit() {
    let text = text_region_data(16, 16, 0);
    let stream = embedded(&[
        symbol_dictionary(0, 16),
        page_info(16, 16, 0),
        referring_segment(2, 6, 0, 64, &text),
        end_of_page(3),
    ]);
    let page_bytes = 2 * 16;
    let region_bytes = 2 * 16;
    let iaid_bytes = 1024;
    let exact = lists_and_the_page_given(4)
        + references_to_dictionaries(64)
        + dictionary_bytes(16)
        + page_bytes
        + region_bytes
        + iaid_bytes;
    assert!(decode_embedded_with_limit(&stream, exact).is_ok());
    assert_eq!(
        decode_embedded_with_limit(&stream, exact - 1).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn streaming_decoder_with_a_limit_rejects_a_huge_page() {
    let stream = embedded(&[page_info(0x1_0000, 0x1_0000, 0), end_of_page(1)]);
    let mut decoder = Decoder::new_embedded_with_limit(MIB);
    assert_eq!(decoder.write(&stream), Err(Jbig2Error::LimitExceeded));
    assert!(decoder.page().is_none());

    let mut fits = Decoder::new_embedded_with_limit(MIB);
    fits.write(&embedded(&[page_info(64, 64, 0), end_of_page(1)]))
        .unwrap();
    assert!(fits.page().is_some());

    let mut file_decoder = Decoder::new_with_limit(MIB);
    assert_eq!(
        file_decoder.write(&file(&[page_info(0x1_0000, 0x1_0000, 0), end_of_page(1)])),
        Err(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn parsing_globals_with_a_limit_rejects_a_dictionary_over_it() {
    let globals = embedded(&[symbol_dictionary(0, 1000)]);
    let exact = lists_of(1, 0) + dictionary_bytes(1000);
    let cached = Decoder::parse_globals_with_limit(&globals, exact).unwrap();
    assert_eq!(cached.len(), 1);
    assert_eq!(
        Decoder::parse_globals_with_limit(&globals, exact - 1).err(),
        Some(Jbig2Error::LimitExceeded)
    );
}

#[test]
fn failed_globals_leave_the_streaming_decoder_limited() {
    let color_palette = 54;
    let globals = embedded(&[segment(0, color_palette, &[], &[])]);
    let mut decoder = Decoder::new_embedded_with_limit(MIB);
    assert!(matches!(
        decoder.set_globals(&globals),
        Err(Jbig2Error::UnsupportedFeature(_))
    ));
    let huge = embedded(&[page_info(0x1_0000, 0x1_0000, 0), end_of_page(1)]);
    assert_eq!(decoder.write(&huge), Err(Jbig2Error::LimitExceeded));
}

#[cfg(target_pointer_width = "32")]
#[test]
fn symbol_slots_past_isize_max_are_invalid_data() {
    let stream = embedded(&[
        segment(0, 0, &[], &symbol_dictionary_header(100_000_000, 0)),
        page_info(16, 16, 0),
        end_of_page(2),
    ]);
    assert!(matches!(
        decode_embedded(&stream),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[cfg(target_pointer_width = "32")]
#[test]
fn pattern_slots_past_isize_max_are_invalid_data() {
    let collective = Jbig2Image::new(8, 8);
    let result =
        PatternDict::try_from_collective(&collective, 1, 0, 100_000_000, &mut Budget::unlimited());
    assert!(matches!(result, Err(Jbig2Error::InvalidData(_))));
}

#[test]
fn panicking_globals_leave_the_streaming_decoder_limited() {
    let globals = embedded(&[page_info(16, 16, 0)]);
    let mut decoder = Decoder::new_embedded_with_limit(MIB);
    PANIC_ON_DISPATCH.with(|armed| armed.set(true));
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = decoder.set_globals(&globals);
    }))
    .is_err();
    PANIC_ON_DISPATCH.with(|armed| armed.set(false));
    assert!(panicked);
    let huge = embedded(&[page_info(0x1_0000, 0x1_0000, 0), end_of_page(1)]);
    assert_eq!(decoder.write(&huge), Err(Jbig2Error::LimitExceeded));
}
