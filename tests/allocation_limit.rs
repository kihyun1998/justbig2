use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use justbig2::decode_embedded_with_limit;

struct Counting;

static ALLOCATED: AtomicUsize = AtomicUsize::new(0);
static ONE_TEST_AT_A_TIME: Mutex<()> = Mutex::new(());

// SAFETY: every call goes to `System` with the arguments it was given; the
// only other thing done is adding to a counter.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATED.fetch_add(layout.size(), Ordering::Relaxed);
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATED.fetch_add(layout.size(), Ordering::Relaxed);
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATED.fetch_add(new_size, Ordering::Relaxed);
        System.realloc(ptr, layout, new_size)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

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

fn generic_region(width: u32, height: u32, at_flags: [i8; 8], coded: &[u8]) -> Vec<u8> {
    let mut data = width.to_be_bytes().to_vec();
    data.extend_from_slice(&height.to_be_bytes());
    data.extend_from_slice(&[0; 9]);
    let arithmetic_template_0_with_tpgdon = 0x08;
    data.push(arithmetic_template_0_with_tpgdon);
    data.extend(at_flags.map(|at| at as u8));
    data.extend_from_slice(coded);
    segment(1, 38, &data)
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

    let _alone = ONE_TEST_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let before = ALLOCATED.load(Ordering::Relaxed);
    let pages = decode_embedded_with_limit(&stream, LIMIT).unwrap();
    let allocated = ALLOCATED.load(Ordering::Relaxed) - before;

    assert_eq!(pages.len(), 1);
    assert!(
        allocated <= LIMIT,
        "{allocated} bytes allocated under a limit of {LIMIT}"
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

    let _alone = ONE_TEST_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let before = ALLOCATED.load(Ordering::Relaxed);
    let result = decode_embedded_with_limit(&stream, LIMIT);
    let allocated = ALLOCATED.load(Ordering::Relaxed) - before;

    assert!(
        matches!(result, Err(justbig2::error::Jbig2Error::InvalidData(_))),
        "{result:?}"
    );
    assert!(
        allocated <= LIMIT,
        "{allocated} bytes allocated under a limit of {LIMIT}"
    );
}

#[test]
fn a_halftone_region_allocates_what_it_charges() {
    const GRID: u32 = 2048;
    let mut pattern_dictionary = vec![0x01, 1, 1];
    pattern_dictionary.extend_from_slice(&1u32.to_be_bytes());
    let white_row = 0x80;
    pattern_dictionary.push(white_row);

    let mut halftone = GRID.to_be_bytes().to_vec();
    halftone.extend_from_slice(&GRID.to_be_bytes());
    halftone.extend_from_slice(&[0; 9]);
    let arithmetic_template_3 = 3 << 1;
    halftone.push(arithmetic_template_3);
    halftone.extend_from_slice(&GRID.to_be_bytes());
    halftone.extend_from_slice(&GRID.to_be_bytes());
    halftone.extend_from_slice(&[0; 8]);
    halftone.extend_from_slice(&0x0100u16.to_be_bytes());
    halftone.extend_from_slice(&[0, 0]);
    halftone.extend_from_slice(&[0x00, 0x00]);
    let mut referring = 2u32.to_be_bytes().to_vec();
    referring.extend_from_slice(&[23, 1 << 5, 1, 1]);
    referring.extend_from_slice(&(halftone.len() as u32).to_be_bytes());
    referring.extend_from_slice(&halftone);

    let stream = [
        page_info(1, 1),
        segment(1, 16, &pattern_dictionary),
        referring,
        segment(3, 49, &[]),
    ]
    .concat();

    let bitmap = (GRID / 8 * GRID) as usize;
    let charged = 1
        + 1
        + 2 * std::mem::size_of::<justbig2::image::Jbig2Image>()
        + 2
        + bitmap
        + 4 * (GRID * GRID) as usize
        + 2 * bitmap;
    let uncounted = 64 << 10;

    let _alone = ONE_TEST_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let before = ALLOCATED.load(Ordering::Relaxed);
    let pages = decode_embedded_with_limit(&stream, charged).unwrap();
    let allocated = ALLOCATED.load(Ordering::Relaxed) - before;

    assert_eq!(pages.len(), 1);
    assert!(
        allocated <= charged + uncounted,
        "{allocated} bytes allocated, {charged} charged"
    );
}
