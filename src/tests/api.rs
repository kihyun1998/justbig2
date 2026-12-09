use super::generic::{figure_h6, rows, FIGURE_H4_A, FIGURE_H4_B};
use super::halftone::FIGURE_H11;
use super::refinement::image;
use super::symbol_dict::FIGURE_H2;
use crate::header::MAGIC;
use crate::image::{ComposeOp, Jbig2Image};
use crate::{decode, decode_embedded, Decoder, Page};

#[test]
fn basic_decode_flow() {
    let data = include_bytes!("../../tests/fixtures/annex-h.jbig2");
    let pages = decode(data).unwrap();

    assert!(
        !pages.is_empty(),
        "should have at least 1 page, got {}",
        pages.len()
    );
    let page = &pages[0];
    assert_eq!(page.width, 64);
    assert_eq!(page.height, 56);
    assert_eq!(page.stride, 8); // ceil(64/8) = 8
    assert!(!page.data.is_empty());

    // Verify get_pixel works
    let _ = page.get_pixel(0, 0);
    let _ = page.get_pixel(63, 55);
    // Out of bounds returns 0
    assert_eq!(page.get_pixel(64, 0), 0);
    assert_eq!(page.get_pixel(0, 56), 0);
}

#[test]
fn api_embedded_flow() {
    // Build minimal embedded stream
    let mut buf = Vec::new();

    // Page info
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf.push(48);
    buf.push(0x00);
    buf.push(1);
    buf.extend_from_slice(&19u32.to_be_bytes());
    buf.extend_from_slice(&4u32.to_be_bytes()); // width
    buf.extend_from_slice(&4u32.to_be_bytes()); // height
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf.extend_from_slice(&0u32.to_be_bytes());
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

    let pages = decode_embedded(&buf).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].width, 4);
    assert_eq!(pages[0].height, 4);
}

#[test]
fn decoder_method_page() {
    let data = include_bytes!("../../tests/fixtures/annex-h.jbig2");
    let mut dec = Decoder::new();
    dec.write(data).unwrap();

    // Use the Page API (not page_out)
    let page: Option<Page> = dec.page();
    assert!(page.is_some());
    let p = page.unwrap();
    assert_eq!(p.width, 64);
    assert_eq!(p.height, 56);
}

#[test]
fn decode_returns_empty_on_no_pages() {
    // File header only, no segments → no pages
    let mut buf = MAGIC.to_vec();
    buf.push(0x03); // sequential, pages unknown
    let pages = decode(&buf).unwrap();
    assert!(pages.is_empty());
}

fn figure_h5() -> Vec<String> {
    let mut region = Jbig2Image::new(37, 8);
    for (rows, x) in [
        (&FIGURE_H4_A[..], 0),
        (&FIGURE_H4_B[..], 8),
        (&FIGURE_H2[..], 16),
        (&FIGURE_H4_B[..], 23),
        (&FIGURE_H4_A[..], 31),
    ] {
        region.compose(&image(rows), x, 0, ComposeOp::Or).unwrap();
    }
    rows(&region)
}

fn page_rows(page: &Page, (left, top): (u32, u32), (width, height): (u32, u32)) -> Vec<String> {
    (top..top + height)
        .map(|y| {
            (left..left + width)
                .map(|x| if page.get_pixel(x, y) == 1 { '#' } else { '.' })
                .collect()
        })
        .collect()
}

#[test]
fn annex_h1_pages_2_and_3_carry_the_text_region_of_figure_h5() {
    let pages = decode(include_bytes!("../../tests/fixtures/annex-h.jbig2")).unwrap();
    assert_eq!(pages.len(), 3);
    assert_eq!((pages[2].width, pages[2].height), (37, 8));
    assert_eq!(page_rows(&pages[2], (0, 0), (37, 8)), figure_h5(), "page 3");
    assert_eq!(page_rows(&pages[1], (4, 1), (37, 8)), figure_h5(), "page 2");
}

#[test]
fn annex_h1_page_2_is_figure_h1() {
    let pages = decode(include_bytes!("../../tests/fixtures/annex-h.jbig2")).unwrap();
    let mut figure_h1 = Jbig2Image::new(64, 56);
    for (region, x, y) in [
        (image(&figure_h5()), 4, 1),
        (image(&figure_h6()), 4, 11),
        (image(&FIGURE_H11), 16, 15),
    ] {
        figure_h1.compose(&region, x, y, ComposeOp::Or).unwrap();
    }
    assert_eq!(page_rows(&pages[1], (0, 0), (64, 56)), rows(&figure_h1));
}

#[test]
fn annex_h1_page_1_carries_the_halftone_region_of_figure_h11() {
    let pages = decode(include_bytes!("../../tests/fixtures/annex-h.jbig2")).unwrap();
    assert_eq!(page_rows(&pages[0], (16, 15), (32, 36)), FIGURE_H11);
}
