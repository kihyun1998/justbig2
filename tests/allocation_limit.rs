use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use justbig2::error::Jbig2Error;
use justbig2::{decode_embedded_with_limit, Decoder};

struct Counting;

#[derive(Clone, Copy, Default)]
struct Allocated {
    current: isize,
    peak: isize,
    total: usize,
}

thread_local! {
    static MEASURED: Cell<Option<Allocated>> = const { Cell::new(None) };
}

fn record(allocated: usize, freed: usize) {
    let _ = MEASURED.try_with(|measured| {
        if let Some(mut counts) = measured.get() {
            counts.current += allocated as isize - freed as isize;
            counts.peak = counts.peak.max(counts.current);
            counts.total += allocated;
            measured.set(Some(counts));
        }
    });
}

// SAFETY: every call goes to `System` with the arguments it was given; the
// only other thing done is counting the bytes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size(), 0);
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(layout.size(), 0);
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = System.realloc(ptr, layout, new_size);
        if new_ptr == ptr {
            record(new_size, layout.size());
        } else if !new_ptr.is_null() {
            record(new_size, 0);
            record(0, layout.size());
        }
        new_ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(0, layout.size());
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn allocated_while<T>(run: impl FnOnce() -> T) -> (T, Allocated) {
    MEASURED.with(|measured| measured.set(Some(Allocated::default())));
    let value = run();
    let counts = MEASURED.with(|measured| measured.take()).unwrap();
    (value, counts)
}

fn segment(number: u32, seg_type: u8, data: &[u8]) -> Vec<u8> {
    let mut buf = number.to_be_bytes().to_vec();
    buf.extend_from_slice(&[seg_type, 0, 1]);
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(data);
    buf
}

fn page_info(width: u32, height: u32) -> Vec<u8> {
    let mut data = width.to_be_bytes().to_vec();
    data.extend_from_slice(&height.to_be_bytes());
    data.extend_from_slice(&[0; 11]);
    segment(0, 48, &data)
}

fn region_info(width: u32, height: u32, y: u32) -> Vec<u8> {
    let mut info = [width, height, 0, y].map(u32::to_be_bytes).concat();
    let or = 0;
    info.push(or);
    info
}

fn generic_region(width: u32, height: u32, at_flags: [i8; 8], coded: &[u8]) -> Vec<u8> {
    let mut data = region_info(width, height, 0);
    let arithmetic_template_0_with_tpgdon = 0x08;
    data.push(arithmetic_template_0_with_tpgdon);
    data.extend(at_flags.map(|at| at as u8));
    data.extend_from_slice(coded);
    segment(1, 38, &data)
}

const FIXED: usize = 4 << 10;
const GENERIC_CONTEXTS: usize = 64 << 10;

fn smallest_limit(decode: impl Fn(usize) -> Result<(), Jbig2Error>) -> usize {
    let (mut too_small, mut enough) = (0, 1 << 30);
    decode(enough).unwrap();
    while enough - too_small > 1 {
        let limit = too_small + (enough - too_small) / 2;
        match decode(limit) {
            Ok(()) => enough = limit,
            Err(Jbig2Error::LimitExceeded) => too_small = limit,
            Err(error) => panic!("{error}"),
        }
    }
    enough
}

fn decode_within(stream: &[u8], limit: usize) -> Result<(), Jbig2Error> {
    decode_embedded_with_limit(stream, limit).map(|_| ())
}

fn assert_allocates_what_it_charges(what: &str, stream: &[u8]) {
    let charged = smallest_limit(|limit| decode_within(stream, limit));
    let (result, Allocated { total, .. }) = allocated_while(|| decode_within(stream, charged));
    result.unwrap();
    let input_copies = 2 * stream.len();
    assert!(
        charged <= total,
        "{what}: {total} allocated, {charged} charged"
    );
    assert!(
        total <= charged + input_copies + FIXED,
        "{what}: {total} allocated, {charged} charged, {} bytes in",
        stream.len()
    );
}

#[test]
fn a_wide_generic_region_allocates_within_the_limit() {
    const WIDTH: u32 = 402_653_184;
    const LIMIT: usize = 64 << 20;
    let at_pixels_on_four_more_rows = [3, -3, -3, -4, 2, -5, -2, -6];
    let first_decision_one = [0xC0, 0x00];
    let stream = [
        page_info(1, 1),
        generic_region(WIDTH, 1, at_pixels_on_four_more_rows, &first_decision_one),
        segment(2, 49, &[]),
    ]
    .concat();

    let (pages, Allocated { total, .. }) =
        allocated_while(|| decode_embedded_with_limit(&stream, LIMIT).unwrap());

    assert_eq!(pages.len(), 1);
    assert!(
        total <= LIMIT,
        "{total} bytes allocated under a limit of {LIMIT}"
    );
}

#[test]
fn a_huffman_dictionary_of_many_empty_symbols_allocates_within_the_limit() {
    const LIMIT: usize = 64 << 20;
    let slot = std::mem::size_of::<Option<justbig2::image::Jbig2Image>>();
    let symbols = (LIMIT / slot * 9 / 10) as u32;
    let mut data = 0x0001u16.to_be_bytes().to_vec();
    data.extend_from_slice(&0u32.to_be_bytes());
    data.extend_from_slice(&symbols.to_be_bytes());
    let stream = segment(1, 0, &data);

    let (result, Allocated { total, .. }) =
        allocated_while(|| decode_embedded_with_limit(&stream, LIMIT));

    assert!(
        matches!(result, Err(Jbig2Error::InvalidData(_))),
        "{result:?}"
    );
    assert!(
        total <= LIMIT,
        "{total} bytes allocated under a limit of {LIMIT}"
    );
}

const MMR: u8 = 1;

fn mmr_pattern_dictionary(patterns: u32, height: u8, coded: &[u8]) -> Vec<u8> {
    let mut data = vec![MMR, 1, height];
    data.extend_from_slice(&(patterns - 1).to_be_bytes());
    data.extend_from_slice(coded);
    segment(1, 16, &data)
}

fn page_of_two_patterns_and_a_grid(width: u32, height: u32, flags: u8, coded: &[u8]) -> Vec<u8> {
    let white_row = 0x80;
    let mut halftone = region_info(width, height, 0);
    halftone.push(flags);
    halftone.extend_from_slice(&width.to_be_bytes());
    halftone.extend_from_slice(&height.to_be_bytes());
    halftone.extend_from_slice(&[0; 8]);
    halftone.extend_from_slice(&0x0100u16.to_be_bytes());
    halftone.extend_from_slice(&[0, 0]);
    halftone.extend_from_slice(coded);
    let mut referring = 2u32.to_be_bytes().to_vec();
    referring.extend_from_slice(&[23, 1 << 5, 1, 1]);
    referring.extend_from_slice(&(halftone.len() as u32).to_be_bytes());
    referring.extend_from_slice(&halftone);
    [
        page_info(1, 1),
        mmr_pattern_dictionary(2, 1, &[white_row]),
        referring,
        segment(3, 49, &[]),
    ]
    .concat()
}

#[test]
fn a_halftone_region_allocates_what_it_charges() {
    let arithmetic_template_3 = 3 << 1;
    let stream = page_of_two_patterns_and_a_grid(512, 512, arithmetic_template_3, &[0x00, 0x00]);
    assert_allocates_what_it_charges("halftone", &stream);
}

const JUST_PAST_A_DOUBLING: u32 = (1 << 12) + 1;
const PROFILE: u8 = 52;

fn segment_on_page(number: u32, seg_type: u8, page: u32, data: &[u8]) -> Vec<u8> {
    let four_byte_page_association = 0x40;
    let mut buf = number.to_be_bytes().to_vec();
    buf.extend_from_slice(&[seg_type | four_byte_page_association, 0]);
    buf.extend_from_slice(&page.to_be_bytes());
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(data);
    buf
}

fn segment_referring(number: u32, seg_type: u8, to: u8, times: u32, data: &[u8]) -> Vec<u8> {
    let mut buf = number.to_be_bytes().to_vec();
    buf.push(seg_type);
    buf.extend_from_slice(&(0xE000_0000 | times).to_be_bytes());
    buf.extend(vec![0; (times as usize + 1).div_ceil(8)]);
    buf.extend(vec![to; times as usize]);
    buf.push(1);
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(data);
    buf
}

fn empty_segments(numbers: impl Iterator<Item = u32>) -> Vec<u8> {
    numbers
        .flat_map(|number| segment(number, PROFILE, &[]))
        .collect()
}

#[test]
fn many_segments_allocate_what_they_charge() {
    let n = JUST_PAST_A_DOUBLING;
    let orders: [(&str, Vec<u32>); 4] = [
        ("ascending", (0..n).collect()),
        ("descending", (0..n).rev().collect()),
        ("apart", (0..n).map(|i| i << 18).collect()),
        ("one number", vec![7; n as usize]),
    ];
    for (order, numbers) in orders {
        assert_allocates_what_it_charges(order, &empty_segments(numbers.into_iter()));
    }
}

#[test]
fn many_pages_allocate_what_they_charge() {
    let page = &page_info(1, 1)[11..];
    let stream: Vec<u8> = (1..=JUST_PAST_A_DOUBLING)
        .flat_map(|number| segment_on_page(number, 48, number, page))
        .collect();
    assert_allocates_what_it_charges("pages", &stream);
}

fn text_region_of_no_instances() -> Vec<u8> {
    let mut data = region_info(8, 8, 0);
    let arithmetic_from_the_top_left = [0, 0x10];
    data.extend_from_slice(&arithmetic_from_the_top_left);
    data.extend_from_slice(&0u32.to_be_bytes());
    let end_marker_alone = [0xFF, 0xAC];
    data.extend_from_slice(&end_marker_alone);
    data
}

fn dictionary_of_no_symbols() -> Vec<u8> {
    let mut data = vec![0, 0];
    data.extend([3i8, -1, -3, -1, 2, -2, -2, -2].map(|at| at as u8));
    data.extend_from_slice(&[0; 8]);
    data
}

#[test]
fn many_references_allocate_what_they_charge() {
    let n = (1 << 16) + 1;
    let dictionary = dictionary_of_no_symbols();
    let text = text_region_of_no_instances();
    for (what, referring) in [
        ("profile", segment_referring(2, PROFILE, 1, n, &[])),
        ("text region", segment_referring(2, 6, 1, n, &text)),
        ("dictionary", segment_referring(2, 0, 1, n, &dictionary)),
    ] {
        let stream = [page_info(8, 8), segment(1, 0, &dictionary), referring].concat();
        assert_allocates_what_it_charges(what, &stream);
    }
}

fn two_mmr_rows_changing_at_every_pixel(width: u32) -> Vec<u8> {
    let width = width as usize;
    let (horizontal, white_run_of_1, black_run_of_1) = ("001", "000111", "010");
    let vertical_0 = "1";
    let first_row = [horizontal, white_run_of_1, black_run_of_1]
        .concat()
        .repeat(width / 2);
    let end_of_facsimile_block = "000000000001".repeat(2);
    let bits = first_row + &vertical_0.repeat(width) + &end_of_facsimile_block;
    bits.as_bytes()
        .chunks(8)
        .map(|byte| {
            byte.iter()
                .enumerate()
                .fold(0, |bits, (i, bit)| bits | (bit - b'0') << (7 - i))
        })
        .collect()
}

#[test]
fn mmr_rows_of_many_changes_allocate_what_they_charge() {
    let width = (1 << 16) + 2;
    let mut region = region_info(width, 2, 0);
    region.push(MMR);
    region.extend(two_mmr_rows_changing_at_every_pixel(width));
    let stream = [page_info(1, 1), segment(1, 38, &region)].concat();
    assert_allocates_what_it_charges("MMR", &stream);
}

#[test]
fn an_mmr_pattern_dictionary_allocates_what_it_charges() {
    let patterns = 1 << 12;
    let coded = two_mmr_rows_changing_at_every_pixel(patterns);
    let stream = mmr_pattern_dictionary(patterns, 2, &coded);
    assert_allocates_what_it_charges("MMR pattern dictionary", &stream);
}

#[test]
fn mmr_bitplanes_allocate_what_they_charge() {
    let width = 1 << 12;
    let coded = two_mmr_rows_changing_at_every_pixel(width);
    let stream = page_of_two_patterns_and_a_grid(width, 2, MMR, &coded);
    assert_allocates_what_it_charges("MMR bitplanes", &stream);
}

#[test]
fn a_page_is_handed_out_without_a_second_bitmap() {
    let stream = page_info(8192, 8192);
    assert_allocates_what_it_charges("page", &stream);
}

#[test]
fn the_size_of_each_write_does_not_change_what_is_charged() {
    let stream = [
        page_info(8, 8),
        segment(1, PROFILE, &[0; 100_000]),
        empty_segments(2..2000),
    ]
    .concat();
    let decode = |chunk: usize, limit: usize| {
        let mut decoder = Decoder::new_embedded_with_limit(limit);
        for part in stream.chunks(chunk) {
            decoder.write(part)?;
        }
        decoder.finish()
    };
    let charged = smallest_limit(|limit| decode(stream.len(), limit));
    for chunk in [7, 4096] {
        assert_eq!(smallest_limit(|limit| decode(chunk, limit)), charged);
        let (result, Allocated { peak, .. }) = allocated_while(|| decode(chunk, charged));
        result.unwrap();
        let held = charged + 3 * stream.len() + FIXED;
        assert!(peak as usize <= held, "writes of {chunk}: peak {peak}");
    }
}

#[test]
fn the_input_is_held_in_at_most_three_bytes_for_each_of_its_bytes() {
    let stream = segment(1, PROFILE, &[0; (1 << 20) + 1000]);
    for chunk in [4096, stream.len()] {
        let (result, Allocated { peak, .. }) = allocated_while(|| {
            let mut decoder = Decoder::new_embedded();
            for part in stream.chunks(chunk) {
                decoder.write(part)?;
            }
            decoder.finish()
        });
        result.unwrap();
        let held = 3 * stream.len() + FIXED;
        assert!(peak as usize <= held, "writes of {chunk}: peak {peak}");
    }
}

#[test]
fn cached_globals_are_set_without_rebuilding_their_list() {
    let n = JUST_PAST_A_DOUBLING;
    let cached = Decoder::parse_globals(&empty_segments(0..n)).unwrap();
    let mut decoder = Decoder::new_embedded();
    let ((), Allocated { total, .. }) = allocated_while(|| decoder.set_global_segments(cached));
    let index = 32 * n as usize;
    assert!(total <= index, "{total} bytes allocated for {n} segments");
}

#[test]
fn global_segments_are_taken_back_without_a_copy() {
    let n = JUST_PAST_A_DOUBLING;
    let globals = empty_segments(0..n);
    let mut given_a_cache = Decoder::new_embedded();
    given_a_cache.set_global_segments(Decoder::parse_globals(&globals).unwrap());
    let mut given_the_stream = Decoder::new_embedded();
    given_the_stream.set_globals(&globals).unwrap();
    for mut decoder in [given_a_cache, given_the_stream] {
        let (taken, Allocated { total, .. }) = allocated_while(|| decoder.take_global_segments());
        assert_eq!(taken.len(), n as usize);
        assert_eq!(total, 0, "bytes allocated for {n} segments");
    }
}

const GROWN_PAGE_STRIDE: u32 = 8192;
const GROWN_PAGE_ROWS: u32 = 257;

fn page_grown_by_its_last_row() -> Vec<u8> {
    let last = GROWN_PAGE_ROWS - 1;
    let row = |number, y: u32| {
        let mut data = region_info(8, 1, y);
        data.extend_from_slice(&[0, 3, 0xFF, 0xFD, 0xFF, 2, 0xFE, 0xFE, 0xFE, 0, 0]);
        segment(number, 38, &data)
    };
    let mut unknown_height = page_info(8 * GROWN_PAGE_STRIDE, u32::MAX);
    let striping = unknown_height.len() - 2;
    unknown_height[striping..].copy_from_slice(&[0xFF, 0xFF]);
    [
        unknown_height,
        row(1, last - 1),
        row(2, last),
        segment(3, 50, &last.to_be_bytes()),
    ]
    .concat()
}

#[test]
fn a_grown_page_is_handed_out_without_its_room_to_grow() {
    let pages = justbig2::decode_embedded(&page_grown_by_its_last_row()).unwrap();
    let bitmap = &pages[0].data;
    assert_eq!(bitmap.len(), (GROWN_PAGE_ROWS * GROWN_PAGE_STRIDE) as usize);
    assert_eq!(bitmap.capacity(), bitmap.len());
}

#[test]
fn a_page_of_unknown_height_holds_at_most_three_times_its_bitmap_while_it_grows() {
    let stream = page_grown_by_its_last_row();
    let page = (GROWN_PAGE_ROWS * GROWN_PAGE_STRIDE) as usize;
    let charged = smallest_limit(|limit| decode_within(&stream, limit));
    let (result, Allocated { peak, total, .. }) =
        allocated_while(|| decode_within(&stream, charged));
    result.unwrap();
    assert!(charged < page + FIXED, "{charged} charged");
    assert!(total > 2 * page, "the buffer grew past what was charged");
    let held = 3 * page + GENERIC_CONTEXTS + FIXED;
    assert!(peak as usize <= held, "peak {peak}");
}
