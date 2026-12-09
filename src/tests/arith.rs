use crate::arith::{ArithCx, ArithState, QE_TABLE};
use crate::error::Jbig2Error;

pub(super) const TEST_STREAM: &[u8] = &[
    0x84, 0xC7, 0x3B, 0xFC, 0xE1, 0xA1, 0x43, 0x04, 0x02, 0x20, 0x00, 0x00, 0x41, 0x0D, 0xBB, 0x86,
    0xF4, 0x31, 0x7F, 0xFF, 0x88, 0xFF, 0x37, 0x47, 0x1A, 0xDB, 0x6A, 0xDF, 0xFF, 0xAC, 0x00, 0x00,
];

#[test]
fn decode_known_sequence() {
    let mut state = ArithState::new(TEST_STREAM).unwrap();
    let mut cx: ArithCx = 0;

    let mut bits = Vec::new();
    for _ in 0..256 {
        let d = state.decode(&mut cx).unwrap();
        assert!(d <= 1);
        bits.push(d);
    }

    // Verify deterministic: decode again should produce same sequence
    let mut state2 = ArithState::new(TEST_STREAM).unwrap();
    let mut cx2: ArithCx = 0;
    for (i, &expected) in bits.iter().enumerate() {
        let d = state2.decode(&mut cx2).unwrap();
        assert_eq!(d, expected, "mismatch at bit {i}");
    }
}

#[test]
fn decodes_the_t88_annex_h2_decisions() {
    assert_eq!(decode_h2_decisions(TEST_STREAM), H2_DECISIONS);
}

#[test]
fn context_adaptation() {
    // Context should change after decoding bits (MPS/LPS transitions)
    let mut state = ArithState::new(TEST_STREAM).unwrap();
    let mut cx: ArithCx = 0;

    let initial = cx;
    // Decode several bits — context must adapt
    for _ in 0..20 {
        state.decode(&mut cx).unwrap();
    }
    // After 20 bits, the context index should have moved from 0
    // (Either the index changed or the MPS bit flipped)
    assert_ne!(cx, initial, "context should adapt after decoding");
}

#[test]
fn ff_marker_handling() {
    // The test stream contains 0xFF bytes (at offset 19: 0x7F, 0xFF, 0x88).
    // 0xFF followed by 0x88 (> 0x8F) is a terminating marker.
    // The decoder should handle this gracefully.
    let mut state = ArithState::new(TEST_STREAM).unwrap();
    let mut cx: ArithCx = 0;

    // Decode enough bits to pass the FF marker region
    for _ in 0..256 {
        let result = state.decode(&mut cx);
        assert!(result.is_ok());
    }
}

#[test]
fn multiple_contexts() {
    // Use two independent contexts — they should adapt independently
    let mut state = ArithState::new(TEST_STREAM).unwrap();
    let mut cx_a: ArithCx = 0;
    let mut cx_b: ArithCx = 0;

    // Alternate between contexts
    for _ in 0..50 {
        state.decode(&mut cx_a).unwrap();
        state.decode(&mut cx_b).unwrap();
    }

    // Both should have adapted, and they can be equal or different
    // (same decoder, same stream, alternating)
    // Main check: no panic, no error
}

#[test]
fn short_stream() {
    // Minimal 2-byte stream
    let data = [0x00, 0x00];
    let state = ArithState::new(&data);
    // Should succeed (at least init works with 2 bytes)
    assert!(state.is_ok());
}

#[test]
fn single_byte_error() {
    // Empty stream should fail
    let data: &[u8] = &[];
    let result = ArithState::new(data);
    assert!(result.is_err());
}

pub(super) struct MqEncoder {
    a: u32,
    c: u32,
    ct: u32,
    out: Vec<u8>,
}

impl MqEncoder {
    pub(super) fn new() -> Self {
        MqEncoder {
            a: 0x8000,
            c: 0,
            ct: 12,
            out: vec![0x00],
        }
    }

    pub(super) fn encode(&mut self, cx: &mut ArithCx, d: u8) {
        let row = &QE_TABLE[usize::from(*cx & 0x7F)];
        let mps = *cx >> 7;
        if d == mps {
            self.a -= row.qe;
            if self.a & 0x8000 == 0 {
                if self.a < row.qe {
                    self.a = row.qe;
                } else {
                    self.c += row.qe;
                }
                *cx = (mps << 7) | row.nmps;
                self.renorme();
            } else {
                self.c += row.qe;
            }
        } else {
            self.a -= row.qe;
            if self.a < row.qe {
                self.c += row.qe;
            } else {
                self.a = row.qe;
            }
            let next_mps = if row.switch { 1 - mps } else { mps };
            *cx = (next_mps << 7) | row.nlps;
            self.renorme();
        }
    }

    fn renorme(&mut self) {
        loop {
            self.a <<= 1;
            self.c <<= 1;
            self.ct -= 1;
            if self.ct == 0 {
                self.byteout();
            }
            if self.a & 0x8000 != 0 {
                break;
            }
        }
    }

    fn byteout(&mut self) {
        let b = self.out.last_mut().unwrap();
        if *b == 0xFF {
            self.stuffed_byteout();
        } else if self.c < 0x800_0000 {
            self.out.push((self.c >> 19) as u8);
            self.c &= 0x7_FFFF;
            self.ct = 8;
        } else {
            *b += 1;
            if *b == 0xFF {
                self.c &= 0x7FF_FFFF;
                self.stuffed_byteout();
            } else {
                self.out.push((self.c >> 19) as u8);
                self.c &= 0x7_FFFF;
                self.ct = 8;
            }
        }
    }

    fn stuffed_byteout(&mut self) {
        self.out.push((self.c >> 20) as u8);
        self.c &= 0xF_FFFF;
        self.ct = 7;
    }

    pub(super) fn flush(mut self) -> Vec<u8> {
        let tempc = self.c + self.a;
        self.c |= 0xFFFF;
        if self.c >= tempc {
            self.c -= 0x8000;
        }
        self.c <<= self.ct;
        self.byteout();
        self.c <<= self.ct;
        self.byteout();
        if *self.out.last().unwrap() != 0xFF {
            self.out.push(0xFF);
        }
        self.out.push(0xAC);
        self.out.remove(0);
        self.out
    }
}

const H2_DECISIONS: [u8; 32] = [
    0x00, 0x02, 0x00, 0x51, 0x00, 0x00, 0x00, 0xC0, 0x03, 0x52, 0x87, 0x2A, 0xAA, 0xAA, 0xAA, 0xAA,
    0x82, 0xC0, 0x20, 0x00, 0xFC, 0xD7, 0x9E, 0xF6, 0xBF, 0x7F, 0xED, 0x90, 0x4F, 0x46, 0xA3, 0xBF,
];

fn decode_h2_decisions(data: &[u8]) -> [u8; 32] {
    let mut state = ArithState::new(data).unwrap();
    let mut cx: ArithCx = 0;
    let mut decoded = [0u8; 32];
    for i in 0..256 {
        decoded[i / 8] |= state.decode(&mut cx).unwrap() << (7 - i % 8);
    }
    decoded
}

#[test]
fn test_encoder_gives_the_t88_annex_h2_data() {
    let mut encoder = MqEncoder::new();
    let mut cx: ArithCx = 0;
    for i in 0..256 {
        encoder.encode(&mut cx, (H2_DECISIONS[i / 8] >> (7 - i % 8)) & 1);
    }
    assert_eq!(encoder.flush(), &TEST_STREAM[..30]);
}

fn decisions(data: &[u8], count: usize) -> Vec<u8> {
    let mut state = ArithState::new(data).unwrap();
    let mut cx: ArithCx = 0;
    (0..count).map(|_| state.decode(&mut cx).unwrap()).collect()
}

#[test]
fn the_end_of_the_data_reads_as_a_marker_code() {
    assert_eq!(decode_h2_decisions(&TEST_STREAM[..29]), H2_DECISIONS);
    let past_the_marker = decisions(&TEST_STREAM[..30], 1024);
    assert_eq!(decisions(&TEST_STREAM[..29], 1024), past_the_marker);
    assert_eq!(decisions(&TEST_STREAM[..28], 1024), past_the_marker);
}

#[test]
fn a_byte_after_0xff_is_a_marker_code_only_above_0x8f() {
    let ended = decisions(&[0x00, 0xFF], 64);
    assert_eq!(decisions(&[0x00, 0xFF, 0x90, 0x12, 0x34], 64), ended);
    assert_ne!(decisions(&[0x00, 0xFF, 0x8F, 0x12, 0x34], 64), ended);
}

#[test]
fn a_context_index_past_table_e1_is_invalid_data() {
    let mut state = ArithState::new(TEST_STREAM).unwrap();
    let mut cx: ArithCx = 47;
    assert!(matches!(
        state.decode(&mut cx),
        Err(Jbig2Error::InvalidData(_))
    ));
    let mut cx: ArithCx = 0x80 | 46;
    assert!(state.decode(&mut cx).is_ok());
}

#[test]
fn decodes_what_the_test_encoder_wrote_across_contexts() {
    let mut seed = 0x1234_5678u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        seed >> 16
    };
    let picks: Vec<(usize, u8)> = (0..100_000)
        .map(|_| {
            let r = next();
            let context = (r % 9) as usize;
            let bias = [0, 1, 2, 4, 8, 16, 32, 64, 128][context];
            (context, u8::from(next() % 256 < bias))
        })
        .collect();

    let mut encoder = MqEncoder::new();
    let mut encoder_cx = [0 as ArithCx; 9];
    let mut visited = [false; 47];
    for &(context, d) in &picks {
        visited[usize::from(encoder_cx[context] & 0x7F)] = true;
        encoder.encode(&mut encoder_cx[context], d);
    }
    assert!(visited[..46].iter().all(|&v| v), "{visited:?}");
    let data = encoder.flush();

    let mut state = ArithState::new(&data).unwrap();
    let mut decoder_cx = [0 as ArithCx; 9];
    for (i, &(context, d)) in picks.iter().enumerate() {
        assert_eq!(
            state.decode(&mut decoder_cx[context]).unwrap(),
            d,
            "decision {i}"
        );
    }
    assert_eq!(decoder_cx, encoder_cx);
}
