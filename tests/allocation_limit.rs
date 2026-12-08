use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use justbig2::decode_embedded_with_limit;

struct Counting;

static ALLOCATED: AtomicUsize = AtomicUsize::new(0);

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

    let before = ALLOCATED.load(Ordering::Relaxed);
    let pages = decode_embedded_with_limit(&stream, LIMIT).unwrap();
    let allocated = ALLOCATED.load(Ordering::Relaxed) - before;

    assert_eq!(pages.len(), 1);
    assert!(
        allocated <= LIMIT,
        "{allocated} bytes allocated under a limit of {LIMIT}"
    );
}
