use crate::error::Jbig2Error;
use crate::halftone::{
    decode_halftone_region, HalftoneRegionParams, PatternDict, PatternDictParams,
};
use crate::image::{ComposeOp, Jbig2Image};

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

fn grid(hgw: u32, hgh: u32) -> HalftoneRegionParams {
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
