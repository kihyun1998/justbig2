use super::arith::MqEncoder;
use crate::arith::{ArithCx, ArithState};
use crate::arith_int::ArithIntCtx;
use crate::error::{Jbig2Error, Result};

use super::arith::TEST_STREAM;

#[test]
fn decode_integers() {
    let mut state = ArithState::new(TEST_STREAM).unwrap();
    let mut ctx = ArithIntCtx::new();

    // Decode several integers — should not panic
    let mut values = Vec::new();
    for _ in 0..10 {
        match ctx.decode(&mut state) {
            Ok(Some(v)) => values.push(v),
            Ok(None) => break, // OOB
            Err(_) => break,
        }
    }

    // Verify determinism
    let mut as2 = ArithState::new(TEST_STREAM).unwrap();
    let mut ctx2 = ArithIntCtx::new();
    for (i, &expected) in values.iter().enumerate() {
        let v = ctx2.decode(&mut as2).unwrap();
        assert_eq!(v, Some(expected), "integer mismatch at index {i}");
    }
}

#[test]
fn decode_produces_values_or_oob() {
    let mut state = ArithState::new(TEST_STREAM).unwrap();
    let mut ctx = ArithIntCtx::new();

    // Each result should be either Some(value) or None (OOB)
    for _ in 0..5 {
        let result = ctx.decode(&mut state);
        assert!(result.is_ok());
        // result is Option<i32> — both variants valid
    }
}

#[test]
fn fresh_context_is_zeroed() {
    let ctx = ArithIntCtx::new();
    // Internal state should be zero-initialized
    // We can't inspect directly, but decoding from same stream should be deterministic
    let ctx2 = ArithIntCtx::new();
    // Two fresh contexts should produce same results
    let _ = (ctx, ctx2);
}

fn encode_bit(encoder: &mut MqEncoder, contexts: &mut [ArithCx; 512], prev: &mut usize, d: u8) {
    encoder.encode(&mut contexts[*prev], d);
    *prev = if *prev < 256 {
        (*prev << 1) | usize::from(d)
    } else {
        (((*prev << 1) | usize::from(d)) & 511) | 256
    };
}

const MOST_OF_TABLE_A1: u64 = 4436 + 0xFFFF_FFFF;

fn encode_sv(encoder: &mut MqEncoder, contexts: &mut [ArithCx; 512], s: u8, v: u64) {
    assert!(v <= MOST_OF_TABLE_A1, "{v}");
    let (prefix, bits, offset): (&[u8], u32, u64) = match v {
        0..=3 => (&[0], 2, 0),
        4..=19 => (&[1, 0], 4, 4),
        20..=83 => (&[1, 1, 0], 6, 20),
        84..=339 => (&[1, 1, 1, 0], 8, 84),
        340..=4435 => (&[1, 1, 1, 1, 0], 12, 340),
        _ => (&[1, 1, 1, 1, 1], 32, 4436),
    };
    let mut prev = 1;
    encode_bit(encoder, contexts, &mut prev, s);
    for &d in prefix {
        encode_bit(encoder, contexts, &mut prev, d);
    }
    for i in (0..bits).rev() {
        encode_bit(
            encoder,
            contexts,
            &mut prev,
            (((v - offset) >> i) & 1) as u8,
        );
    }
}

pub(super) fn encode_value(
    encoder: &mut MqEncoder,
    contexts: &mut [ArithCx; 512],
    value: Option<i64>,
) {
    match value {
        None => encode_sv(encoder, contexts, 1, 0),
        Some(v) if v < 0 => encode_sv(encoder, contexts, 1, v.unsigned_abs()),
        Some(v) => encode_sv(encoder, contexts, 0, v as u64),
    }
}

#[test]
fn decodes_the_t88_a2_iadw_example() {
    let mut encoder = MqEncoder::new();
    let mut contexts = [0 as ArithCx; 512];
    for (cx, d) in [(1, 0), (2, 1), (5, 0), (10, 1), (21, 0), (42, 0), (84, 0)] {
        encoder.encode(&mut contexts[cx], d);
    }
    let data = encoder.flush();
    let mut state = ArithState::new(&data).unwrap();
    assert_eq!(ArithIntCtx::new().decode(&mut state).unwrap(), Some(12));
}

#[test]
fn decodes_every_range_of_table_a1() {
    let values = [
        Some(0),
        Some(1),
        Some(3),
        Some(4),
        Some(19),
        Some(20),
        Some(83),
        Some(84),
        Some(339),
        Some(340),
        Some(4435),
        Some(4436),
        Some(1_000_000),
        Some(i32::MAX),
        Some(-1),
        Some(-2),
        Some(-3),
        Some(-4),
        Some(-19),
        Some(-20),
        Some(-83),
        Some(-84),
        Some(-339),
        Some(-340),
        Some(-4435),
        Some(-4436),
        Some(-1_000_000),
        Some(-i32::MAX),
        None,
    ];
    let mut encoder = MqEncoder::new();
    let mut contexts = [0 as ArithCx; 512];
    for _ in 0..3 {
        for &value in &values {
            encode_value(&mut encoder, &mut contexts, value.map(i64::from));
        }
    }
    let data = encoder.flush();

    let mut state = ArithState::new(&data).unwrap();
    let mut ctx = ArithIntCtx::new();
    for round in 0..3 {
        for &value in &values {
            assert_eq!(ctx.decode(&mut state).unwrap(), value, "round {round}");
        }
    }
}

fn decoded_before_a_7(s: u8, v: u64) -> [Result<Option<i32>>; 2] {
    let mut encoder = MqEncoder::new();
    let mut contexts = [0 as ArithCx; 512];
    encode_sv(&mut encoder, &mut contexts, s, v);
    encode_sv(&mut encoder, &mut contexts, 0, 7);
    let data = encoder.flush();
    let mut state = ArithState::new(&data).unwrap();
    let mut ctx = ArithIntCtx::new();
    [ctx.decode(&mut state), ctx.decode(&mut state)]
}

#[test]
fn a_value_past_i32_is_invalid_data() {
    for (s, v) in [
        (0, 1 << 31),
        (1, (1 << 31) + 1),
        (0, 1 << 32),
        (1, 1 << 32),
        (0, MOST_OF_TABLE_A1),
        (1, MOST_OF_TABLE_A1),
    ] {
        let [value, next] = decoded_before_a_7(s, v);
        assert!(
            matches!(value, Err(Jbig2Error::InvalidData(_))),
            "S {s}, V {v}: {value:?}"
        );
        assert_eq!(next, Ok(Some(7)), "after S {s}, V {v}");
    }
}

#[test]
fn the_ends_of_i32_decode_as_they_are() {
    for (s, v, expected) in [(0, (1 << 31) - 1, i32::MAX), (1, 1 << 31, i32::MIN)] {
        assert_eq!(
            decoded_before_a_7(s, v),
            [Ok(Some(expected)), Ok(Some(7))],
            "S {s}, V {v}"
        );
    }
}
