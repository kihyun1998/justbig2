//! Huffman decoding (ITU-T T.88 Annex B): reading a code table segment
//! (B.2), assigning prefix codes to a table's lines (B.3), decoding values
//! with them (B.4), and the standard tables B.1 to B.15 (B.5).

use alloc::vec;
use alloc::vec::Vec;

use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};

/// One table line (T.88 B.2): the length of its prefix code (`preflen`), the
/// number of bits that follow the prefix (`rangelen`) and the lowest value of
/// its range (`rangelow`). A `preflen` of 0 means the line is never used.
/// For a lower range line `rangelow` is the highest value of its range,
/// which decoding counts down from (B.4). It is one below the table's lowest
/// value (HTLOW), so `i32::MAX` there stands for -2^31 - 1, below an HTLOW of
/// -2^31, and every value of such a line is outside `i32`.
#[derive(Debug, Clone, Copy)]
pub struct HuffmanLine {
    pub preflen: u8,
    pub rangelen: u8,
    pub rangelow: i32,
}

/// A table's lines in the order of T.88 Figure B.1: the normal lines, then
/// the lower range line and the upper range line, and, where `htoob` is set,
/// the out-of-band line last.
#[derive(Debug, Clone)]
pub struct HuffmanParams {
    pub htoob: bool,
    pub lines: Vec<HuffmanLine>,
}

/// A table whose lines have their prefix codes assigned (T.88 B.3).
#[derive(Debug, Clone)]
pub struct HuffmanTable {
    pub(crate) codes: PrefixCodes,
    lines: Vec<HuffmanLine>,
    lower_range_line: usize,
    oob_line: Option<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct PrefixCodes {
    pub(crate) lenmax: u8,
    first_of_length: Vec<usize>,
    lines_by_code: Vec<usize>,
}

impl PrefixCodes {
    pub(crate) fn assign(preflens: impl Iterator<Item = u8> + Clone) -> Result<Self> {
        Self::assign_with_budget(preflens, &mut Budget::unlimited())
    }

    pub(crate) fn assign_with_budget(
        preflens: impl Iterator<Item = u8> + Clone,
        budget: &mut Budget,
    ) -> Result<Self> {
        let lenmax = preflens.clone().max().unwrap_or(0);
        let mut lencount = vec![0usize; lenmax as usize + 1];
        for preflen in preflens.clone() {
            lencount[preflen as usize] += 1;
        }
        lencount[0] = 0;
        let coded_lines: usize = lencount.iter().sum();
        budget.charge_slots::<usize>(coded_lines as u32, "Huffman codes overflow")?;

        let mut codes_left: usize = 1;
        for &count in &lencount[1..] {
            codes_left = codes_left.saturating_mul(2).min(coded_lines);
            if count > codes_left {
                return Err(invalid("Huffman table has more lines than prefix codes"));
            }
            codes_left -= count;
        }

        let mut first_of_length = vec![0usize; lenmax as usize + 2];
        for len in 1..=lenmax as usize {
            first_of_length[len + 1] = first_of_length[len] + lencount[len];
        }
        let mut next_of_length = first_of_length.clone();
        let mut lines_by_code = vec![0usize; coded_lines];
        for (index, preflen) in preflens.enumerate() {
            if preflen > 0 {
                let slot = &mut next_of_length[preflen as usize];
                lines_by_code[*slot] = index;
                *slot += 1;
            }
        }

        Ok(PrefixCodes {
            lenmax,
            first_of_length,
            lines_by_code,
        })
    }
}

/// Assign the prefix codes of a table (T.88 B.3).
///
/// Fails with `InvalidData` where the table has no lines, fewer lines than
/// its lower and upper range lines (and its out-of-band line where `htoob`
/// is set), a range length past 32 bits, or more lines of some prefix length
/// than there are codes of that length left, so that some code would be a
/// prefix of another.
pub fn build_table(params: &HuffmanParams) -> Result<HuffmanTable> {
    let lines = &params.lines;
    if lines.is_empty() {
        return Err(invalid("empty Huffman table"));
    }
    let special_lines = if params.htoob { 3 } else { 2 };
    if lines.len() < special_lines {
        return Err(invalid(
            "Huffman table lacks its lower range, upper range or out-of-band line",
        ));
    }
    if lines.iter().any(|line| line.rangelen > 32) {
        return Err(invalid("Huffman table line has a range length past 32"));
    }

    Ok(HuffmanTable {
        codes: PrefixCodes::assign(lines.iter().map(|line| line.preflen))?,
        lines: lines.clone(),
        lower_range_line: lines.len() - special_lines,
        oob_line: params.htoob.then(|| lines.len() - 1),
    })
}

/// Huffman bitstream reader.
pub struct HuffmanState<'a> {
    data: &'a [u8],
    bit_position: usize,
}

impl<'a> HuffmanState<'a> {
    /// Start reading at the most significant bit of `data`'s first byte.
    pub fn new(data: &'a [u8]) -> Self {
        HuffmanState {
            data,
            bit_position: 0,
        }
    }

    /// Read `n` raw bits (no table decode), most significant first. Bits past
    /// the end of the data read as 0. Where `n` is past 32, the last 32 bits
    /// read are returned.
    pub fn get_bits(&mut self, n: u8) -> u32 {
        let mut value: u32 = 0;
        for _ in 0..n {
            let byte = self.data.get(self.bit_position / 8).copied().unwrap_or(0);
            let bit = (byte >> (7 - self.bit_position % 8)) & 1;
            value = (value << 1) | u32::from(bit);
            self.bit_position += 1;
        }
        value
    }

    /// Decode a value from a compiled Huffman table (T.88 B.4).
    /// Returns `(value, is_oob)`; the value is 0 for the out-of-band line.
    ///
    /// Fails with `InvalidData` where the bits read match no line's code, and
    /// where the value is outside -2^31 to 2^31 - 1, the values T.88 B.2 lets
    /// a table code.
    pub fn get(&mut self, table: &HuffmanTable) -> Result<(i32, bool)> {
        let index = self.get_code(&table.codes)?;
        let line = table.lines[index];
        let htoffset = i64::from(self.get_bits(line.rangelen));
        if table.oob_line == Some(index) {
            return Ok((0, true));
        }
        let value = if index == table.lower_range_line {
            let htlow = line.rangelow.wrapping_add(1);
            i64::from(htlow) - 1 - htoffset
        } else {
            i64::from(line.rangelow) + htoffset
        };
        let value = i32::try_from(value)
            .map_err(|_| invalid("Huffman-coded value outside -2^31 to 2^31 - 1"))?;
        Ok((value, false))
    }

    /// Skip to next byte boundary.
    pub fn align(&mut self) {
        self.bit_position = self.bit_position.div_ceil(8) * 8;
    }

    /// The offset of the byte that holds the next bit to read. Bits read
    /// past the end of the data count too.
    pub fn offset(&self) -> usize {
        self.bit_position / 8
    }

    pub(crate) fn past_end(&self) -> bool {
        self.bit_position > self.data.len().saturating_mul(8)
    }

    pub(crate) fn take_bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        self.align();
        let bytes = self.data.get(self.offset()..)?.get(..length)?;
        self.bit_position += length * 8;
        Some(bytes)
    }

    pub(crate) fn get_code(&mut self, codes: &PrefixCodes) -> Result<usize> {
        let mut code_past_first: usize = 0;
        for len in 1..=codes.lenmax as usize {
            code_past_first = code_past_first * 2 + self.get_bits(1) as usize;
            let first = codes.first_of_length[len];
            let count = codes.first_of_length[len + 1] - first;
            if code_past_first < count {
                return Ok(codes.lines_by_code[first + code_past_first]);
            }
            code_past_first -= count;
            if code_past_first >= codes.lines_by_code.len() {
                break;
            }
        }
        Err(invalid("Huffman code matches no table line"))
    }

    pub(crate) fn get_number(&mut self, table: &HuffmanTable, what: &str) -> Result<i32> {
        match self.get(table)? {
            (value, false) => Ok(value),
            (_, true) => Err(out_of_band(what)),
        }
    }

    pub(crate) fn get_bits_within(&mut self, n: u8, past_end: &str) -> Result<u32> {
        let value = self.get_bits(n);
        if self.past_end() {
            return Err(invalid(past_end));
        }
        Ok(value)
    }
}

pub(crate) const fn line(preflen: u8, rangelen: u8, rangelow: i32) -> HuffmanLine {
    HuffmanLine {
        preflen,
        rangelen,
        rangelow,
    }
}

/// Standard Huffman table A (T.88 Table B.1). Its lower range line is not
/// used.
pub const TABLE_A: &[HuffmanLine] = &[
    line(1, 4, 0),
    line(2, 8, 16),
    line(3, 16, 272),
    line(0, 32, -1),
    line(3, 32, 65808),
];

/// Standard Huffman table B (T.88 Table B.2). Its lower range line is not
/// used.
pub const TABLE_B: &[HuffmanLine] = &[
    line(1, 0, 0),
    line(2, 0, 1),
    line(3, 0, 2),
    line(4, 3, 3),
    line(5, 6, 11),
    line(0, 32, -1),
    line(6, 32, 75),
    line(6, 0, 0),
];

/// Standard Huffman table C (T.88 Table B.3).
pub const TABLE_C: &[HuffmanLine] = &[
    line(8, 8, -256),
    line(1, 0, 0),
    line(2, 0, 1),
    line(3, 0, 2),
    line(4, 3, 3),
    line(5, 6, 11),
    line(8, 32, -257),
    line(7, 32, 75),
    line(6, 0, 0),
];

/// Standard Huffman table D (T.88 Table B.4). Its lower range line is not
/// used.
pub const TABLE_D: &[HuffmanLine] = &[
    line(1, 0, 1),
    line(2, 0, 2),
    line(3, 0, 3),
    line(4, 3, 4),
    line(5, 6, 12),
    line(0, 32, 0),
    line(5, 32, 76),
];

/// Standard Huffman table E (T.88 Table B.5).
pub const TABLE_E: &[HuffmanLine] = &[
    line(7, 8, -255),
    line(1, 0, 1),
    line(2, 0, 2),
    line(3, 0, 3),
    line(4, 3, 4),
    line(5, 6, 12),
    line(7, 32, -256),
    line(6, 32, 76),
];

/// Standard Huffman table F (T.88 Table B.6).
pub const TABLE_F: &[HuffmanLine] = &[
    line(5, 10, -2048),
    line(4, 9, -1024),
    line(4, 8, -512),
    line(4, 7, -256),
    line(5, 6, -128),
    line(5, 5, -64),
    line(4, 5, -32),
    line(2, 7, 0),
    line(3, 7, 128),
    line(3, 8, 256),
    line(4, 9, 512),
    line(4, 10, 1024),
    line(6, 32, -2049),
    line(6, 32, 2048),
];

/// Standard Huffman table G (T.88 Table B.7).
pub const TABLE_G: &[HuffmanLine] = &[
    line(4, 9, -1024),
    line(3, 8, -512),
    line(4, 7, -256),
    line(5, 6, -128),
    line(5, 5, -64),
    line(4, 5, -32),
    line(4, 5, 0),
    line(5, 5, 32),
    line(5, 6, 64),
    line(4, 7, 128),
    line(3, 8, 256),
    line(3, 9, 512),
    line(3, 10, 1024),
    line(5, 32, -1025),
    line(5, 32, 2048),
];

/// Standard Huffman table H (T.88 Table B.8).
pub const TABLE_H: &[HuffmanLine] = &[
    line(8, 3, -15),
    line(9, 1, -7),
    line(8, 1, -5),
    line(9, 0, -3),
    line(7, 0, -2),
    line(4, 0, -1),
    line(2, 1, 0),
    line(5, 0, 2),
    line(6, 0, 3),
    line(3, 4, 4),
    line(6, 1, 20),
    line(4, 4, 22),
    line(4, 5, 38),
    line(5, 6, 70),
    line(5, 7, 134),
    line(6, 7, 262),
    line(7, 8, 390),
    line(6, 10, 646),
    line(9, 32, -16),
    line(9, 32, 1670),
    line(2, 0, 0),
];

/// Standard Huffman table I (T.88 Table B.9).
pub const TABLE_I: &[HuffmanLine] = &[
    line(8, 4, -31),
    line(9, 2, -15),
    line(8, 2, -11),
    line(9, 1, -7),
    line(7, 1, -5),
    line(4, 1, -3),
    line(3, 1, -1),
    line(3, 1, 1),
    line(5, 1, 3),
    line(6, 1, 5),
    line(3, 5, 7),
    line(6, 2, 39),
    line(4, 5, 43),
    line(4, 6, 75),
    line(5, 7, 139),
    line(5, 8, 267),
    line(6, 8, 523),
    line(7, 9, 779),
    line(6, 11, 1291),
    line(9, 32, -32),
    line(9, 32, 3339),
    line(2, 0, 0),
];

/// Standard Huffman table J (T.88 Table B.10).
pub const TABLE_J: &[HuffmanLine] = &[
    line(7, 4, -21),
    line(8, 0, -5),
    line(7, 0, -4),
    line(5, 0, -3),
    line(2, 2, -2),
    line(5, 0, 2),
    line(6, 0, 3),
    line(7, 0, 4),
    line(8, 0, 5),
    line(2, 6, 6),
    line(5, 5, 70),
    line(6, 5, 102),
    line(6, 6, 134),
    line(6, 7, 198),
    line(6, 8, 326),
    line(6, 9, 582),
    line(6, 10, 1094),
    line(7, 11, 2118),
    line(8, 32, -22),
    line(8, 32, 4166),
    line(2, 0, 0),
];

/// Standard Huffman table K (T.88 Table B.11). Its lower range line is not
/// used.
pub const TABLE_K: &[HuffmanLine] = &[
    line(1, 0, 1),
    line(2, 1, 2),
    line(4, 0, 4),
    line(4, 1, 5),
    line(5, 1, 7),
    line(5, 2, 9),
    line(6, 2, 13),
    line(7, 2, 17),
    line(7, 3, 21),
    line(7, 4, 29),
    line(7, 5, 45),
    line(7, 6, 77),
    line(0, 32, 0),
    line(7, 32, 141),
];

/// Standard Huffman table L (T.88 Table B.12). Its lower range line is not
/// used.
pub const TABLE_L: &[HuffmanLine] = &[
    line(1, 0, 1),
    line(2, 0, 2),
    line(3, 1, 3),
    line(5, 0, 5),
    line(5, 1, 6),
    line(6, 1, 8),
    line(7, 0, 10),
    line(7, 1, 11),
    line(7, 2, 13),
    line(7, 3, 17),
    line(7, 4, 25),
    line(8, 5, 41),
    line(0, 32, 0),
    line(8, 32, 73),
];

/// Standard Huffman table M (T.88 Table B.13). Its lower range line is not
/// used.
pub const TABLE_M: &[HuffmanLine] = &[
    line(1, 0, 1),
    line(3, 0, 2),
    line(4, 0, 3),
    line(5, 0, 4),
    line(4, 1, 5),
    line(3, 3, 7),
    line(6, 1, 15),
    line(6, 2, 17),
    line(6, 3, 21),
    line(6, 4, 29),
    line(6, 5, 45),
    line(7, 6, 77),
    line(0, 32, 0),
    line(7, 32, 141),
];

/// Standard Huffman table N (T.88 Table B.14). Its lower and upper range
/// lines are not used.
pub const TABLE_N: &[HuffmanLine] = &[
    line(3, 0, -2),
    line(3, 0, -1),
    line(1, 0, 0),
    line(3, 0, 1),
    line(3, 0, 2),
    line(0, 32, -3),
    line(0, 32, 3),
];

/// Standard Huffman table O (T.88 Table B.15).
pub const TABLE_O: &[HuffmanLine] = &[
    line(7, 4, -24),
    line(6, 2, -8),
    line(5, 1, -4),
    line(4, 0, -2),
    line(3, 0, -1),
    line(1, 0, 0),
    line(3, 0, 1),
    line(4, 0, 2),
    line(5, 1, 3),
    line(6, 2, 5),
    line(7, 4, 9),
    line(7, 32, -25),
    line(7, 32, 25),
];

/// All 15 standard tables indexed 0..14 (A=0, B=1, ... O=14).
pub const STANDARD_TABLES: [&[HuffmanLine]; 15] = [
    TABLE_A, TABLE_B, TABLE_C, TABLE_D, TABLE_E, TABLE_F, TABLE_G, TABLE_H, TABLE_I, TABLE_J,
    TABLE_K, TABLE_L, TABLE_M, TABLE_N, TABLE_O,
];

/// Whether a standard table has HTOOB.
pub const STANDARD_TABLE_HTOOB: [bool; 15] = [
    false, true, true, false, false, false, false, true, true, true, false, false, false, false,
    false,
];

/// Build a compiled table from a standard table index (0=A, 1=B, ... 14=O).
pub fn build_standard_table(index: usize) -> Result<HuffmanTable> {
    let lines = STANDARD_TABLES
        .get(index)
        .ok_or_else(|| invalid("invalid standard table index"))?;
    build_table(&HuffmanParams {
        htoob: STANDARD_TABLE_HTOOB[index],
        lines: lines.to_vec(),
    })
}

const USER_SUPPLIED_TABLE: u16 = 3;

pub(crate) fn out_of_band(what: &str) -> Jbig2Error {
    Jbig2Error::InvalidData(alloc::format!("out-of-band value for {what}"))
}

pub(crate) fn user_supplied(field: &str) -> Jbig2Error {
    Jbig2Error::UnsupportedFeature(alloc::format!("user-supplied Huffman table for {field}"))
}

pub(crate) fn select_table(
    selection: u16,
    standard: &[usize],
    field: &str,
) -> Result<HuffmanTable> {
    match standard.get(usize::from(selection)) {
        Some(&index) => build_standard_table(index),
        None if selection == USER_SUPPLIED_TABLE => Err(user_supplied(field)),
        None => Err(Jbig2Error::InvalidData(alloc::format!(
            "{field} selection {selection}, which T.88 does not permit"
        ))),
    }
}

const INSIDE_LINES: &str = "code table segment ends inside its table lines";

/// Parse a user-defined Huffman table from segment data (a code table
/// segment, T.88 7.4.13 and B.2).
///
/// Fails with `InvalidData` where the data is shorter than the 9-byte header,
/// the highest value is not above the lowest, a line's range length is past
/// 32, or the data ends inside the table lines. The reserved bit 7 of the
/// flags is not checked.
pub fn parse_user_table(data: &[u8]) -> Result<HuffmanParams> {
    if data.len() < 9 {
        return Err(invalid("user table segment too short"));
    }
    let flags = data[0];
    let htoob = flags & 1 == 1;
    let htps = ((flags >> 1) & 7) + 1;
    let htrs = ((flags >> 4) & 7) + 1;
    let htlow = i32::from_be_bytes([data[1], data[2], data[3], data[4]]);
    let hthigh = i32::from_be_bytes([data[5], data[6], data[7], data[8]]);
    if hthigh <= htlow {
        return Err(invalid("invalid user table range"));
    }

    let mut reader = HuffmanState::new(&data[9..]);
    let mut lines = Vec::new();
    let mut currangelow = i64::from(htlow);
    while currangelow < i64::from(hthigh) {
        let preflen = reader.get_bits_within(htps, INSIDE_LINES)? as u8;
        let rangelen = reader.get_bits_within(htrs, INSIDE_LINES)? as u8;
        if rangelen > 32 {
            return Err(invalid("user table line has a range length past 32"));
        }
        lines.push(line(preflen, rangelen, currangelow as i32));
        currangelow += 1i64 << rangelen;
    }
    let lowpreflen = reader.get_bits_within(htps, INSIDE_LINES)? as u8;
    lines.push(line(lowpreflen, 32, htlow.wrapping_sub(1)));
    let highpreflen = reader.get_bits_within(htps, INSIDE_LINES)? as u8;
    lines.push(line(highpreflen, 32, hthigh));
    if htoob {
        let oobpreflen = reader.get_bits_within(htps, INSIDE_LINES)? as u8;
        lines.push(line(oobpreflen, 0, 0));
    }
    Ok(HuffmanParams { htoob, lines })
}

fn invalid(message: &str) -> Jbig2Error {
    Jbig2Error::InvalidData(message.into())
}
