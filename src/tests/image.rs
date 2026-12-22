use super::generic::{random_image, Rng};
use crate::image::{ComposeOp, Jbig2Image};
use crate::work::steps_of;

// --- Step 1.2: 비트맵 기본 ---

#[test]
fn new_dimensions() {
    let img = Jbig2Image::new(17, 5);
    assert_eq!(img.width, 17);
    assert_eq!(img.height, 5);
    // stride = ceil(17/8) = 3
    assert_eq!(img.stride, 3);
    assert_eq!(img.data.len(), 15); // 3 * 5
                                    // 초기값 0 (흰색)
    assert!(img.data.iter().all(|&b| b == 0));
}

#[test]
fn get_set_pixel() {
    let mut img = Jbig2Image::new(16, 4);

    // 초기값은 0
    assert_eq!(img.get_pixel(0, 0), 0);
    assert_eq!(img.get_pixel(15, 3), 0);

    // 설정
    img.set_pixel(0, 0, 1);
    assert_eq!(img.get_pixel(0, 0), 1);

    img.set_pixel(7, 0, 1);
    assert_eq!(img.get_pixel(7, 0), 1);
    // 같은 바이트 내 다른 비트는 영향 없음
    assert_eq!(img.get_pixel(6, 0), 0);

    img.set_pixel(15, 3, 1);
    assert_eq!(img.get_pixel(15, 3), 1);

    // 끄기
    img.set_pixel(0, 0, 0);
    assert_eq!(img.get_pixel(0, 0), 0);
}

#[test]
fn clear_white() {
    let mut img = Jbig2Image::new(8, 2);
    img.set_pixel(3, 1, 1);
    img.clear(0);
    assert_eq!(img.get_pixel(3, 1), 0);
    assert!(img.data.iter().all(|&b| b == 0));
}

#[test]
fn clear_black() {
    let mut img = Jbig2Image::new(8, 2);
    img.clear(1);
    assert_eq!(img.get_pixel(0, 0), 1);
    assert_eq!(img.get_pixel(7, 1), 1);
    assert!(img.data.iter().all(|&b| b == 0xFF));
}

#[test]
fn out_of_bounds() {
    let mut img = Jbig2Image::new(8, 4);
    // 범위 밖 읽기 → 0
    assert_eq!(img.get_pixel(8, 0), 0);
    assert_eq!(img.get_pixel(0, 4), 0);
    assert_eq!(img.get_pixel(100, 100), 0);

    // 범위 밖 쓰기 → 무시 (패닉 안 함)
    img.set_pixel(8, 0, 1);
    img.set_pixel(0, 4, 1);
    img.set_pixel(100, 100, 1);
}

// --- Step 1.3: 합성 연산 ---

/// 8x1 테스트 패턴을 만드는 헬퍼
fn make_pattern(bits: u8) -> Jbig2Image {
    let mut img = Jbig2Image::new(8, 1);
    img.data[0] = bits;
    img
}

#[test]
fn compose_or() {
    let mut dst = make_pattern(0b1010_0000);
    let src = make_pattern(0b1100_0000);
    dst.compose(&src, 0, 0, ComposeOp::Or).unwrap();
    assert_eq!(dst.data[0], 0b1110_0000);
}

#[test]
fn compose_and() {
    let mut dst = make_pattern(0b1010_0000);
    let src = make_pattern(0b1100_0000);
    dst.compose(&src, 0, 0, ComposeOp::And).unwrap();
    assert_eq!(dst.data[0], 0b1000_0000);
}

#[test]
fn compose_xor() {
    let mut dst = make_pattern(0b1010_0000);
    let src = make_pattern(0b1100_0000);
    dst.compose(&src, 0, 0, ComposeOp::Xor).unwrap();
    assert_eq!(dst.data[0], 0b0110_0000);
}

#[test]
fn compose_xnor() {
    let mut dst = make_pattern(0b1010_0000);
    let src = make_pattern(0b1100_0000);
    dst.compose(&src, 0, 0, ComposeOp::Xnor).unwrap();
    // XNOR: ~(d ^ s) → bits that are same = 1
    // d=1010, s=1100 → xor=0110 → xnor=1001
    assert_eq!(dst.data[0] & 0xF0, 0b1001_0000);
}

#[test]
fn compose_replace() {
    let mut dst = make_pattern(0b1111_0000);
    let src = make_pattern(0b1010_0000);
    dst.compose(&src, 0, 0, ComposeOp::Replace).unwrap();
    assert_eq!(dst.data[0], 0b1010_0000);
}

#[test]
fn compose_offset() {
    // 4x2 dst, 2x1 src → src를 (2,1)에 OR
    let mut dst = Jbig2Image::new(4, 2);
    let mut src = Jbig2Image::new(2, 1);
    src.set_pixel(0, 0, 1);
    src.set_pixel(1, 0, 1);

    dst.compose(&src, 2, 1, ComposeOp::Or).unwrap();

    // (2,1)과 (3,1)이 1이어야 함
    assert_eq!(dst.get_pixel(2, 1), 1);
    assert_eq!(dst.get_pixel(3, 1), 1);
    // 나머지는 0
    assert_eq!(dst.get_pixel(0, 0), 0);
    assert_eq!(dst.get_pixel(1, 0), 0);
    assert_eq!(dst.get_pixel(0, 1), 0);
    assert_eq!(dst.get_pixel(1, 1), 0);
}

#[test]
fn compose_clipping() {
    // src가 dst 바깥으로 삐져나가도 패닉 없이 클리핑
    let mut dst = Jbig2Image::new(4, 4);
    let mut src = Jbig2Image::new(4, 4);
    src.clear(1);

    // 오른쪽 아래로 밀어서 일부만 겹침
    dst.compose(&src, 2, 2, ComposeOp::Or).unwrap();
    assert_eq!(dst.get_pixel(2, 2), 1);
    assert_eq!(dst.get_pixel(3, 3), 1);
    assert_eq!(dst.get_pixel(1, 1), 0);

    // 음수 오프셋 (왼쪽 위로 밀기)
    let mut dst2 = Jbig2Image::new(4, 4);
    dst2.compose(&src, -2, -2, ComposeOp::Or).unwrap();
    assert_eq!(dst2.get_pixel(0, 0), 1);
    assert_eq!(dst2.get_pixel(1, 1), 1);
    assert_eq!(dst2.get_pixel(2, 0), 0); // src의 (4,2) → 범위밖
}

#[test]
fn compose_no_overlap() {
    // 완전히 바깥 → 아무 변화 없음
    let mut dst = Jbig2Image::new(4, 4);
    let mut src = Jbig2Image::new(2, 2);
    src.clear(1);

    dst.compose(&src, 10, 10, ComposeOp::Or).unwrap();
    assert!(dst.data.iter().all(|&b| b == 0));

    dst.compose(&src, -10, -10, ComposeOp::Or).unwrap();
    assert!(dst.data.iter().all(|&b| b == 0));
}

pub(super) fn black(width: u32, height: u32) -> Jbig2Image {
    let mut img = Jbig2Image::new(width, height);
    img.clear(1);
    img
}

fn black_pixels(img: &Jbig2Image) -> Vec<(u32, u32)> {
    (0..img.height)
        .flat_map(|y| (0..img.width).map(move |x| (x, y)))
        .filter(|&(x, y)| img.get_pixel(x, y) == 1)
        .collect()
}

#[test]
fn compose_at_extreme_offsets_leaves_dst_untouched() {
    let src = black(4, 4);
    let offsets = [
        i64::MIN,
        i64::from(i32::MIN),
        -4,
        4,
        i64::from(i32::MAX) + 1,
        i64::from(u32::MAX),
        i64::MAX,
    ];
    for &dx in &offsets {
        for &dy in &[0, dx] {
            let mut dst = Jbig2Image::new(4, 4);
            dst.compose(&src, dx, dy, ComposeOp::Or).unwrap();
            assert_eq!(black_pixels(&dst), [], "offset ({dx}, {dy})");
            let mut dst = Jbig2Image::new(4, 4);
            dst.compose(&src, dy, dx, ComposeOp::Or).unwrap();
            assert_eq!(black_pixels(&dst), [], "offset ({dy}, {dx})");
        }
    }
}

#[test]
fn compose_overlapping_one_pixel_at_each_corner() {
    let src = black(4, 4);
    for (dx, dy, pixel) in [
        (-3, -3, (0, 0)),
        (3, -3, (3, 0)),
        (-3, 3, (0, 3)),
        (3, 3, (3, 3)),
    ] {
        let mut dst = Jbig2Image::new(4, 4);
        dst.compose(&src, dx, dy, ComposeOp::Or).unwrap();
        assert_eq!(black_pixels(&dst), [pixel], "offset ({dx}, {dy})");
    }
}

#[test]
fn compose_src_larger_than_dst_covers_dst() {
    let src = black(8, 8);
    let mut dst = Jbig2Image::new(4, 4);
    dst.compose(&src, -2, -2, ComposeOp::Or).unwrap();
    assert_eq!(black_pixels(&dst).len(), 16);
}

const OPERATORS: [ComposeOp; 5] = [
    ComposeOp::Or,
    ComposeOp::And,
    ComposeOp::Xor,
    ComposeOp::Xnor,
    ComposeOp::Replace,
];

fn composed_pixel_by_pixel(
    dst: &Jbig2Image,
    src: &Jbig2Image,
    (dx, dy): (i64, i64),
    op: ComposeOp,
) -> Vec<u8> {
    let mut expected = dst.clone();
    for y in 0..src.height {
        for x in 0..src.width {
            let at = (i64::from(x) + dx, i64::from(y) + dy);
            let (Ok(at_x), Ok(at_y)) = (u32::try_from(at.0), u32::try_from(at.1)) else {
                continue;
            };
            let (d, s) = (dst.get_pixel(at_x, at_y), src.get_pixel(x, y));
            let combined = match op {
                ComposeOp::Or => d | s,
                ComposeOp::And => d & s,
                ComposeOp::Xor => d ^ s,
                ComposeOp::Xnor => u8::from(d == s),
                ComposeOp::Replace => s,
            };
            expected.set_pixel(at_x, at_y, combined);
        }
    }
    expected.data
}

fn image_with_random_padding(rng: &mut Rng, width: u32, height: u32) -> Jbig2Image {
    let mut image = random_image(rng, width, height);
    if width % 8 != 0 {
        let padding = 0xFF >> (width % 8);
        for row in image.data.chunks_mut(image.stride as usize) {
            *row.last_mut().unwrap() |= padding & rng.below(256) as u8;
        }
    }
    image
}

#[test]
fn compose_combines_each_pixel_of_the_overlap_and_no_other_bit() {
    let mut rng = Rng(0x24);
    for case in 0..20_000 {
        let [dst_width, src_width] = [(); 2].map(|()| 1 + rng.below(40) as u32);
        let [dst_height, src_height] = [(); 2].map(|()| 1 + rng.below(4) as u32);
        let dst = image_with_random_padding(&mut rng, dst_width, dst_height);
        let src = image_with_random_padding(&mut rng, src_width, src_height);
        let dx = rng.below(u64::from(dst_width + src_width) + 1) as i64 - i64::from(src_width);
        let dy = rng.below(u64::from(dst_height + src_height) + 1) as i64 - i64::from(src_height);
        for op in OPERATORS {
            let mut composed = dst.clone();
            composed.compose(&src, dx, dy, op).unwrap();
            assert_eq!(
                composed.data,
                composed_pixel_by_pixel(&dst, &src, (dx, dy), op),
                "case {case}: {src_width}x{src_height} onto {dst_width}x{dst_height} \
                 at ({dx}, {dy}), {op:?}"
            );
        }
    }
}

#[test]
fn compose_works_on_bytes() {
    let src = black(1024, 100);
    let mut dst = Jbig2Image::new(2048, 100);
    let ((), steps) = steps_of(|| dst.compose(&src, 3, 0, ComposeOp::Or).unwrap());
    let bytes_a_row_reaches = 129;
    assert_eq!(steps, 100 * bytes_a_row_reaches);
}
