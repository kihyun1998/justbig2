//! MMR decoding (ITU-T T.88 6.2.6): the two-dimensional coding of
//! ITU-T T.6 2.2, read with the code words of T.6 Tables 1 to 3.

use alloc::vec::Vec;

use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::image::Jbig2Image;

const WHITE_TERMINATING: [&str; 64] = [
    "00110101", "000111", "0111", "1000", "1011", "1100", "1110", "1111", "10011", "10100",
    "00111", "01000", "001000", "000011", "110100", "110101", "101010", "101011", "0100111",
    "0001100", "0001000", "0010111", "0000011", "0000100", "0101000", "0101011", "0010011",
    "0100100", "0011000", "00000010", "00000011", "00011010", "00011011", "00010010", "00010011",
    "00010100", "00010101", "00010110", "00010111", "00101000", "00101001", "00101010", "00101011",
    "00101100", "00101101", "00000100", "00000101", "00001010", "00001011", "01010010", "01010011",
    "01010100", "01010101", "00100100", "00100101", "01011000", "01011001", "01011010", "01011011",
    "01001010", "01001011", "00110010", "00110011", "00110100",
];

const BLACK_TERMINATING: [&str; 64] = [
    "0000110111",
    "010",
    "11",
    "10",
    "011",
    "0011",
    "0010",
    "00011",
    "000101",
    "000100",
    "0000100",
    "0000101",
    "0000111",
    "00000100",
    "00000111",
    "000011000",
    "0000010111",
    "0000011000",
    "0000001000",
    "00001100111",
    "00001101000",
    "00001101100",
    "00000110111",
    "00000101000",
    "00000010111",
    "00000011000",
    "000011001010",
    "000011001011",
    "000011001100",
    "000011001101",
    "000001101000",
    "000001101001",
    "000001101010",
    "000001101011",
    "000011010010",
    "000011010011",
    "000011010100",
    "000011010101",
    "000011010110",
    "000011010111",
    "000001101100",
    "000001101101",
    "000011011010",
    "000011011011",
    "000001010100",
    "000001010101",
    "000001010110",
    "000001010111",
    "000001100100",
    "000001100101",
    "000001010010",
    "000001010011",
    "000000100100",
    "000000110111",
    "000000111000",
    "000000100111",
    "000000101000",
    "000001011000",
    "000001011001",
    "000000101011",
    "000000101100",
    "000001011010",
    "000001100110",
    "000001100111",
];

const WHITE_MAKE_UP: [&str; 27] = [
    "11011",
    "10010",
    "010111",
    "0110111",
    "00110110",
    "00110111",
    "01100100",
    "01100101",
    "01101000",
    "01100111",
    "011001100",
    "011001101",
    "011010010",
    "011010011",
    "011010100",
    "011010101",
    "011010110",
    "011010111",
    "011011000",
    "011011001",
    "011011010",
    "011011011",
    "010011000",
    "010011001",
    "010011010",
    "011000",
    "010011011",
];

const BLACK_MAKE_UP: [&str; 27] = [
    "0000001111",
    "000011001000",
    "000011001001",
    "000001011011",
    "000000110011",
    "000000110100",
    "000000110101",
    "0000001101100",
    "0000001101101",
    "0000001001010",
    "0000001001011",
    "0000001001100",
    "0000001001101",
    "0000001110010",
    "0000001110011",
    "0000001110100",
    "0000001110101",
    "0000001110110",
    "0000001110111",
    "0000001010010",
    "0000001010011",
    "0000001010100",
    "0000001010101",
    "0000001011010",
    "0000001011011",
    "0000001100100",
    "0000001100101",
];

const SHARED_MAKE_UP: [&str; 13] = [
    "00000001000",
    "00000001100",
    "00000001101",
    "000000010010",
    "000000010011",
    "000000010100",
    "000000010101",
    "000000010110",
    "000000010111",
    "000000011100",
    "000000011101",
    "000000011110",
    "000000011111",
];

#[derive(Clone, Copy)]
enum Mode {
    Pass,
    Horizontal,
    Vertical { b1_to_a1: i8 },
    Extension,
}

const MODES: [(&str, Mode); 10] = [
    ("0001", Mode::Pass),
    ("001", Mode::Horizontal),
    ("1", Mode::Vertical { b1_to_a1: 0 }),
    ("011", Mode::Vertical { b1_to_a1: 1 }),
    ("000011", Mode::Vertical { b1_to_a1: 2 }),
    ("0000011", Mode::Vertical { b1_to_a1: 3 }),
    ("010", Mode::Vertical { b1_to_a1: -1 }),
    ("000010", Mode::Vertical { b1_to_a1: -2 }),
    ("0000010", Mode::Vertical { b1_to_a1: -3 }),
    ("0000001", Mode::Extension),
];

const END_OF_FACSIMILE_BLOCK: u32 = 0b0000_0000_0001_0000_0000_0001;
const EOFB_BITS: usize = 24;

const TREE_NODES: usize = 160;
const LEAF: u16 = 0x8000;

struct CodeTree {
    nodes: [[u16; 2]; TREE_NODES],
    used: usize,
}

impl CodeTree {
    const fn new() -> Self {
        CodeTree {
            nodes: [[0; 2]; TREE_NODES],
            used: 1,
        }
    }

    const fn insert(mut self, code: &str, value: u16) -> Self {
        assert!(value < LEAF);
        let bits = code.as_bytes();
        let mut node = 0;
        let mut i = 0;
        while i < bits.len() {
            assert!(bits[i] == b'0' || bits[i] == b'1');
            let bit = (bits[i] - b'0') as usize;
            let next = self.nodes[node][bit];
            assert!(next & LEAF == 0, "a code word is a prefix of another");
            if i + 1 == bits.len() {
                assert!(next == 0, "a code word is a prefix of another");
                self.nodes[node][bit] = LEAF | value;
            } else if next == 0 {
                assert!(self.used < TREE_NODES, "TREE_NODES is too small");
                self.nodes[node][bit] = self.used as u16;
                node = self.used;
                self.used += 1;
            } else {
                node = next as usize;
            }
            i += 1;
        }
        self
    }

    const fn runs(terminating: &[&str; 64], make_up: &[&str; 27]) -> Self {
        let mut tree = CodeTree::new();
        let mut i = 0;
        while i < terminating.len() {
            tree = tree.insert(terminating[i], i as u16);
            i += 1;
        }
        i = 0;
        while i < make_up.len() {
            tree = tree.insert(make_up[i], 64 * (i as u16 + 1));
            i += 1;
        }
        i = 0;
        while i < SHARED_MAKE_UP.len() {
            tree = tree.insert(SHARED_MAKE_UP[i], 1792 + 64 * i as u16);
            i += 1;
        }
        tree
    }

    const fn modes() -> Self {
        let mut tree = CodeTree::new();
        let mut i = 0;
        while i < MODES.len() {
            tree = tree.insert(MODES[i].0, i as u16);
            i += 1;
        }
        tree
    }
}

static WHITE_RUNS: CodeTree = CodeTree::runs(&WHITE_TERMINATING, &WHITE_MAKE_UP);
static BLACK_RUNS: CodeTree = CodeTree::runs(&BLACK_TERMINATING, &BLACK_MAKE_UP);
static MODE_CODES: CodeTree = CodeTree::modes();

enum Eofb {
    Present,
    DataEndsWithin,
    Absent,
}

enum Line {
    Complete,
    DataEnded,
}

struct MmrBits<'a> {
    data: &'a [u8],
    byte: usize,
    bit_in_byte: usize,
}

impl<'a> MmrBits<'a> {
    fn new(data: &'a [u8]) -> Self {
        MmrBits {
            data,
            byte: 0,
            bit_in_byte: 0,
        }
    }

    fn bit_at(&self, ahead: usize) -> Option<usize> {
        let bit = self.bit_in_byte + ahead;
        let byte = *self.data.get(self.byte.checked_add(bit / 8)?)?;
        Some(usize::from((byte >> (7 - bit % 8)) & 1))
    }

    fn skip(&mut self, bits: usize) {
        let bit = self.bit_in_byte + bits;
        self.byte += bit / 8;
        self.bit_in_byte = bit % 8;
    }

    fn skip_to_end(&mut self) {
        self.byte = self.data.len();
        self.bit_in_byte = 0;
    }

    fn bit(&mut self) -> Option<usize> {
        let bit = self.bit_at(0)?;
        self.skip(1);
        Some(bit)
    }

    fn code(&mut self, tree: &CodeTree, invalid: &str) -> Result<Option<u16>> {
        let mut node = 0;
        loop {
            let Some(bit) = self.bit() else {
                return Ok(None);
            };
            let next = tree.nodes[node][bit];
            if next & LEAF != 0 {
                return Ok(Some(next & !LEAF));
            }
            if next == 0 {
                return Err(Jbig2Error::InvalidData(invalid.into()));
            }
            node = next as usize;
        }
    }

    fn eofb(&self) -> Eofb {
        let mut bits = 0u32;
        let mut available = 0;
        while available < EOFB_BITS {
            let Some(bit) = self.bit_at(available) else {
                break;
            };
            bits = bits << 1 | bit as u32;
            available += 1;
        }
        if bits != END_OF_FACSIMILE_BLOCK >> (EOFB_BITS - available) {
            Eofb::Absent
        } else if available == EOFB_BITS {
            Eofb::Present
        } else {
            Eofb::DataEndsWithin
        }
    }

    fn consumed_bytes(&self) -> usize {
        self.byte + self.bit_in_byte.div_ceil(8)
    }
}

fn run_length(bits: &mut MmrBits, tree: &CodeTree) -> Result<Option<i64>> {
    let mut length = 0i64;
    loop {
        let Some(part) = bits.code(tree, "invalid MMR run code")? else {
            return Ok(None);
        };
        length += i64::from(part);
        if part < 64 {
            return Ok(Some(length));
        }
    }
}

fn change_at(changes: &mut Vec<u32>, x: i64, width: i64, budget: &mut Budget) -> Result<()> {
    if x < width {
        budget.make_room(changes)?;
        changes.push(x as u32);
    }
    Ok(())
}

fn invalid(what: &str) -> Jbig2Error {
    Jbig2Error::InvalidData(alloc::format!("MMR {what}"))
}

fn decode_line(
    bits: &mut MmrBits,
    reference: &[u32],
    coding: &mut Vec<u32>,
    width: u32,
    budget: &mut Budget,
) -> Result<Line> {
    coding.clear();
    let width = i64::from(width);
    let mut a0 = -1i64;
    let mut a0_black = false;
    let mut right_of_a0 = 0;
    while a0 < width {
        while right_of_a0 < reference.len() && i64::from(reference[right_of_a0]) <= a0 {
            right_of_a0 += 1;
        }
        let mut b1_index = right_of_a0;
        if b1_index % 2 != usize::from(a0_black) {
            b1_index += 1;
        }
        let at = |i: usize| reference.get(i).map_or(width, |&x| i64::from(x));
        let (b1, b2) = (at(b1_index), at(b1_index + 1));

        let Some(mode) = bits.code(&MODE_CODES, "invalid MMR mode code")? else {
            return Ok(Line::DataEnded);
        };
        match MODES[usize::from(mode)].1 {
            Mode::Pass => {
                if b2 >= width {
                    return Err(invalid("pass mode with b2 at the end of the line"));
                }
                a0 = b2;
            }
            Mode::Vertical { b1_to_a1 } => {
                let a1 = b1 + i64::from(b1_to_a1);
                if a1 <= a0 {
                    return Err(invalid("vertical mode a1 not right of a0"));
                }
                if a1 > width {
                    return Err(invalid("vertical mode a1 outside the line"));
                }
                change_at(coding, a1, width, budget)?;
                a0 = a1;
                a0_black = !a0_black;
            }
            Mode::Horizontal => {
                let (first, second) = if a0_black {
                    (&BLACK_RUNS, &WHITE_RUNS)
                } else {
                    (&WHITE_RUNS, &BLACK_RUNS)
                };
                let Some(a0a1) = run_length(bits, first)? else {
                    return Ok(Line::DataEnded);
                };
                let Some(a1a2) = run_length(bits, second)? else {
                    return Ok(Line::DataEnded);
                };
                let a1 = a0.max(0) + a0a1;
                let a2 = a1 + a1a2;
                if a1 <= a0 || (a2 == a1 && a1 < width) {
                    return Err(invalid("horizontal mode run of length 0"));
                }
                if a2 > width {
                    return Err(invalid("horizontal mode run outside the line"));
                }
                change_at(coding, a1, width, budget)?;
                change_at(coding, a2, width, budget)?;
                a0 = a2;
            }
            Mode::Extension => {
                return Err(Jbig2Error::InvalidData(
                    "MMR extension code, which T.88 6.2.6 does not allow".into(),
                ));
            }
        }
    }
    Ok(Line::Complete)
}

fn fill_black(row: &mut [u8], from: usize, to: usize) {
    let mut x = from;
    while x < to && x % 8 != 0 {
        row[x / 8] |= 0x80 >> (x % 8);
        x += 1;
    }
    while x + 8 <= to {
        row[x / 8] = 0xFF;
        x += 8;
    }
    while x < to {
        row[x / 8] |= 0x80 >> (x % 8);
        x += 1;
    }
}

fn write_row(row: &mut [u8], changes: &[u32], width: u32) {
    row.fill(0);
    for black in changes.chunks(2) {
        let to = black.get(1).copied().unwrap_or(width);
        fill_black(row, black[0] as usize, to as usize);
    }
}

/// Decode a generic region using MMR compression.
pub fn decode_generic_mmr(data: &[u8], image: &mut Jbig2Image) -> Result<usize> {
    let changes = &mut ChangingElements::default();
    decode_mmr_bitmap(data, image, changes, &mut Budget::unlimited())
        .map(|decoded| decoded.consumed_bytes)
}

pub(crate) struct MmrDecoded {
    pub(crate) consumed_bytes: usize,
    pub(crate) ended_by_eofb: bool,
}

#[derive(Default)]
pub(crate) struct ChangingElements {
    reference: Vec<u32>,
    coding: Vec<u32>,
}

pub(crate) fn decode_mmr_bitmap(
    data: &[u8],
    image: &mut Jbig2Image,
    changes: &mut ChangingElements,
    budget: &mut Budget,
) -> Result<MmrDecoded> {
    let mut bits = MmrBits::new(data);
    let (width, height) = (image.width, image.height);
    let mut rows = image.data.chunks_mut((image.stride as usize).max(1));
    let ChangingElements { reference, coding } = changes;
    reference.clear();
    let mut rows_done = 0;
    let mut ended_by_eofb = false;
    while rows_done < height {
        match bits.eofb() {
            Eofb::Present => {
                bits.skip(EOFB_BITS);
                ended_by_eofb = true;
                break;
            }
            Eofb::DataEndsWithin => {
                bits.skip_to_end();
                break;
            }
            Eofb::Absent => {}
        }
        if let Line::DataEnded = decode_line(&mut bits, reference, coding, width, budget)? {
            break;
        }
        if let Some(row) = rows.next() {
            write_row(row, coding, width);
        }
        core::mem::swap(reference, coding);
        rows_done += 1;
    }
    if rows_done == height {
        if let Eofb::Present = bits.eofb() {
            bits.skip(EOFB_BITS);
            ended_by_eofb = true;
        }
    } else {
        rows.for_each(|row| row.fill(0));
    }
    Ok(MmrDecoded {
        consumed_bytes: bits.consumed_bytes(),
        ended_by_eofb,
    })
}

/// Decode halftone region using MMR (returns consumed bytes).
pub fn decode_halftone_mmr(data: &[u8], image: &mut Jbig2Image) -> Result<usize> {
    decode_generic_mmr(data, image)
}
