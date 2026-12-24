use super::mmr::{annex_h_segment_data, pack};
use crate::huffman::*;

// --- Step 3.1: 테이블 빌드 ---

#[test]
fn build_standard_table_a() {
    let table = build_standard_table(0).unwrap(); // Table A
    assert_eq!(table.codes.lenmax, 3);
}

#[test]
fn build_with_oob() {
    // Table B has HTOOB=true
    let table = build_standard_table(1).unwrap();
    assert_eq!(table.codes.lenmax, 6);
}

#[test]
fn all_standard_tables_valid() {
    for i in 0..15 {
        let result = build_standard_table(i);
        assert!(
            result.is_ok(),
            "standard table {i} failed to build: {:?}",
            result.err()
        );
    }
}

// --- Step 3.2: 허프만 디코딩 ---

#[test]
fn decode_table_a_values() {
    // Table A: PREFLEN=1,RANGELEN=4,RANGELOW=0 → code "0" + 4 bits
    // Encode: bit 0 (prefix for first line) + 4 bits value = 0b0_0101 = value 5
    // Byte: 0b0_0101_000 = 0x28
    let data = [0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let table = build_standard_table(0).unwrap();
    let mut hs = HuffmanState::new(&data);

    let (val, oob) = hs.get(&table).unwrap();
    assert!(!oob);
    assert_eq!(val, 5); // RANGELOW=0 + offset=5
}

#[test]
fn decode_table_a_second_line() {
    // Table A line 2: PREFLEN=2, RANGELEN=8, RANGELOW=16
    // Code "10" + 8 bits for offset
    // "10" + "00000011" = value 16 + 3 = 19
    // Bits: 10_00000011_000000... = 0x80 0xC0
    let data = [0x80, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let table = build_standard_table(0).unwrap();
    let mut hs = HuffmanState::new(&data);

    let (val, oob) = hs.get(&table).unwrap();
    assert!(!oob);
    assert_eq!(val, 19); // 16 + 3
}

#[test]
fn decode_oob_signal() {
    // Table B (HTOOB=true): OOB line has PREFLEN=6
    // Build table and decode an OOB code
    let table = build_standard_table(1).unwrap(); // Table B

    // Table B codes:
    //   PREFLEN=1: code 0 → value 0
    //   PREFLEN=2: code 10 → value 1
    //   PREFLEN=3: code 110 → value 2
    //   PREFLEN=4: code 1110 + 3bits → 3..10
    //   PREFLEN=5: code 11110 + 6bits → 11..74
    //   PREFLEN=0: low (unused in prefix)
    //   PREFLEN=6: high code 111110 + 32bits → 75+
    //   PREFLEN=6: OOB code 111111

    // First decode value 0: bit "0" → 0x00...
    let data0 = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut hs = HuffmanState::new(&data0);
    let (val, oob) = hs.get(&table).unwrap();
    assert_eq!(val, 0);
    assert!(!oob);

    // Decode value 1: bits "10" → 0x80...
    let data1 = [0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut hs = HuffmanState::new(&data1);
    let (val, oob) = hs.get(&table).unwrap();
    assert_eq!(val, 1);
    assert!(!oob);
}

#[test]
fn decode_multiple_values() {
    // Table N (B.14) — simple small-range table, no OOB
    // N: {3,0,-2}, {3,0,-1}, {1,0,0}, {3,0,1}, {3,0,2}, low, high
    // Codes: 0→0, 100→-2, 101→-1, 110→1, 111→2
    let table = build_standard_table(13).unwrap(); // Table N (index 13)

    // Encode: 0 (=0), 100 (-2), 101 (-1)
    // Bits: 0_100_101_0 = 0x4A, pad
    let data = [0x4A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut hs = HuffmanState::new(&data);

    let (v1, _) = hs.get(&table).unwrap();
    assert_eq!(v1, 0);

    let (v2, _) = hs.get(&table).unwrap();
    assert_eq!(v2, -2);

    let (v3, _) = hs.get(&table).unwrap();
    assert_eq!(v3, -1);
}

// --- Step 3.3: 표준 테이블 검증 ---

#[test]
fn table_b1_known_values() {
    // Table A (B.1): first line PREFLEN=1,RANGELEN=4,RANGELOW=0
    assert_eq!(TABLE_A[0].preflen, 1);
    assert_eq!(TABLE_A[0].rangelen, 4);
    assert_eq!(TABLE_A[0].rangelow, 0);
    // Last line (high)
    assert_eq!(TABLE_A[4].preflen, 3);
    assert_eq!(TABLE_A[4].rangelen, 32);
    assert_eq!(TABLE_A[4].rangelow, 65808);
}

#[test]
fn table_b4_known_values() {
    // Table D (B.4)
    assert_eq!(TABLE_D[0].preflen, 1);
    assert_eq!(TABLE_D[0].rangelen, 0);
    assert_eq!(TABLE_D[0].rangelow, 1);
    assert_eq!(TABLE_D.len(), 7);
}

#[test]
fn standard_table_line_counts() {
    assert_eq!(TABLE_A.len(), 5);
    assert_eq!(TABLE_B.len(), 8);
    assert_eq!(TABLE_C.len(), 9);
    assert_eq!(TABLE_D.len(), 7);
    assert_eq!(TABLE_E.len(), 8);
    assert_eq!(TABLE_F.len(), 14);
    assert_eq!(TABLE_G.len(), 15);
    assert_eq!(TABLE_H.len(), 21);
    assert_eq!(TABLE_I.len(), 22);
    assert_eq!(TABLE_J.len(), 21);
    assert_eq!(TABLE_K.len(), 14);
    assert_eq!(TABLE_L.len(), 14);
    assert_eq!(TABLE_M.len(), 14);
    assert_eq!(TABLE_N.len(), 7);
    assert_eq!(TABLE_O.len(), 13);
}

// --- Step 3.4: 사용자 정의 테이블 ---

#[test]
fn parse_user_table_basic() {
    // Construct a minimal user table segment:
    // flags: HTOOB=0, HTPS=1 (bits 1-3 = 0 → HTPS=1), HTRS=1 (bits 4-6 = 0 → HTRS=1)
    // HTLOW = 0 (4 bytes BE)
    // HTHIGH = 4 (4 bytes BE)
    // Then line data: for each line we need HTPS=1 bit for PREFLEN, HTRS=1 bit for RANGELEN
    // CURRANGELOW starts at 0, goes until >= 4
    //   Line 0: PREFLEN=1, RANGELEN=1 → CURRANGELOW=0, next CURRANGELOW=0+2=2
    //   Line 1: PREFLEN=1, RANGELEN=1 → CURRANGELOW=2, next CURRANGELOW=2+2=4 → done
    //   Lower: PREFLEN=1
    //   Upper: PREFLEN=1
    // Bits: 1,1, 1,1, 1, 1 = 0b111111_00 = 0xFC
    let mut data = vec![0u8; 11];
    data[0] = 0x00; // flags: HTOOB=0, HTPS=1, HTRS=1
                    // HTLOW = 0
    data[1] = 0;
    data[2] = 0;
    data[3] = 0;
    data[4] = 0;
    // HTHIGH = 4
    data[5] = 0;
    data[6] = 0;
    data[7] = 0;
    data[8] = 4;
    // line data
    data[9] = 0xFC; // 111111_00
    data.push(0x00);

    let params = parse_user_table(&data).unwrap();
    assert!(!params.htoob);
    // 2 normal lines + lower + upper = 4
    assert_eq!(params.lines.len(), 4);
    assert_eq!(params.lines[0].rangelow, 0);
    assert_eq!(params.lines[1].rangelow, 2);
}

#[test]
fn parse_user_table_with_oob() {
    let mut data = vec![0u8; 11];
    data[0] = 0x01; // HTOOB=1, HTPS=1, HTRS=1
                    // HTLOW = 0, HTHIGH = 2
    data[5] = 0;
    data[6] = 0;
    data[7] = 0;
    data[8] = 2;
    // Line: PREFLEN=1, RANGELEN=1 → CURRANGELOW=0, next=2 → done
    // Lower: PREFLEN=1, Upper: PREFLEN=1, OOB: PREFLEN=1
    // Bits: 1,1, 1, 1, 1 = 0b11111_000 = 0xF8
    data[9] = 0xF8;
    data.push(0x00);

    let params = parse_user_table(&data).unwrap();
    assert!(params.htoob);
    // 1 normal + lower + upper + OOB = 4
    assert_eq!(params.lines.len(), 4);
}

// --- HuffmanState extras ---

#[test]
fn get_bits_basic() {
    let data = [0xAB, 0xCD, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut hs = HuffmanState::new(&data);

    let v = hs.get_bits(8);
    assert_eq!(v, 0xAB);

    let v = hs.get_bits(4);
    assert_eq!(v, 0xC);
}

#[test]
fn align_boundary() {
    let data = [0xFF, 0xAB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut hs = HuffmanState::new(&data);

    hs.get_bits(3); // read 3 bits
    hs.align(); // skip remaining 5 bits
    let v = hs.get_bits(8);
    assert_eq!(v, 0xAB);
}

#[derive(Clone, Copy)]
enum Row {
    Range(&'static str, i64, i64),
    Lower(&'static str, i64),
    Upper(&'static str, i64),
    Oob(&'static str),
}
use Row::*;

const ANNEX_B: [(char, bool, &[Row]); 15] = [
    (
        'A',
        false,
        &[
            Range("0", 0, 15),
            Range("10", 16, 271),
            Range("110", 272, 65807),
            Upper("111", 65808),
        ],
    ),
    (
        'B',
        true,
        &[
            Range("0", 0, 0),
            Range("10", 1, 1),
            Range("110", 2, 2),
            Range("1110", 3, 10),
            Range("11110", 11, 74),
            Upper("111110", 75),
            Oob("111111"),
        ],
    ),
    (
        'C',
        true,
        &[
            Range("11111110", -256, -1),
            Range("0", 0, 0),
            Range("10", 1, 1),
            Range("110", 2, 2),
            Range("1110", 3, 10),
            Range("11110", 11, 74),
            Lower("11111111", -257),
            Upper("1111110", 75),
            Oob("111110"),
        ],
    ),
    (
        'D',
        false,
        &[
            Range("0", 1, 1),
            Range("10", 2, 2),
            Range("110", 3, 3),
            Range("1110", 4, 11),
            Range("11110", 12, 75),
            Upper("11111", 76),
        ],
    ),
    (
        'E',
        false,
        &[
            Range("1111110", -255, 0),
            Range("0", 1, 1),
            Range("10", 2, 2),
            Range("110", 3, 3),
            Range("1110", 4, 11),
            Range("11110", 12, 75),
            Lower("1111111", -256),
            Upper("111110", 76),
        ],
    ),
    (
        'F',
        false,
        &[
            Range("11100", -2048, -1025),
            Range("1000", -1024, -513),
            Range("1001", -512, -257),
            Range("1010", -256, -129),
            Range("11101", -128, -65),
            Range("11110", -64, -33),
            Range("1011", -32, -1),
            Range("00", 0, 127),
            Range("010", 128, 255),
            Range("011", 256, 511),
            Range("1100", 512, 1023),
            Range("1101", 1024, 2047),
            Lower("111110", -2049),
            Upper("111111", 2048),
        ],
    ),
    (
        'G',
        false,
        &[
            Range("1000", -1024, -513),
            Range("000", -512, -257),
            Range("1001", -256, -129),
            Range("11010", -128, -65),
            Range("11011", -64, -33),
            Range("1010", -32, -1),
            Range("1011", 0, 31),
            Range("11100", 32, 63),
            Range("11101", 64, 127),
            Range("1100", 128, 255),
            Range("001", 256, 511),
            Range("010", 512, 1023),
            Range("011", 1024, 2047),
            Lower("11110", -1025),
            Upper("11111", 2048),
        ],
    ),
    (
        'H',
        true,
        &[
            Range("11111100", -15, -8),
            Range("111111100", -7, -6),
            Range("11111101", -5, -4),
            Range("111111101", -3, -3),
            Range("1111100", -2, -2),
            Range("1010", -1, -1),
            Range("00", 0, 1),
            Range("11010", 2, 2),
            Range("111010", 3, 3),
            Range("100", 4, 19),
            Range("111011", 20, 21),
            Range("1011", 22, 37),
            Range("1100", 38, 69),
            Range("11011", 70, 133),
            Range("11100", 134, 261),
            Range("111100", 262, 389),
            Range("1111101", 390, 645),
            Range("111101", 646, 1669),
            Lower("111111110", -16),
            Upper("111111111", 1670),
            Oob("01"),
        ],
    ),
    (
        'I',
        true,
        &[
            Range("11111100", -31, -16),
            Range("111111100", -15, -12),
            Range("11111101", -11, -8),
            Range("111111101", -7, -6),
            Range("1111100", -5, -4),
            Range("1010", -3, -2),
            Range("010", -1, 0),
            Range("011", 1, 2),
            Range("11010", 3, 4),
            Range("111010", 5, 6),
            Range("100", 7, 38),
            Range("111011", 39, 42),
            Range("1011", 43, 74),
            Range("1100", 75, 138),
            Range("11011", 139, 266),
            Range("11100", 267, 522),
            Range("111100", 523, 778),
            Range("1111101", 779, 1290),
            Range("111101", 1291, 3338),
            Lower("111111110", -32),
            Upper("111111111", 3339),
            Oob("00"),
        ],
    ),
    (
        'J',
        true,
        &[
            Range("1111010", -21, -6),
            Range("11111100", -5, -5),
            Range("1111011", -4, -4),
            Range("11000", -3, -3),
            Range("00", -2, 1),
            Range("11001", 2, 2),
            Range("110110", 3, 3),
            Range("1111100", 4, 4),
            Range("11111101", 5, 5),
            Range("01", 6, 69),
            Range("11010", 70, 101),
            Range("110111", 102, 133),
            Range("111000", 134, 197),
            Range("111001", 198, 325),
            Range("111010", 326, 581),
            Range("111011", 582, 1093),
            Range("111100", 1094, 2117),
            Range("1111101", 2118, 4165),
            Lower("11111110", -22),
            Upper("11111111", 4166),
            Oob("10"),
        ],
    ),
    (
        'K',
        false,
        &[
            Range("0", 1, 1),
            Range("10", 2, 3),
            Range("1100", 4, 4),
            Range("1101", 5, 6),
            Range("11100", 7, 8),
            Range("11101", 9, 12),
            Range("111100", 13, 16),
            Range("1111010", 17, 20),
            Range("1111011", 21, 28),
            Range("1111100", 29, 44),
            Range("1111101", 45, 76),
            Range("1111110", 77, 140),
            Upper("1111111", 141),
        ],
    ),
    (
        'L',
        false,
        &[
            Range("0", 1, 1),
            Range("10", 2, 2),
            Range("110", 3, 4),
            Range("11100", 5, 5),
            Range("11101", 6, 7),
            Range("111100", 8, 9),
            Range("1111010", 10, 10),
            Range("1111011", 11, 12),
            Range("1111100", 13, 16),
            Range("1111101", 17, 24),
            Range("1111110", 25, 40),
            Range("11111110", 41, 72),
            Upper("11111111", 73),
        ],
    ),
    (
        'M',
        false,
        &[
            Range("0", 1, 1),
            Range("100", 2, 2),
            Range("1100", 3, 3),
            Range("11100", 4, 4),
            Range("1101", 5, 6),
            Range("101", 7, 14),
            Range("111010", 15, 16),
            Range("111011", 17, 20),
            Range("111100", 21, 28),
            Range("111101", 29, 44),
            Range("111110", 45, 76),
            Range("1111110", 77, 140),
            Upper("1111111", 141),
        ],
    ),
    (
        'N',
        false,
        &[
            Range("100", -2, -2),
            Range("101", -1, -1),
            Range("0", 0, 0),
            Range("110", 1, 1),
            Range("111", 2, 2),
        ],
    ),
    (
        'O',
        false,
        &[
            Range("1111100", -24, -9),
            Range("111100", -8, -5),
            Range("11100", -4, -3),
            Range("1100", -2, -2),
            Range("100", -1, -1),
            Range("0", 0, 0),
            Range("101", 1, 1),
            Range("1101", 2, 2),
            Range("11101", 3, 4),
            Range("111101", 5, 8),
            Range("1111101", 9, 24),
            Lower("1111110", -25),
            Upper("1111111", 25),
        ],
    ),
];

fn offset_bits(value: u64, len: u32) -> String {
    (0..len)
        .rev()
        .map(|i| if value >> i & 1 == 1 { '1' } else { '0' })
        .collect()
}

pub(super) fn range_line(code: &str, offset: u64) -> String {
    format!("{code}{}", offset_bits(offset, 32))
}

pub(super) fn table_b1_below_16(value: usize) -> String {
    assert!(value < 16);
    format!("0{}", offset_bits(value as u64, 4))
}

#[test]
fn standard_tables_decode_every_line_as_annex_b_prints_it() {
    for (index, (name, htoob, rows)) in ANNEX_B.iter().enumerate() {
        assert_eq!(STANDARD_TABLE_HTOOB[index], *htoob, "table {name}");
        let used = STANDARD_TABLES[index]
            .iter()
            .filter(|line| line.preflen > 0)
            .count();
        assert_eq!(used, rows.len(), "table {name}");
        let table = build_standard_table(index).unwrap();
        for row in rows.iter() {
            let (stream, expected) = match *row {
                Range(code, low, high) => {
                    let size = (high - low + 1) as u64;
                    assert!(size.is_power_of_two(), "table {name} {code}");
                    let len = size.trailing_zeros();
                    (
                        format!(
                            "{code}{}{code}{}",
                            offset_bits(0, len),
                            offset_bits(size - 1, len)
                        ),
                        [(low, false), (high, false)],
                    )
                }
                Lower(code, high) => (
                    format!("{code}{}{code}{}", offset_bits(0, 32), offset_bits(1, 32)),
                    [(high, false), (high - 1, false)],
                ),
                Upper(code, low) => (
                    format!("{code}{}{code}{}", offset_bits(0, 32), offset_bits(1, 32)),
                    [(low, false), (low + 1, false)],
                ),
                Oob(code) => (format!("{code}{code}"), [(0, true), (0, true)]),
            };
            let data = pack(&[&stream]);
            let mut hs = HuffmanState::new(&data);
            for (value, oob) in expected {
                let decoded = hs.get(&table).unwrap();
                assert_eq!(decoded, (value as i32, oob), "table {name} {stream}");
            }
            assert_eq!(hs.offset(), stream.len() / 8, "table {name} {stream}");
        }
    }
}

#[test]
fn code_table_of_annex_b_2_example_reads_as_printed() {
    let data = [
        0x42, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x10, 0x49, 0x23, 0x81, 0x80,
    ];
    let params = parse_user_table(&data).unwrap();
    assert!(!params.htoob);
    let read: Vec<_> = params
        .lines
        .iter()
        .map(|line| (line.preflen, line.rangelen, line.rangelow))
        .collect();
    assert_eq!(
        read,
        [
            (1, 4, 0),
            (2, 8, 16),
            (3, 16, 272),
            (0, 32, -1),
            (3, 32, 65808)
        ]
    );
    let table = build_table(&params).unwrap();
    let stream = format!(
        "0{}10{}110{}111{}",
        offset_bits(15, 4),
        offset_bits(255, 8),
        offset_bits(0, 16),
        offset_bits(7, 32)
    );
    let data = pack(&[&stream]);
    let mut hs = HuffmanState::new(&data);
    for value in [15, 271, 272, 65815] {
        assert_eq!(hs.get(&table).unwrap(), (value, false));
    }
}

fn is_invalid<T: core::fmt::Debug>(result: crate::error::Result<T>) -> bool {
    matches!(result, Err(crate::error::Jbig2Error::InvalidData(_)))
}

#[test]
fn code_table_that_ends_inside_its_lines_is_invalid() {
    let whole = [
        0x42, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x10, 0x49, 0x23, 0x81, 0x80,
    ];
    assert!(parse_user_table(&whole).is_ok());
    assert!(is_invalid(parse_user_table(&whole[..12])));

    let mut many_lines = vec![0x00, 0, 0, 0, 0, 0x7f, 0xff, 0xff, 0xff];
    many_lines.extend_from_slice(&[0xff; 4]);
    assert!(is_invalid(parse_user_table(&many_lines)));
}

#[test]
fn code_table_line_with_range_length_past_32_is_invalid() {
    let line_of = |rangelen: u8| {
        let mut data = vec![0x70, 0, 0, 0, 0, 0x7f, 0xff, 0xff, 0xff];
        data.extend(pack(&[&format!("1{}11", offset_bits(rangelen.into(), 8))]));
        parse_user_table(&data)
    };
    assert_eq!(line_of(32).unwrap().lines[0].rangelen, 32);
    assert!(is_invalid(line_of(33)));
    assert!(is_invalid(line_of(255)));
}

fn code_table_of_1_bit_fields(low: i32, high: i32, lines: &[u8]) -> Vec<u8> {
    let mut data = vec![0x00];
    data.extend_from_slice(&low.to_be_bytes());
    data.extend_from_slice(&high.to_be_bytes());
    data.extend_from_slice(lines);
    data
}

#[test]
fn code_table_whose_highest_value_is_not_above_its_lowest_is_invalid() {
    let range = |low, high| parse_user_table(&code_table_of_1_bit_fields(low, high, &[0xff; 4]));
    assert!(range(4, 5).is_ok());
    assert!(is_invalid(range(5, 5)));
    assert!(is_invalid(range(5, 4)));
}

fn table_of(htoob: bool, lines: &[HuffmanLine]) -> crate::error::Result<HuffmanTable> {
    build_table(&HuffmanParams {
        htoob,
        lines: lines.to_vec(),
    })
}

#[test]
fn table_without_its_range_lines_is_invalid() {
    assert!(is_invalid(table_of(false, &[])));
    assert!(is_invalid(table_of(false, &[line(1, 0, 0)])));
    assert!(table_of(false, &[line(1, 0, 0), line(0, 32, -1)]).is_ok());
    assert!(is_invalid(table_of(
        true,
        &[line(1, 0, 0), line(0, 32, -1)]
    )));
    assert!(table_of(true, &[line(1, 0, 0), line(0, 32, -1), line(1, 0, 0)]).is_ok());
}

#[test]
fn table_with_range_length_past_32_is_invalid() {
    assert!(table_of(false, &[line(1, 32, 0), line(0, 32, -1), line(1, 32, 0)]).is_ok());
    assert!(is_invalid(table_of(
        false,
        &[line(1, 33, 0), line(0, 32, -1), line(1, 32, 0)]
    )));
}

#[test]
fn table_with_more_lines_than_prefix_codes_is_invalid() {
    let lines = [line(1, 0, 0), line(2, 0, 1), line(2, 0, 2)];
    assert!(table_of(false, &lines).is_ok());
    assert!(is_invalid(table_of(
        false,
        &[line(1, 0, 0), line(2, 0, 1), line(2, 0, 2), line(2, 0, 3)]
    )));
    assert!(is_invalid(table_of(
        false,
        &[line(1, 0, 0), line(1, 0, 1), line(1, 0, 2)]
    )));
}

#[test]
fn code_assigned_to_no_line_is_invalid() {
    let table = table_of(false, &[line(2, 0, 7), line(0, 32, 6), line(2, 0, 8)]).unwrap();
    let data = pack(&["0001"]);
    let mut hs = HuffmanState::new(&data);
    assert_eq!(hs.get(&table).unwrap(), (7, false));
    assert_eq!(hs.get(&table).unwrap(), (8, false));
    let data = pack(&["10"]);
    assert!(is_invalid(HuffmanState::new(&data).get(&table)));
    let data = pack(&["11"]);
    assert!(is_invalid(HuffmanState::new(&data).get(&table)));
}

#[test]
fn prefix_codes_longer_than_16_bits_decode() {
    let mut lines: Vec<_> = (1..=39).map(|len| line(len, 0, len as i32)).collect();
    lines.extend([
        line(40, 0, 40),
        line(40, 0, 41),
        line(0, 32, 0),
        line(0, 32, 42),
    ]);
    let table = table_of(false, &lines).unwrap();
    let stream = format!("{}0{}{}0", "1".repeat(38), "1".repeat(40), "1".repeat(39));
    let data = pack(&[&stream]);
    let mut hs = HuffmanState::new(&data);
    assert_eq!(hs.get(&table).unwrap(), (39, false));
    assert_eq!(hs.get(&table).unwrap(), (41, false));
    assert_eq!(hs.get(&table).unwrap(), (40, false));

    lines.remove(40);
    let table = table_of(false, &lines).unwrap();
    let data = pack(&[&"1".repeat(40)]);
    assert!(is_invalid(HuffmanState::new(&data).get(&table)));
}

#[test]
fn a_value_past_i32_is_invalid_data() {
    let (below_min, above_max) = (1 << 31, i32::MAX as u64);
    let (table_b1_htoob_0, table_b3) = (0, 2);
    let range_of_two = [line(1, 1, i32::MAX), line(0, 32, -1), line(0, 32, 0)];
    let ends_past_max = table_of(false, &range_of_two).unwrap();
    for (what, table, prefix, bits, last, value) in [
        (
            "upper range line",
            build_standard_table(table_b1_htoob_0).unwrap(),
            "111",
            32,
            above_max - 65808,
            i32::MAX,
        ),
        (
            "lower range line",
            build_standard_table(table_b3).unwrap(),
            "11111111",
            32,
            below_min - 257,
            i32::MIN,
        ),
        ("normal line", ends_past_max, "0", 1, 0, i32::MAX),
    ] {
        let get = |offset| {
            let data = pack(&[prefix, &offset_bits(offset, bits)]);
            HuffmanState::new(&data).get(&table)
        };
        assert_eq!(get(last), Ok((value, false)), "{what}");
        for past in [last + 1, (1 << bits) - 1] {
            assert!(is_invalid(get(past)), "{what}, offset {past}");
        }
    }
}

fn lower_range_value(htlow: i32, offset: u64) -> crate::error::Result<(i32, bool)> {
    let (normal_line, lower_range_line, upper_range_line) = ("10", "1", "0");
    let lines = pack(&[normal_line, lower_range_line, upper_range_line]);
    let data = code_table_of_1_bit_fields(htlow, htlow + 1, &lines);
    let table = build_table(&parse_user_table(&data).unwrap()).unwrap();
    HuffmanState::new(&pack(&[&range_line("1", offset)])).get(&table)
}

#[test]
fn the_lower_range_line_of_a_code_table_ends_at_i32_min() {
    assert_eq!(lower_range_value(-5, 0), Ok((-6, false)));
    assert_eq!(lower_range_value(i32::MIN + 1, 0), Ok((i32::MIN, false)));
    assert!(is_invalid(lower_range_value(i32::MIN + 1, 1)));
    for offset in [0, 1, 1 << 31, (1 << 32) - 1] {
        assert!(
            is_invalid(lower_range_value(i32::MIN, offset)),
            "HTLOW -2^31, offset {offset}"
        );
    }
}

#[test]
fn bits_past_the_end_read_as_zero() {
    let data = [0xAB];
    let mut hs = HuffmanState::new(&data);
    assert_eq!(hs.get_bits(0), 0);
    assert_eq!(hs.offset(), 0);
    assert_eq!(hs.get_bits(4), 0xA);
    assert_eq!(hs.get_bits(8), 0xB0);
    assert_eq!(hs.offset(), 1);
    assert_eq!(hs.get_bits(32), 0);
    assert_eq!(hs.offset(), 5);
}

#[test]
fn prefix_code_of_255_bits_decodes() {
    let lines = [
        line(1, 0, 0),
        line(255, 0, 1),
        line(0, 32, -1),
        line(0, 32, 2),
    ];
    let table = table_of(false, &lines).unwrap();
    let data = pack(&[&format!("1{}", "0".repeat(254))]);
    assert_eq!(HuffmanState::new(&data).get(&table).unwrap(), (1, false));
    let data = pack(&[&"1".repeat(255)]);
    assert!(is_invalid(HuffmanState::new(&data).get(&table)));
}

#[test]
fn code_table_with_8_bit_fields_reads() {
    let mut data = vec![0x7E, 0, 0, 0, 0, 0x7f, 0xff, 0xff, 0xff];
    data.extend_from_slice(&[1, 32, 0, 255]);
    let params = parse_user_table(&data).unwrap();
    let read: Vec<_> = params
        .lines
        .iter()
        .map(|line| (line.preflen, line.rangelen, line.rangelow))
        .collect();
    assert_eq!(read, [(1, 32, 0), (0, 32, -1), (255, 32, i32::MAX)]);
}

#[test]
fn annex_h1_huffman_decodes_as_the_worked_example_states() {
    let table = |index| build_standard_table(index).unwrap();
    let (b1, b2, b4, b6, b8, b12) = (table(0), table(1), table(3), table(5), table(7), table(11));

    let first = &annex_h_segment_data(0)[10..];
    let mut state = HuffmanState::new(first);
    assert_eq!(state.get(&b4).unwrap(), (8, false));
    assert_eq!(state.get(&b2).unwrap(), (5, false));
    assert_eq!(state.get(&b2).unwrap(), (0, true));
    assert_eq!(state.get(&b1).unwrap(), (8, false));
    state.align();
    assert_eq!(state.offset(), 4);
    let mut state = HuffmanState::new(&first[4 + 8..]);
    assert_eq!(state.get(&b1).unwrap(), (0, false));
    assert_eq!(state.get(&b1).unwrap(), (1, false));
    state.align();
    assert_eq!(4 + 8 + state.offset(), first.len());

    let second = &annex_h_segment_data(2)[10..];
    let mut state = HuffmanState::new(second);
    assert_eq!(state.get(&b4).unwrap(), (6, false));
    assert_eq!(state.get(&b2).unwrap(), (6, false));
    assert_eq!(state.get(&b2).unwrap(), (0, false));
    assert_eq!(state.get(&b2).unwrap(), (0, true));
    assert_eq!(state.get(&b1).unwrap(), (0, false));
    state.align();
    assert_eq!(state.offset(), 4);
    let mut state = HuffmanState::new(&second[4 + 12..]);
    assert_eq!(state.get(&b1).unwrap(), (0, false));
    assert_eq!(state.get(&b1).unwrap(), (2, false));
    state.align();
    assert_eq!(4 + 12 + state.offset(), second.len());

    let text = &annex_h_segment_data(3)[25..];
    let mut state = HuffmanState::new(text);
    let runcode_lines: Vec<_> = (0..35)
        .map(|runcode| line(state.get_bits(4) as u8, 0, runcode))
        .collect();
    let coded: Vec<_> = runcode_lines
        .iter()
        .filter(|l| l.preflen > 0)
        .map(|l| (l.rangelow, l.preflen))
        .collect();
    assert_eq!(coded, [(1, 1), (2, 1)]);
    let runcodes = build_table(&HuffmanParams {
        htoob: false,
        lines: runcode_lines,
    })
    .unwrap();
    let code_lengths: Vec<_> = (0..3).map(|_| state.get(&runcodes).unwrap()).collect();
    assert_eq!(code_lengths, [(2, false), (2, false), (1, false)]);
    state.align();
    assert_eq!(state.offset(), 18);
    let symbol_ids = build_table(&HuffmanParams {
        htoob: false,
        lines: vec![line(2, 0, 0), line(2, 0, 1), line(1, 0, 2)],
    })
    .unwrap();

    let mut state = HuffmanState::new(&text[18..]);
    assert_eq!(state.get(&b12).unwrap(), (1, false));
    assert_eq!(state.get(&b12).unwrap(), (2, false));
    assert_eq!(state.get(&b6).unwrap(), (0, false));
    assert_eq!(state.get_bits(2), 1);
    assert_eq!(state.get(&symbol_ids).unwrap(), (1, false));
    for (t, id) in [(1, 2), (3, 0), (1, 2), (1, 1)] {
        assert_eq!(state.get(&b8).unwrap(), (0, false));
        assert_eq!(state.get_bits(2), t);
        assert_eq!(state.get(&symbol_ids).unwrap(), (id, false));
    }
    assert_eq!(state.get(&b8).unwrap(), (0, true));
    state.align();
    assert_eq!(18 + state.offset(), text.len());
}
