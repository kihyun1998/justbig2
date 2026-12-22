use crate::error::Jbig2Error;
use crate::page::{Page, PageState};
use crate::tests::budget::{
    embedded, end_of_page, end_of_stripe, generic_region, is_invalid_data, page_info, region_info,
    segment, text_region_at, UNKNOWN_HEIGHT,
};
use crate::tests::mmr::annex_h_segment_data;
use crate::{decode_embedded, decode_embedded_with_limit};

/// Build minimal page info segment data (19 bytes).
fn make_page_info(width: u32, height: u32, striped: bool, stripe_size: u16) -> Vec<u8> {
    let mut data = vec![0u8; 19];
    data[0..4].copy_from_slice(&width.to_be_bytes());
    data[4..8].copy_from_slice(&height.to_be_bytes());
    // x_resolution, y_resolution = 0
    // flags = 0 (default white)
    data[16] = 0;
    // striping
    let striping: i16 = if striped {
        (stripe_size as i16) | -0x8000i16 // set bit 15
    } else {
        0
    };
    data[17..19].copy_from_slice(&striping.to_be_bytes());
    data
}

#[test]
fn create_page() {
    let mut page = Page::new();
    assert_eq!(page.state, PageState::Free);

    let data = make_page_info(100, 50, false, 0);
    page.parse_info(1, &data).unwrap();

    assert_eq!(page.state, PageState::New);
    assert_eq!(page.number, 1);
    assert_eq!(page.width, 100);
    assert_eq!(page.height, 50);
    assert!(!page.striped);
    assert!(page.image.is_some());
    let img = page.image.as_ref().unwrap();
    assert_eq!(img.width, 100);
    assert_eq!(img.height, 50);
}

#[test]
fn page_default_pixel() {
    // Default white (flags bit 2 = 0)
    let mut page = Page::new();
    let data = make_page_info(8, 1, false, 0);
    page.parse_info(1, &data).unwrap();
    let img = page.image.as_ref().unwrap();
    assert_eq!(img.get_pixel(0, 0), 0); // white

    // Default black (flags bit 2 = 1)
    let mut page2 = Page::new();
    let mut data2 = make_page_info(8, 1, false, 0);
    data2[16] = 0x04; // flags: default black
    page2.parse_info(1, &data2).unwrap();
    let img2 = page2.image.as_ref().unwrap();
    assert_eq!(img2.get_pixel(0, 0), 1); // black
}

#[test]
fn stripe_extend() {
    use crate::image::{ComposeOp, Jbig2Image};

    let mut page = Page::new();
    // Unknown height, striped
    let data = make_page_info(8, 0xFFFFFFFF, true, 10);
    page.parse_info(1, &data).unwrap();

    assert!(page.striped);
    assert_eq!(page.height, 0xFFFFFFFF);

    let img = page.image.as_ref().unwrap();
    assert_eq!(img.height, 0);

    // Add result beyond initial height → should grow
    let mut src = Jbig2Image::new(8, 5);
    src.set_pixel(0, 0, 1);
    page.add_result(&src, 0, 12, ComposeOp::Or).unwrap();

    let img = page.image.as_ref().unwrap();
    assert_eq!(img.height, 17);
    assert_eq!(img.get_pixel(0, 12), 1);
}

#[test]
fn page_complete_state() {
    let mut page = Page::new();
    let data = make_page_info(8, 8, false, 0);
    page.parse_info(1, &data).unwrap();
    assert_eq!(page.state, PageState::New);

    page.complete();
    assert_eq!(page.state, PageState::Complete);
}

#[test]
fn page_end_row() {
    let mut page = Page::new();
    let data = make_page_info(8, 8, true, 8);
    page.parse_info(1, &data).unwrap();

    assert_eq!(page.end_row, None);
    page.set_end_row(4);
    assert_eq!(page.end_row, Some(4));
    page.set_end_row(8);
    assert_eq!(page.end_row, Some(8));
}

pub(super) fn page_pixels(page: &crate::Page) -> Vec<u8> {
    (0..page.height)
        .flat_map(|y| (0..page.width).map(move |x| page.get_pixel(x, y)))
        .collect()
}

fn decode_page_with_region_at(x: u32, y: u32) -> Vec<u8> {
    let stream = embedded(&[
        page_info(16, 16, 0),
        generic_region(1, 16, 16, x, y),
        end_of_page(2),
    ]);
    let pages = decode_embedded(&stream).unwrap();
    page_pixels(&pages[0])
}

#[test]
fn region_at_the_origin_marks_the_page() {
    assert!(decode_page_with_region_at(0, 0).contains(&1));
}

#[test]
fn region_beyond_i32_max_leaves_the_page_untouched() {
    let blank = vec![0u8; 16 * 16];
    for (x, y) in [
        (0x8000_0000, 0),
        (0x8000_0001, 0),
        (u32::MAX, 0),
        (0, 0x8000_0000),
        (0, u32::MAX),
    ] {
        assert_eq!(
            decode_page_with_region_at(x, y),
            blank,
            "region at ({x:#x}, {y:#x})"
        );
    }
}

#[test]
fn unknown_height_without_striping_is_invalid_data() {
    let mut page = Page::new();
    let data = make_page_info(8, 0xFFFF_FFFF, false, 0);
    assert!(matches!(
        page.parse_info(1, &data),
        Err(Jbig2Error::InvalidData(_))
    ));
}

pub(super) const STRIPES_OF_4: u16 = 0x8004;

fn decoded_size(segments: &[Vec<u8>]) -> (u32, u32) {
    let pages = decode_embedded(&embedded(segments)).unwrap();
    assert_eq!(pages.len(), 1);
    (pages[0].width, pages[0].height)
}

#[test]
fn unknown_height_is_one_past_the_last_end_row() {
    let one_region_then_end_row_1 = [
        page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
        generic_region(1, 8, 2, 0, 0),
        end_of_stripe(2, 1),
        end_of_page(3),
    ];
    assert_eq!(decoded_size(&one_region_then_end_row_1), (8, 2));

    let two_stripes_and_no_region = [
        page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
        end_of_stripe(1, 3),
        end_of_stripe(2, 7),
        end_of_page(3),
    ];
    assert_eq!(decoded_size(&two_stripes_and_no_region), (8, 8));
}

#[test]
fn first_stripe_may_end_at_the_maximum_stripe_size() {
    let stream = [
        page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
        generic_region(1, 8, 1, 0, 4),
        end_of_stripe(2, 4),
        end_of_page(3),
    ];
    assert_eq!(decoded_size(&stream), (8, 5));
}

#[test]
fn rows_an_unknown_height_page_grows_by_take_the_default_pixel() {
    let mut black_page = page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4);
    let flags_at = black_page.len() - 3;
    black_page[flags_at] = 0x04;
    for stream in [
        vec![black_page.clone(), end_of_stripe(1, 3), end_of_page(2)],
        vec![
            black_page.clone(),
            generic_region(1, 8, 1, 0, 3),
            end_of_stripe(2, 3),
            end_of_page(3),
        ],
    ] {
        let pages = decode_embedded(&embedded(&stream)).unwrap();
        assert_eq!(pages[0].height, 4);
        for y in 0..3 {
            for x in 0..8 {
                assert_eq!(pages[0].get_pixel(x, y), 1, "({x}, {y})");
            }
        }
    }
}

#[test]
fn unknown_height_without_an_end_of_stripe_is_invalid_data() {
    assert!(is_invalid_data(&[
        page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
        generic_region(1, 8, 2, 0, 0),
        end_of_page(2),
    ]));
    assert!(is_invalid_data(&[
        page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
        end_of_page(1),
    ]));
}

#[test]
fn region_between_the_last_end_of_stripe_and_the_end_of_page_is_invalid_data() {
    let outside_the_page_width = 8;
    let region_info_bytes = 17;
    let halftone = [
        &region_info(32, 36, outside_the_page_width, 0),
        &annex_h_segment_data(13)[region_info_bytes..],
    ]
    .concat();
    for (region, name) in [
        (generic_region(3, 8, 1, 0, 4), "generic"),
        (
            generic_region(3, 8, 1, outside_the_page_width, 4),
            "generic outside the page",
        ),
        (text_region_at(3, 8, 1, 4), "text"),
        (segment(3, 23, &[2], &halftone), "halftone outside the page"),
    ] {
        assert_eq!(
            decode_embedded(&embedded(&[
                page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
                end_of_stripe(1, 3),
                segment(2, 16, &[], annex_h_segment_data(12)),
                region,
                end_of_page(4),
            ]))
            .map(|pages| pages.len()),
            Err(Jbig2Error::InvalidData(
                "region segment between the last end of stripe and the end of page".into()
            )),
            "{name}"
        );
    }
}

#[test]
fn end_rows_must_increase_within_the_maximum_stripe_size() {
    for end_rows in [[3, 3], [3, 1], [3, 8], [5, 7]] {
        assert!(
            is_invalid_data(&[
                page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
                end_of_stripe(1, end_rows[0]),
                end_of_stripe(2, end_rows[1]),
                end_of_page(3),
            ]),
            "end rows {end_rows:?}"
        );
    }
    assert_eq!(
        decoded_size(&[
            page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
            end_of_stripe(1, 4),
            end_of_stripe(2, 8),
            end_of_page(3),
        ]),
        (8, 9)
    );
}

#[test]
fn end_of_stripe_outside_a_known_page_or_on_an_unstriped_page_is_invalid_data() {
    let largest_stripes = 0xFFFF;
    assert!(is_invalid_data(&[
        page_info(8, 8, largest_stripes),
        end_of_stripe(1, 8),
        end_of_page(2),
    ]));
    assert_eq!(
        decoded_size(&[
            page_info(8, 8, largest_stripes),
            end_of_stripe(1, 7),
            end_of_page(2)
        ]),
        (8, 8)
    );
    let not_striped_with_a_stripe_size = 0x7FFF;
    assert!(is_invalid_data(&[
        page_info(8, 8, not_striped_with_a_stripe_size),
        end_of_stripe(1, 3),
        end_of_page(2),
    ]));
}

#[test]
fn region_after_an_end_of_stripe_must_lie_below_its_end_row() {
    for known in [8, UNKNOWN_HEIGHT] {
        assert!(
            is_invalid_data(&[
                page_info(8, known, STRIPES_OF_4),
                end_of_stripe(1, 3),
                generic_region(2, 8, 2, 0, 3),
                end_of_stripe(3, 7),
                end_of_page(4),
            ]),
            "height {known:#x}"
        );
        assert_eq!(
            decoded_size(&[
                page_info(8, known, STRIPES_OF_4),
                end_of_stripe(1, 3),
                generic_region(2, 8, 2, 0, 4),
                end_of_stripe(3, 7),
                end_of_page(4),
            ]),
            (8, 8),
            "height {known:#x}"
        );
    }
}

#[test]
fn region_before_an_end_of_stripe_must_lie_on_or_above_its_end_row() {
    for known in [8, UNKNOWN_HEIGHT] {
        assert!(
            is_invalid_data(&[
                page_info(8, known, STRIPES_OF_4),
                generic_region(1, 8, 2, 0, 3),
                end_of_stripe(2, 3),
                end_of_page(3),
            ]),
            "height {known:#x}"
        );
    }
}

#[test]
fn region_below_the_stripe_an_unknown_height_page_can_reach_is_refused_before_the_page_grows() {
    let row_bytes = 0x1_0000 / 8;
    let five_rows_and_the_region = 5 * row_bytes + 1;
    let one_row_past_the_first_stripe = 5;
    let stream = embedded(&[
        page_info(0x1_0000, UNKNOWN_HEIGHT, STRIPES_OF_4),
        generic_region(1, 8, 1, 0, one_row_past_the_first_stripe),
        end_of_stripe(2, 4),
        end_of_page(3),
    ]);
    assert!(matches!(
        decode_embedded_with_limit(&stream, five_rows_and_the_region),
        Err(Jbig2Error::InvalidData(_))
    ));
}

#[test]
fn region_below_the_stripe_an_unknown_height_page_can_reach_is_invalid_data() {
    assert!(is_invalid_data(&[
        page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
        generic_region(1, 8, 2, 0, 4),
        end_of_stripe(2, 4),
        end_of_page(3),
    ]));
    assert!(is_invalid_data(&[
        page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
        end_of_stripe(1, 3),
        generic_region(2, 8, 1, 0, 8),
        end_of_stripe(3, 7),
        end_of_page(4),
    ]));
}

#[test]
fn rows_a_region_does_not_reach_on_the_page_do_not_count_against_stripes() {
    let below_the_page = 8;
    assert_eq!(
        decoded_size(&[
            page_info(8, 8, STRIPES_OF_4),
            generic_region(1, 8, 2, 0, below_the_page),
            end_of_stripe(2, 3),
            end_of_page(3),
        ]),
        (8, 8)
    );
    let right_of_the_page = 8;
    assert_eq!(
        decoded_size(&[
            page_info(8, 8, STRIPES_OF_4),
            end_of_stripe(1, 3),
            generic_region(2, 8, 2, right_of_the_page, 0),
            end_of_page(3),
        ]),
        (8, 8)
    );
    assert_eq!(
        decoded_size(&[
            page_info(8, 8, STRIPES_OF_4),
            end_of_stripe(1, 3),
            generic_region(2, 8, 8, 0, 4),
            end_of_page(3),
        ]),
        (8, 8)
    );
    assert_eq!(
        decoded_size(&[
            page_info(8, 8, STRIPES_OF_4),
            end_of_stripe(1, 3),
            generic_region(2, 8, 8, 0, 4),
            end_of_stripe(3, 7),
            end_of_page(4),
        ]),
        (8, 8)
    );
}

fn unknown_height_page_with_rows_10_to_14_drawn() -> Page {
    use crate::image::{ComposeOp, Jbig2Image};

    let mut page = Page::new();
    page.parse_info(1, &make_page_info(8, UNKNOWN_HEIGHT, true, 16))
        .unwrap();
    let mut src = Jbig2Image::new(8, 5);
    src.clear(1);
    page.add_result(&src, 0, 10, ComposeOp::Or).unwrap();
    assert_eq!(page.image.as_ref().unwrap().height, 15);
    page
}

fn assert_left_open_with_its_rows(page: &Page) {
    assert_eq!(page.state, PageState::New);
    assert_eq!(page.height, UNKNOWN_HEIGHT);
    let image = page.image.as_ref().unwrap();
    assert_eq!(image.height, 15);
    assert_eq!(image.get_pixel(0, 12), 1);
}

#[test]
fn completing_an_unknown_height_page_without_an_end_row_is_invalid_data() {
    use crate::budget::Budget;

    let mut page = unknown_height_page_with_rows_10_to_14_drawn();
    assert!(matches!(
        page.try_complete(&mut Budget::unlimited()),
        Err(Jbig2Error::InvalidData(_))
    ));
    assert_left_open_with_its_rows(&page);

    let mut nothing_drawn = Page::new();
    nothing_drawn
        .parse_info(1, &make_page_info(8, UNKNOWN_HEIGHT, true, 16))
        .unwrap();
    assert!(matches!(
        nothing_drawn.try_complete(&mut Budget::unlimited()),
        Err(Jbig2Error::InvalidData(_))
    ));
    assert_eq!(nothing_drawn.state, PageState::New);
    assert_eq!(nothing_drawn.height, UNKNOWN_HEIGHT);
}

#[test]
fn completing_an_unknown_height_page_above_a_drawn_row_is_invalid_data() {
    use crate::budget::Budget;

    let mut page = unknown_height_page_with_rows_10_to_14_drawn();
    page.set_end_row(13);
    assert!(matches!(
        page.try_complete(&mut Budget::unlimited()),
        Err(Jbig2Error::InvalidData(_))
    ));
    assert_left_open_with_its_rows(&page);

    page.set_end_row(14);
    page.try_complete(&mut Budget::unlimited()).unwrap();
    assert_eq!(page.height, 15);
    assert_eq!(page.state, PageState::Complete);
}

#[test]
#[should_panic(expected = "rows drawn below its last end row")]
fn complete_does_not_cut_drawn_rows() {
    let mut page = unknown_height_page_with_rows_10_to_14_drawn();
    page.set_end_row(13);
    page.complete();
}

#[test]
fn end_of_stripe_whose_data_is_not_one_four_byte_value_is_invalid_data() {
    for data in [&[0u8, 0, 3][..], &[0, 0, 0, 3, 0][..]] {
        assert!(
            is_invalid_data(&[
                page_info(8, UNKNOWN_HEIGHT, STRIPES_OF_4),
                segment(1, 50, &[], data),
                end_of_page(2),
            ]),
            "{} data bytes",
            data.len()
        );
    }
}
