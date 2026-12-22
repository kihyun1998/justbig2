//! Generic region decoding with arithmetic coding (ITU-T T.88 6.2.5), and the
//! generic region segment flags and AT flags it is configured from (7.4.6.2,
//! 7.4.6.3).

use crate::arith::{ArithCx, ArithState};
use crate::error::{Jbig2Error, Result};
use crate::image::Jbig2Image;
use crate::work;

use Pixel::{At, Fixed};

/// Generic region decoding parameters (T.88 Table 2).
#[derive(Debug, Clone)]
pub struct GenericRegionParams {
    /// MMR: whether the region is MMR-coded rather than arithmetic-coded.
    pub mmr: bool,
    /// GBTEMPLATE: the template, 0 to 3.
    pub gb_template: u8,
    /// TPGDON: whether typical prediction (6.2.5.5) is used.
    pub tpgdon: bool,
    /// USESKIP: whether some pixels are skipped (6.2.5.6).
    pub use_skip: bool,
    /// EXTTEMPLATE: whether template 0 is the extended template of
    /// Figure 3(b), with twelve AT pixels.
    pub ext_template: bool,
    /// GBATX1, GBATY1, GBATX2, GBATY2, …, GBATX4, GBATY4: the locations of
    /// the AT pixels A1 to A4, relative to the pixel being decoded.
    pub gbat: [i8; 8],
}

impl GenericRegionParams {
    /// Reads the generic region segment flags (T.88 7.4.6.2): MMR in bit 0,
    /// GBTEMPLATE in bits 1 and 2, TPGDON in bit 3 and EXTTEMPLATE in bit 4.
    /// The reserved bits are not read, `use_skip` is false and `gbat` is
    /// zero.
    ///
    /// Returns the parameters and the length in bytes of the AT flags field
    /// that follows the flags (7.4.6.3): 0 when MMR is 1, 32 for template 0
    /// with EXTTEMPLATE, 8 for template 0 without it and 2 for the others.
    pub fn parse(flags_byte: u8) -> (Self, usize) {
        let mmr = flags_byte & 1 != 0;
        let gb_template = (flags_byte >> 1) & 3;
        let ext_template = flags_byte & 0x10 != 0;
        let at_flags = match (mmr, gb_template, ext_template) {
            (true, _, _) => 0,
            (false, 0, true) => 32,
            (false, 0, false) => 8,
            (false, _, _) => 2,
        };
        let params = GenericRegionParams {
            mmr,
            gb_template,
            tpgdon: flags_byte & 8 != 0,
            use_skip: false,
            ext_template,
            gbat: [0; 8],
        };
        (params, at_flags)
    }

    /// Fills `gbat` from the AT flags field (T.88 7.4.6.3), each byte a
    /// signed value: GBATX1, GBATY1, GBATX2 and on. Values past the end of
    /// `data` keep what they held, and bytes past the eighth are ignored.
    pub fn set_gbat(&mut self, data: &[u8]) {
        for (at, &byte) in self.gbat.iter_mut().zip(data) {
            *at = byte as i8;
        }
    }
}

/// The number of contexts a template's CX can take: one for each value of
/// its 16, 13, 10 or 10 template pixels (T.88 Figures 3(a), 4, 5 and 6), so
/// 65536, 8192, 1024 and 1024 for templates 0 to 3. Any other value gives
/// 1024.
pub fn stats_size(template: u8) -> usize {
    1 << TEMPLATES[usize::from(template.min(3))].0.len()
}

/// Decodes a region bitmap with arithmetic coding as T.88 6.2.5.7 does,
/// into `image`, whose width and height are GBW and GBH. Every pixel of
/// `image` is written.
///
/// `gb_stats` holds the contexts "GB" followed by CX, indexed by CX, and is
/// updated: CX gathers the template pixels in reading order, top row first
/// and each row left to right, the first pixel gathered being the most
/// significant bit (the order of 6.2.5.7's EXAMPLE). The AT pixels are
/// gathered where Figures 3(a), 4, 5 and 6 place them nominally, wherever
/// `gbat` moves them.
///
/// `mmr` and `use_skip` are not read: MMR-coded data is decoded by
/// [`crate::mmr::decode_generic_mmr`], and there is no SKIP bitmap.
///
/// Fails with [`Jbig2Error::InvalidData`] when GBTEMPLATE is above 3 or an
/// AT pixel the template uses lies outside the field of Figure 7 (on or
/// right of the pixel being decoded in its row, or below it), with
/// [`Jbig2Error::UnsupportedFeature`] for template 0 with EXTTEMPLATE, and
/// with [`Jbig2Error::InternalError`] when `gb_stats` holds fewer than
/// [`stats_size`] contexts.
pub fn decode_generic_region(
    params: &GenericRegionParams,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    gb_stats: &mut [ArithCx],
) -> Result<()> {
    if params.gb_template == 0 && params.ext_template {
        return Err(Jbig2Error::UnsupportedFeature(
            "generic region with EXTTEMPLATE (twelve AT pixels)".into(),
        ));
    }
    decode_bitmap(
        params.gb_template,
        &params.gbat.map(i16::from),
        params.tpgdon,
        None,
        state,
        image,
        gb_stats,
    )
}

pub(crate) fn decode_bitmap(
    gb_template: u8,
    gbat: &[i16; 8],
    tpgdon: bool,
    skip: Option<&Jbig2Image>,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    gb_stats: &mut [ArithCx],
) -> Result<()> {
    let &(template, sltp_cx) = TEMPLATES
        .get(usize::from(gb_template))
        .ok_or_else(|| Jbig2Error::InvalidData("invalid GBTEMPLATE".into()))?;
    if gb_stats.len() < stats_size(gb_template) {
        return Err(Jbig2Error::InternalError(
            "fewer generic region contexts than the template needs".into(),
        ));
    }
    if skip.is_some_and(|skip| (skip.width, skip.height) != (image.width, image.height)) {
        return Err(Jbig2Error::InternalError(
            "SKIP bitmap of another size than the region".into(),
        ));
    }
    let (runs, count) = runs(template, gbat)?;
    let runs = &runs[..count];
    if image.width == 0 && !tpgdon {
        return Ok(());
    }

    let stride = image.stride as usize;
    let width = image.width as usize;
    let mut ltp = false;
    for y in 0..image.height as usize {
        work::step(1);
        let row = y * stride;
        if tpgdon {
            ltp ^= state.decode(&mut gb_stats[sltp_cx])? != 0;
        }
        if ltp {
            if y > 0 {
                image.data.copy_within(row - stride..row, row);
            } else {
                image.data[row..row + stride].fill(0);
            }
            continue;
        }
        image.data[row..row + stride].fill(0);
        let mut taps = [Tap::default(); MAX_RUNS];
        for (tap, run) in taps.iter_mut().zip(runs) {
            *tap = Tap::new(run, y, stride, width);
        }
        let data = &mut image.data;
        match skip {
            None => decode_taps(state, gb_stats, data, row, &taps[..count], NoSkip, width)?,
            Some(skip) => {
                let skip = &skip.data[row..row + stride];
                decode_taps(state, gb_stats, data, row, &taps[..count], skip, width)?
            }
        }
    }
    Ok(())
}

trait Skip: Copy {
    fn skips(self, x: usize) -> bool;
}

#[derive(Clone, Copy)]
struct NoSkip;

impl Skip for NoSkip {
    fn skips(self, _: usize) -> bool {
        false
    }
}

impl Skip for &[u8] {
    fn skips(self, x: usize) -> bool {
        self[x / 8] & 0x80 >> (x % 8) != 0
    }
}

fn decode_taps(
    state: &mut ArithState,
    gb_stats: &mut [ArithCx],
    data: &mut [u8],
    row: usize,
    taps: &[Tap],
    skip: impl Skip,
    width: usize,
) -> Result<()> {
    match *taps {
        [a, b] => decode_row(state, gb_stats, data, row, [a, b], skip, width),
        [a, b, c] => decode_row(state, gb_stats, data, row, [a, b, c], skip, width),
        ref taps => decode_row(state, gb_stats, data, row, taps, skip, width),
    }
}

#[derive(Clone, Copy)]
enum Pixel {
    Fixed(i16, i16),
    At(usize),
}

const TEMPLATE_0: [Pixel; 16] = [
    At(3),
    Fixed(-1, -2),
    Fixed(0, -2),
    Fixed(1, -2),
    At(2),
    At(1),
    Fixed(-2, -1),
    Fixed(-1, -1),
    Fixed(0, -1),
    Fixed(1, -1),
    Fixed(2, -1),
    At(0),
    Fixed(-4, 0),
    Fixed(-3, 0),
    Fixed(-2, 0),
    Fixed(-1, 0),
];

const TEMPLATE_1: [Pixel; 13] = [
    Fixed(-1, -2),
    Fixed(0, -2),
    Fixed(1, -2),
    Fixed(2, -2),
    Fixed(-2, -1),
    Fixed(-1, -1),
    Fixed(0, -1),
    Fixed(1, -1),
    Fixed(2, -1),
    At(0),
    Fixed(-3, 0),
    Fixed(-2, 0),
    Fixed(-1, 0),
];

const TEMPLATE_2: [Pixel; 10] = [
    Fixed(-1, -2),
    Fixed(0, -2),
    Fixed(1, -2),
    Fixed(-2, -1),
    Fixed(-1, -1),
    Fixed(0, -1),
    Fixed(1, -1),
    At(0),
    Fixed(-2, 0),
    Fixed(-1, 0),
];

const TEMPLATE_3: [Pixel; 10] = [
    Fixed(-3, -1),
    Fixed(-2, -1),
    Fixed(-1, -1),
    Fixed(0, -1),
    Fixed(1, -1),
    At(0),
    Fixed(-4, 0),
    Fixed(-3, 0),
    Fixed(-2, 0),
    Fixed(-1, 0),
];

#[allow(clippy::unusual_byte_groupings)]
const TEMPLATES: [(&[Pixel], usize); 4] = [
    (&TEMPLATE_0, 0b10011_0110010_0101),
    (&TEMPLATE_1, 0b0011_110010_101),
    (&TEMPLATE_2, 0b001_11001_01),
    (&TEMPLATE_3, 0b011001_0101),
];

const MAX_RUNS: usize = TEMPLATE_0.len();

#[derive(Clone, Copy, Default)]
struct Run {
    dx: i64,
    dy: i64,
    len: u32,
    shift: u32,
}

impl Run {
    fn enter(&self) -> i64 {
        self.dx + i64::from(self.len)
    }
}

#[derive(Clone, Copy, Default)]
struct Tap {
    row: usize,
    limit: u64,
    run: Run,
}

impl Tap {
    fn new(run: &Run, y: usize, stride: usize, width: usize) -> Self {
        let (row, limit) = match usize::try_from(y as i64 + run.dy) {
            Ok(line) => (line * stride, width as u64),
            Err(_) => (0, 0),
        };
        Tap {
            row,
            limit,
            run: *run,
        }
    }

    fn pixel(&self, data: &[u8], x: i64) -> u32 {
        if (x as u64) < self.limit {
            let x = x as usize;
            u32::from(data[self.row + x / 8] >> (7 - x % 8) & 1)
        } else {
            0
        }
    }
}

fn decode_row(
    state: &mut ArithState,
    gb_stats: &mut [ArithCx],
    data: &mut [u8],
    row: usize,
    taps: impl AsRef<[Tap]>,
    skip: impl Skip,
    width: usize,
) -> Result<()> {
    let taps = taps.as_ref();
    let keep = taps.iter().fold(0, |keep, tap| {
        let run = &tap.run;
        keep | ((1 << run.len) - 1) << run.shift & !(1 << run.shift)
    });
    let mut cx = taps.iter().fold(0, |cx, tap| {
        let run = &tap.run;
        (0..run.len).fold(cx, |cx, i| {
            cx | tap.pixel(data, run.dx + i64::from(i)) << (run.shift + run.len - 1 - i)
        })
    });
    for x in 0..width {
        if !skip.skips(x) && state.decode(&mut gb_stats[cx as usize])? != 0 {
            data[row + x / 8] |= 0x80 >> (x % 8);
        }
        cx = taps.iter().fold(cx << 1 & keep, |cx, tap| {
            cx | tap.pixel(data, x as i64 + tap.run.enter()) << tap.run.shift
        });
    }
    Ok(())
}

fn runs(template: &[Pixel], gbat: &[i16; 8]) -> Result<([Run; MAX_RUNS], usize)> {
    let mut runs = [Run::default(); MAX_RUNS];
    let mut count = 0;
    for (i, &pixel) in template.iter().enumerate() {
        let (dx, dy) = match pixel {
            Fixed(dx, dy) => (dx, dy),
            At(at) => {
                let (dx, dy) = (gbat[2 * at], gbat[2 * at + 1]);
                if dy > 0 || (dy == 0 && dx >= 0) {
                    return Err(Jbig2Error::InvalidData(
                        "AT pixel outside the field of T.88 Figure 7".into(),
                    ));
                }
                (dx, dy)
            }
        };
        let (dx, dy) = (i64::from(dx), i64::from(dy));
        let shift = (template.len() - 1 - i) as u32;
        match runs[..count].last_mut() {
            Some(run) if run.dy == dy && run.enter() == dx => {
                run.len += 1;
                run.shift = shift;
            }
            _ => {
                runs[count] = Run {
                    dx,
                    dy,
                    len: 1,
                    shift,
                };
                count += 1;
            }
        }
    }
    Ok((runs, count))
}
