use super::budget::{
    embedded, end_of_page, page_info, referring_segment, region_info, segment, symbol_dictionary,
    text_region_at,
};
use super::generic::Rng;
use super::halftone::{grid, halftone_region, Grid};
use super::image::black;
use super::refinement::{encode_decisions, params_with_grat};
use super::symbol_dict::{
    segment_data, template_0, Coder, REFINEMENT_AGGREGATE, TEMPLATE_0_AT, TEMPLATE_0_AT_AND_SDRAT,
};
use super::text::{dictionary_of, REFINE};
use super::{generic, refinement};
use crate::arith::{ArithCx, ArithState};
use crate::decoder::Decoder;
use crate::error::{Jbig2Error, Result};
use crate::generic::{decode_generic_region, stats_size};
use crate::halftone::{decode_halftone_region, HalftoneRegionParams, PatternDict};
use crate::image::Jbig2Image;
use crate::refinement::{decode_refinement_region, refinement_stats_size, RefinementRegionParams};
use crate::symbol_dict::SymbolDict;
use crate::text::{decode_text_region, TextRegionParams};
use crate::work::steps_of;
use crate::{decode_embedded, decode_embedded_with_globals};

const LIMIT: usize = 16 << 20;
const MANY: u32 = 1 << 20;
pub(super) const TOP_LEFT: u16 = 1 << 4;

const STEPS_PER_BYTE: u64 = 16;

struct Decoded {
    result: Result<()>,
    steps: u64,
}

fn decode(stream: &[u8]) -> Decoded {
    let mut decoder = Decoder::new_embedded_with_limit(LIMIT);
    let (result, steps) = steps_of(|| decoder.write(stream).and_then(|()| decoder.finish()));
    Decoded { result, steps }
}

fn assert_bounded(what: &str, segments: &[Vec<u8>]) {
    let stream = embedded(segments);
    let decoded = decode(&stream);
    assert_eq!(decoded.result, Ok(()), "{what}");
    assert_steps(what, decoded.steps, stream.len() as u64);
}

fn assert_steps(what: &str, steps: u64, bytes: u64) {
    assert!(
        steps <= STEPS_PER_BYTE * bytes,
        "{what}: {steps} steps for {bytes} bytes read"
    );
}

pub(super) fn white_symbol(width: u32, height: u32) -> Vec<u8> {
    dictionary_of(&[Jbig2Image::new(width, height)])
}

pub(super) fn text_data(
    width: u32,
    height: u32,
    flags: u16,
    instances: u32,
    coded: &[u8],
) -> Vec<u8> {
    let mut data = region_info(width, height, 0, 0);
    data.extend_from_slice(&flags.to_be_bytes());
    if flags & REFINE != 0 {
        let nominal_at = [0xFF; 4];
        data.extend_from_slice(&nominal_at);
    }
    data.extend_from_slice(&instances.to_be_bytes());
    data.extend_from_slice(coded);
    data
}

fn generic_region(flags: u8, width: u32, height: u32, at: [i8; 8]) -> Vec<u8> {
    let mut data = region_info(width, height, 0, 0);
    data.push(flags);
    data.extend(at.map(|a| a as u8));
    data.extend_from_slice(&[0, 0]);
    segment(1, 38, &[], &data)
}

#[test]
fn a_symbol_of_no_width_costs_nothing_per_row() {
    let mut coder = Coder::new(0);
    coder.int("IADH", Some(MANY as i32)).int("IADW", Some(0));
    coder.int("IADW", None);
    coder.int("IAEX", Some(0)).int("IAEX", Some(1));
    let data = segment_data(0, &TEMPLATE_0_AT, 1, 1, &coder.finish());
    assert_bounded("symbol", &[page_info(8, 8, 0), segment(1, 0, &[], &data)]);
}

#[test]
fn a_generic_region_of_no_width_costs_nothing_per_row() {
    for (what, flags) in [("TPGDON 0", 0), ("TPGDON 1", 8)] {
        let region = generic_region(flags, 0, MANY, TEMPLATE_0_AT);
        assert_bounded(what, &[page_info(8, 8, 0), region]);
    }
}

#[test]
fn a_refinement_region_of_no_width_costs_nothing_per_row() {
    let replace = 4;
    for (what, flags) in [("TPGRON 0", 1), ("TPGRON 1", 3)] {
        let mut data = region_info(0, MANY, 0, 0);
        data[16] = replace;
        data.extend_from_slice(&[flags, 0]);
        assert_bounded(what, &[page_info(8, 8, 0), segment(1, 42, &[], &data)]);
    }
}

#[test]
fn a_refined_instance_of_no_width_costs_nothing_per_row() {
    let mut coder = Coder::new(0);
    coder.int("IADT", Some(0)).int("IADT", Some(0));
    coder.int("IAFS", Some(0)).int("IARI", Some(1));
    coder.int("IARDW", Some(-1)).int("IARDH", Some(MANY as i32));
    coder.int("IARDX", Some(0)).int("IARDY", Some(0));
    coder.int("IADS", None);
    let data = text_data(8, 8, TOP_LEFT | REFINE, 1, &coder.finish());
    let stream = [
        page_info(8, 8, 0),
        white_symbol(1, 1),
        segment(2, 6, &[1], &data),
    ];
    assert_bounded("refined instance", &stream);
}

const DECISIONS_AFTER: [u8; 8] = [1, 1, 0, 1, 0, 0, 1, 0];
const UNUSED_CONTEXT: usize = 0;

fn three_sltp_decisions_then_others(sltp_context: usize, contexts: usize) -> Vec<u8> {
    let sltp = [1, 0, 1].map(|decision| (sltp_context, decision));
    let others = DECISIONS_AFTER.map(|decision| (UNUSED_CONTEXT, decision));
    encode_decisions(&[&sltp[..], &others].concat(), contexts)
}

fn next_decisions(state: &mut ArithState, contexts: &mut [ArithCx]) -> [u8; 8] {
    DECISIONS_AFTER.map(|_| state.decode(&mut contexts[UNUSED_CONTEXT]).unwrap())
}

#[test]
fn a_public_region_decode_of_no_width_reads_each_row_s_sltp_decision() {
    let mut params = template_0();
    params.tpgdon = true;
    let mut contexts = vec![0; stats_size(0)];
    let data = three_sltp_decisions_then_others(generic::sltp_context(0), contexts.len());
    let mut state = ArithState::new(&data).unwrap();
    let mut region = Jbig2Image::new(0, 3);
    decode_generic_region(&params, &mut state, &mut region, &mut contexts).unwrap();
    assert_eq!(next_decisions(&mut state, &mut contexts), DECISIONS_AFTER);
}

#[test]
fn a_public_refinement_decode_of_no_width_reads_each_row_s_sltp_decision() {
    let params = RefinementRegionParams {
        tpgron: true,
        ..params_with_grat(1, [0; 4])
    };
    let mut contexts = vec![0; refinement_stats_size(1)];
    let data = three_sltp_decisions_then_others(refinement::sltp_context(1), contexts.len());
    let mut state = ArithState::new(&data).unwrap();
    let mut region = Jbig2Image::new(0, 3);
    decode_refinement_region(&params, &mut state, &mut region, &mut contexts).unwrap();
    assert_eq!(next_decisions(&mut state, &mut contexts), DECISIONS_AFTER);
}

#[test]
fn a_refinement_of_no_width_is_still_checked() {
    let ra1_at_the_current_pixel = [0, 0, -1, -1];
    let params = params_with_grat(0, ra1_at_the_current_pixel);
    let mut state = ArithState::new(&[0]).unwrap();
    let mut contexts = vec![0; refinement_stats_size(0)];
    let mut region = Jbig2Image::new(0, 3);
    let result = decode_refinement_region(&params, &mut state, &mut region, &mut contexts);
    assert!(matches!(result, Err(Jbig2Error::InvalidData(_))));
}

fn pattern_dictionary(number: u32, width: u8, height: u8, patterns: u32) -> Vec<u8> {
    let mut data = vec![0, width, height];
    data.extend_from_slice(&(patterns - 1).to_be_bytes());
    data.extend_from_slice(&[0, 0, 0]);
    segment(number, 16, &[], &data)
}

#[test]
fn a_halftone_grid_of_no_columns_costs_nothing_per_row() {
    for (what, flags) in [("HENABLESKIP 0", 0), ("HENABLESKIP 1", 8)] {
        let grid = Grid {
            flags,
            hgh: MANY,
            ..Grid::default()
        };
        let stream = [
            page_info(8, 8, 0),
            pattern_dictionary(1, 1, 1, 2),
            halftone_region(2, &[1], (8, 8), &grid, &[0, 0]),
        ];
        assert_bounded(what, &stream);
    }
}

#[test]
fn a_region_of_no_width_is_still_checked() {
    let at_the_current_pixel = [0, 0, -3, -1, 2, -2, -2, -2];
    for flags in [0, 8] {
        let region = generic_region(flags, 0, 5, at_the_current_pixel);
        let decoded = decode(&embedded(&[page_info(8, 8, 0), region]));
        assert!(
            matches!(decoded.result, Err(Jbig2Error::InvalidData(_))),
            "flags {flags}: {:?}",
            decoded.result
        );
    }
}

const PROFILE: u8 = 52;

pub(super) fn numbered(mut segment: Vec<u8>, number: u32) -> Vec<u8> {
    segment[..4].copy_from_slice(&number.to_be_bytes());
    segment
}

fn on_page(mut segment: Vec<u8>, page: u32) -> Vec<u8> {
    let page_association = 6;
    segment[4] |= 0x40;
    segment.splice(page_association..page_association + 1, page.to_be_bytes());
    segment
}

#[test]
fn many_small_segments_in_one_write_are_read_once() {
    let segments: Vec<_> = (0..3000)
        .map(|number| segment(number, PROFILE, &[], &[]))
        .collect();
    assert_bounded("segments", &segments);
}

#[test]
fn bytes_already_read_are_dropped_by_the_next_write() {
    let profile = segment(0, PROFILE, &[], &[0; 100]);
    let mut decoder = Decoder::new_embedded();
    for _ in 0..50 {
        decoder.write(&profile).unwrap();
        assert_eq!(decoder.buf.held(), profile.len());
    }
}

#[test]
fn a_segment_referring_to_many_finds_each_without_a_scan() {
    let n: u16 = 3000;
    let mut segments: Vec<_> = (0..u32::from(n))
        .map(|number| symbol_dictionary(number, 0))
        .collect();
    segments.push(numbered(page_info(8, 8, 0), u32::from(n)));
    let region = text_region_at(u32::from(n) + 1, 8, 8, 0);
    let mut referring = region[..5].to_vec();
    referring.extend_from_slice(&(0xE000_0000 | u32::from(n)).to_be_bytes());
    referring.extend(vec![0; (usize::from(n) + 1).div_ceil(8)]);
    referring.extend((0..n).flat_map(|number| number.to_be_bytes()));
    referring.extend_from_slice(&region[6..]);
    segments.push(referring);
    assert_bounded("references", &segments);
}

const LONGEST_LOOK_UP: u64 = 33;

#[test]
fn the_first_segment_with_a_number_is_found_whatever_order_the_numbers_come_in() {
    let n = 3000;
    let mut rng = Rng(1);
    let orders: [(&str, Vec<u32>); 6] = [
        ("ascending", (0..n).collect()),
        ("descending", (0..n).rev().collect()),
        ("alike in their low bits", (0..n).map(|i| i << 18).collect()),
        (
            "powers of two",
            core::iter::once(0)
                .chain((0..32).rev().map(|i| 1 << i))
                .collect(),
        ),
        (
            "scattered",
            (0..n).map(|_| rng.below(1 << 31) as u32).collect(),
        ),
        ("repeated", (0..n).map(|_| rng.below(500) as u32).collect()),
    ];
    for (order, numbers) in orders {
        let position = |at: usize| (at as u32).to_be_bytes();
        let stream: Vec<u8> = (0..)
            .zip(&numbers)
            .flat_map(|(at, &number)| segment(number, PROFILE, &[], &position(at)))
            .collect();
        let mut decoder = Decoder::new_embedded();
        let (written, steps) = steps_of(|| decoder.write(&stream));
        written.unwrap();
        assert_steps(order, steps, stream.len() as u64);

        let mut first_with = std::collections::HashMap::new();
        for (at, &number) in numbers.iter().enumerate() {
            first_with.entry(number).or_insert(position(at));
        }
        for &number in &numbers {
            let (found, steps) = steps_of(|| decoder.segments.find(number));
            assert_eq!(
                found.unwrap().data,
                first_with[&number],
                "{order}: {number}"
            );
            assert!(steps <= LONGEST_LOOK_UP, "{order}: {steps} steps");
        }
        let absent = u32::MAX;
        assert!(decoder.segments.find(absent).is_none(), "{order}");
    }
}

fn small_page(page: u32) -> Vec<u8> {
    on_page(numbered(page_info(1, 1, 0), 2 * page), page)
}

fn end_of(page: u32) -> Vec<u8> {
    on_page(end_of_page(2 * page + 1), page)
}

#[test]
fn many_open_pages_are_ended_and_taken_without_a_scan() {
    let pages = 2000;
    let stream = embedded(&(1..=pages).map(small_page).collect::<Vec<_>>());
    let mut decoder = Decoder::new_embedded();
    let (taken, steps) = steps_of(|| {
        decoder.write(&stream).unwrap();
        decoder.finish().unwrap();
        core::iter::from_fn(|| decoder.page_out()).count()
    });
    assert_eq!(taken, pages as usize);
    assert_steps("open pages", steps, stream.len() as u64);
}

#[test]
fn many_pages_each_taken_as_it_ends_are_found_without_a_scan() {
    let pages = 2000;
    let mut decoder = Decoder::new_embedded();
    let mut bytes = 0;
    let ((), steps) = steps_of(|| {
        for page in 1..=pages {
            let stream = embedded(&[small_page(page), end_of(page)]);
            bytes += stream.len() as u64;
            decoder.write(&stream).unwrap();
            assert!(decoder.page_out().is_some());
            assert!(decoder.page_out().is_none());
        }
    });
    assert_steps("pages", steps, bytes);
}

#[test]
fn open_pages_ended_last_first_and_each_taken_are_found_without_a_scan() {
    let pages = 2000;
    let begun = embedded(&(1..=pages).map(small_page).collect::<Vec<_>>());
    let mut decoder = Decoder::new_embedded();
    decoder.write(&begun).unwrap();
    let mut bytes = begun.len() as u64;
    let ((), steps) = steps_of(|| {
        for page in (1..=pages).rev() {
            let end = end_of(page);
            bytes += end.len() as u64;
            decoder.write(&end).unwrap();
            assert!(decoder.page_out().is_some());
        }
        decoder.finish().unwrap();
    });
    assert!(decoder.page_out().is_none());
    assert_steps("pages ended last first", steps, bytes);
}

#[test]
fn pages_are_handed_out_in_the_order_they_began() {
    let page_of_width = |width, page| on_page(numbered(page_info(width, 1, 0), 2 * page), page);
    let mut decoder = Decoder::new_embedded();
    let stream = [
        page_of_width(5, 7),
        page_of_width(6, 3),
        page_of_width(7, 4),
    ];
    decoder.write(&embedded(&stream)).unwrap();
    decoder.write(&end_of(4)).unwrap();
    assert_eq!(decoder.page_out().unwrap().width, 7, "the only one ended");
    decoder.write(&embedded(&[end_of(3), end_of(7)])).unwrap();
    assert_eq!(decoder.page_out().unwrap().width, 5, "began first");
    assert_eq!(decoder.page_out().unwrap().width, 6);
    assert!(decoder.page_out().is_none());
    assert!(
        matches!(
            decoder.write(&small_page(3)),
            Err(Jbig2Error::InvalidData(_))
        ),
        "a page number used before"
    );
}

fn page_drawing_symbol_of_segment_1(before: &[Vec<u8>], globals: &[Vec<u8>]) -> u8 {
    let mut coder = Coder::new(0);
    coder.int("IADT", Some(0)).int("IADT", Some(0));
    coder.int("IAFS", Some(0)).id(0).int("IADS", None);
    let data = text_data(8, 1, TOP_LEFT, 1, &coder.finish());
    let mut stream = before.to_vec();
    stream.push(page_info(8, 1, 0));
    stream.push(segment(2, 6, &[1], &data));
    let pages = decode_embedded_with_globals(&embedded(&stream), &embedded(globals)).unwrap();
    pages[0].data[0]
}

#[test]
fn of_two_segments_with_one_number_the_first_is_referred_to() {
    let [one, two, three] = [1, 2, 3].map(|width| dictionary_of(&[black(width, 1)]));
    let first = page_drawing_symbol_of_segment_1(&[two.clone(), one.clone()], &[]);
    assert_eq!(first, 0b1100_0000, "in the stream");
    let first = page_drawing_symbol_of_segment_1(&[], &[two.clone(), one]);
    assert_eq!(first, 0b1100_0000, "in the globals");
    let stream = page_drawing_symbol_of_segment_1(&[three], &[two]);
    assert_eq!(stream, 0b1110_0000, "the stream's before the globals'");
}

pub(super) fn instances(n: u32, (id_bits, id): (u32, u32), first_s: i32, delta_s: i32) -> Vec<u8> {
    let mut coder = Coder::new(id_bits);
    coder.int("IADT", Some(0)).int("IADT", Some(0));
    coder.int("IAFS", Some(first_s)).id(id);
    for _ in 1..n {
        coder.int("IADS", Some(delta_s)).id(id);
    }
    coder.int("IADS", None);
    coder.finish()
}

const ONLY_SYMBOL: (u32, u32) = (0, 0);

#[test]
fn a_symbol_among_many_dictionaries_is_found_without_a_scan() {
    let (id_bits, n) = (11, 1 << 11);
    let data = text_data(8, 8, TOP_LEFT, n, &instances(n, (id_bits, n - 1), 0, 0));
    let stream = [
        page_info(8, 8, 0),
        white_symbol(1, 1),
        referring_segment(2, 6, 1, n, &data),
    ];
    assert_bounded("instances of the last symbol", &stream);
}

#[test]
fn input_symbols_of_many_dictionaries_are_exported_without_a_scan() {
    let n = 1 << 11;
    let mut coder = Coder::new(0);
    coder.int("IAEX", Some(0)).int("IAEX", Some(n as i32));
    let data = segment_data(0, &TEMPLATE_0_AT, n, 0, &coder.finish());
    let stream = [white_symbol(1, 1), referring_segment(2, 0, 1, n, &data)];
    assert_bounded("exported symbols", &stream);
}

const DRAWN_PER_BYTE: usize = 64;
const INSTANCES_PER_BYTE: usize = 8;

fn region_segment_result(symbol: Vec<u8>, region: &[u8]) -> Result<()> {
    let stream = [page_info(8, 8, 0), symbol, segment(2, 6, &[1], region)];
    decode(&embedded(&stream)).result
}

fn segment_length(data: &[u8]) -> usize {
    segment(2, 6, &[1], data).len()
}

fn assert_refused_only_past(allowed: usize, asked: usize, result: Result<()>) -> bool {
    let fits = asked <= allowed;
    let expected = if fits {
        Ok(())
    } else {
        Err(Jbig2Error::ExcessiveWork)
    };
    assert_eq!(result, expected, "{asked} asked, {allowed} allowed");
    fits
}

#[test]
fn a_text_region_draws_at_most_64_times_its_own_and_its_bitmap_s_bytes() {
    let (side, symbol_bytes) = (64, 512);
    let results: Vec<bool> = (60..75)
        .map(|n| {
            let coded = instances(n, ONLY_SYMBOL, 0, 1 - side as i32);
            let data = text_data(side, side, TOP_LEFT, n, &coded);
            let allowed = DRAWN_PER_BYTE * (segment_length(&data) + symbol_bytes);
            let result = region_segment_result(white_symbol(side, side), &data);
            assert_refused_only_past(allowed, n as usize * symbol_bytes, result)
        })
        .collect();
    assert!(results[0] && !results[14], "both sides are reached");
}

#[test]
fn a_text_region_places_at_most_8_instances_for_each_of_its_own_and_its_bitmap_s_bytes() {
    let region_bytes = 8;
    for (what, first_s) in [("one byte each", 0), ("outside the region", 100)] {
        let reached: Vec<bool> = [400, 430]
            .map(|n| {
                let coded = instances(n, ONLY_SYMBOL, first_s, 0);
                let data = text_data(8, 8, TOP_LEFT, n, &coded);
                let allowed = INSTANCES_PER_BYTE * (segment_length(&data) + region_bytes);
                let result = region_segment_result(white_symbol(1, 1), &data);
                assert_refused_only_past(allowed, n as usize, result)
            })
            .to_vec();
        assert_eq!(reached, [true, false], "{what}: both sides are reached");
    }
}

#[test]
fn a_halftone_region_draws_at_most_64_times_its_own_and_its_bitmap_s_bytes() {
    let (pattern_bytes, region_bytes) = (8, 8);
    let results: Vec<bool> = (18..24)
        .map(|side: u32| {
            let grid = Grid {
                hgw: side,
                hgh: side,
                ..Grid::default()
            };
            let region = halftone_region(2, &[1], (8, 8), &grid, &[0, 0]);
            let allowed = DRAWN_PER_BYTE * (region.len() + region_bytes);
            let stream = [page_info(8, 8, 0), pattern_dictionary(1, 8, 8, 1), region];
            let result = decode(&embedded(&stream)).result;
            assert_refused_only_past(allowed, (side * side) as usize * pattern_bytes, result)
        })
        .collect();
    assert!(results[0] && !results[5], "both sides are reached");
}

#[test]
fn excessive_drawing_is_refused_without_a_limit_too() {
    let coded = instances(100, ONLY_SYMBOL, 0, 1 - 64);
    let data = text_data(64, 64, TOP_LEFT, 100, &coded);
    let symbol = white_symbol(64, 64);
    let stream = embedded(&[page_info(8, 8, 0), symbol, segment(2, 6, &[1], &data)]);
    assert_eq!(
        decode_embedded(&stream).err(),
        Some(Jbig2Error::ExcessiveWork)
    );
}

fn aggregates(symbols: u32, side: u32, instances: u32) -> Vec<u8> {
    aggregates_stating(i64::from(instances), symbols, side, instances)
}

pub(super) fn aggregates_stating(
    refaggninst: i64,
    symbols: u32,
    side: u32,
    instances: u32,
) -> Vec<u8> {
    let n_all = symbols + 1;
    let id_bits = 32 - (n_all - 1).leading_zeros();
    let mut coder = Coder::new(id_bits);
    coder.int("IADH", Some(side as i32));
    for i in 0..symbols {
        let delta_width = if i == 0 { side as i32 } else { 0 };
        coder.int("IADW", Some(delta_width));
        coder.wide("IAAI", Some(refaggninst));
        coder.int("IADT", Some(0)).int("IADT", Some(0));
        coder.int("IAFS", Some(0)).id(0).int("IARI", Some(0));
        for _ in 1..instances {
            coder.int("IADS", Some(1 - side as i32));
            coder.id(0).int("IARI", Some(0));
        }
        coder.int("IADS", None);
    }
    coder.int("IADW", None);
    coder.int("IAEX", Some(1)).int("IAEX", Some(symbols as i32));
    let at = &TEMPLATE_0_AT_AND_SDRAT;
    let data = segment_data(REFINEMENT_AGGREGATE, at, symbols, symbols, &coder.finish());
    segment(2, 0, &[1], &data)
}

#[test]
fn the_symbols_of_a_dictionary_share_one_allowance() {
    let (symbols, side, bitmap_bytes) = (16, 1, 1);
    let instances = 100;
    let dictionary = aggregates(symbols, side, instances);
    let own = INSTANCES_PER_BYTE * dictionary.len();
    let asked = (symbols * instances) as usize;
    assert!(instances as usize <= own, "each symbol alone is allowed");
    assert!(asked > own + INSTANCES_PER_BYTE * symbols as usize * bitmap_bytes);
    let stream = [white_symbol(side, side), dictionary];
    let result = decode(&embedded(&stream)).result;
    assert_eq!(result, Err(Jbig2Error::ExcessiveWork));
}

#[test]
fn each_symbol_of_a_dictionary_adds_its_bitmap_to_the_allowance() {
    let (symbols, side, bitmap_bytes, instances) = (16, 64, 512, 64);
    let dictionary = aggregates(symbols, side, instances);
    let asked = (symbols * instances) as usize * bitmap_bytes;
    assert!(asked > DRAWN_PER_BYTE * (dictionary.len() + bitmap_bytes));
    let stream = [white_symbol(side, side), dictionary];
    assert_eq!(decode(&embedded(&stream)).result, Ok(()));
}

#[test]
fn the_public_text_region_decode_has_no_allowance() {
    let n = 5000;
    let coded = instances(n, ONLY_SYMBOL, 0, 0);
    let mut dict = SymbolDict::new(1);
    dict.set_glyph(0, Jbig2Image::new(1, 1));
    let (params, _) = TextRegionParams::parse(&text_data(8, 8, TOP_LEFT, n, &[])[17..]).unwrap();
    let mut state = ArithState::new(&coded).unwrap();
    let mut region = Jbig2Image::new(8, 8);
    assert!(n as usize > DRAWN_PER_BYTE * (coded.len() + region.data.len()));
    let result = decode_text_region(&params, &mut state, &mut region, &[&dict], 1);
    assert_eq!(result, Ok(()));
}

#[test]
fn the_public_halftone_region_decode_has_no_allowance() {
    let side = 30;
    let params = HalftoneRegionParams {
        hrx: 0,
        ..grid(side, side)
    };
    let pattern = Jbig2Image::new(8, 8);
    let drawn = (side * side) as usize * pattern.data.len();
    let patterns = PatternDict {
        patterns: vec![pattern],
        hpw: 8,
        hph: 8,
    };
    let mut region = Jbig2Image::new(8, 8);
    assert!(drawn > DRAWN_PER_BYTE * region.data.len());
    let gray = vec![vec![0; side as usize]; side as usize];
    let result = decode_halftone_region(&params, &mut region, &patterns, &gray);
    assert_eq!(result, Ok(()));
}
