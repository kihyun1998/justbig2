//! Generic refinement region decoding (ITU-T T.88 6.3).

use crate::arith::{ArithCx, ArithState};
use crate::error::{Jbig2Error, Result};
use crate::image::Jbig2Image;
use crate::work;

use Pixel::{At, Fixed};
use Source::{Reference, Region};

/// Generic refinement region decoding parameters (T.88 Table 6).
#[derive(Debug, Clone)]
pub struct RefinementRegionParams {
    /// GRTEMPLATE: the template, 0 (Figure 12, 13 pixels) or 1 (Figure 13,
    /// 10 pixels).
    pub gr_template: u8,
    /// GRREFERENCE: the reference bitmap.
    pub reference: Jbig2Image,
    /// GRREFERENCEDX: the reference pixel aligned with pixel (X, Y) of the
    /// region is (X − GRREFERENCEDX, Y − GRREFERENCEDY).
    pub reference_dx: i32,
    /// GRREFERENCEDY: see `reference_dx`.
    pub reference_dy: i32,
    /// TPGRON: whether typical prediction for generic refinement (6.3.5.5)
    /// is used.
    pub tpgron: bool,
    /// GRATX1, GRATY1, GRATX2, GRATY2: the location of the AT pixel RA1 in the
    /// region, relative to the pixel being decoded, and of RA2 in the
    /// reference, relative to the reference pixel aligned with it (see
    /// `reference_dx`). Read only for template 0.
    pub grat: [i8; 4],
}

/// The number of contexts a template's CX can take: one for each value of
/// its 13 or 10 template pixels (T.88 Figures 12 and 13), so 8192 for
/// template 0 and 1024 for template 1. Any other value gives 1024.
pub fn refinement_stats_size(template: u8) -> usize {
    1 << TEMPLATES[usize::from(template.min(1))].0.len()
}

/// Decodes a refinement region bitmap as T.88 6.3.5.6 does, into `image`,
/// whose width and height are GRW and GRH. Every pixel of `image` is
/// written.
///
/// `gr_stats` holds the contexts "GR" followed by CX, indexed by CX, and is
/// updated: CX gathers the template pixels in reading order, the pixels of
/// the region before those of the reference, each group top row first and
/// each row left to right, the first pixel gathered being the most
/// significant bit (the order of 6.3.5.6's EXAMPLE). The AT pixels are
/// gathered where Figure 12 places them nominally, wherever `grat` moves
/// them. Pixels outside the region or the reference read as 0.
///
/// Fails with [`Jbig2Error::InvalidData`] when GRTEMPLATE is above 1 or,
/// for template 0, RA1 lies outside the field of Figure 7 (on or right of
/// the pixel being decoded in its row, or below it), and with
/// [`Jbig2Error::InternalError`] when `gr_stats` holds fewer than
/// [`refinement_stats_size`] contexts. RA2 may lie anywhere (6.3.5.3).
pub fn decode_refinement_region(
    params: &RefinementRegionParams,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    gr_stats: &mut [ArithCx],
) -> Result<()> {
    let refinement = Refinement {
        template: params.gr_template,
        bitmap: &params.reference,
        dx: i64::from(params.reference_dx),
        dy: i64::from(params.reference_dy),
        tpgron: params.tpgron,
        grat: params.grat,
    };
    decode_refinement(&refinement, state, image, gr_stats)
}

pub(crate) struct Refinement<'a> {
    pub(crate) template: u8,
    pub(crate) bitmap: &'a Jbig2Image,
    pub(crate) dx: i64,
    pub(crate) dy: i64,
    pub(crate) tpgron: bool,
    pub(crate) grat: [i8; 4],
}

pub(crate) fn decode_refinement(
    params: &Refinement,
    state: &mut ArithState,
    image: &mut Jbig2Image,
    gr_stats: &mut [ArithCx],
) -> Result<()> {
    let &(template, sltp_cx) = TEMPLATES
        .get(usize::from(params.template))
        .ok_or_else(|| Jbig2Error::InvalidData("invalid GRTEMPLATE".into()))?;
    if gr_stats.len() < refinement_stats_size(params.template) {
        return Err(Jbig2Error::InternalError(
            "fewer refinement region contexts than the template needs".into(),
        ));
    }
    let pixels = template.iter().map(|&pixel| pixel.locate(&params.grat));
    if pixels
        .clone()
        .any(|(source, dx, dy)| source == Region && (dy > 0 || (dy == 0 && dx >= 0)))
    {
        return Err(Jbig2Error::InvalidData(
            "RA1 outside the field of T.88 Figure 7".into(),
        ));
    }
    if image.width == 0 && !params.tpgron {
        return Ok(());
    }
    let context = Window::new(pixels);
    let tpgr = params.tpgron.then(|| Window::new(TPGR.into_iter()));

    let reference = params.bitmap;
    let offset = (params.dx, params.dy);
    let stride = image.stride as usize;
    let mut ltp = false;
    for y in 0..image.height as usize {
        work::step(1);
        if params.tpgron {
            ltp ^= state.decode(&mut gr_stats[sltp_cx])? != 0;
        }
        let start = y * stride;
        image.data[start..start + stride].fill(0);
        let taps = context.taps(image, reference, y, offset);
        let predict = match &tpgr {
            Some(tpgr) if ltp => Some(tpgr.taps(image, reference, y, offset)),
            _ => None,
        };
        let row = Row {
            region: &mut image.data,
            reference: &reference.data,
            start,
            width: image.width as usize,
        };
        row.decode(state, gr_stats, &taps, predict.as_ref())?;
    }
    Ok(())
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Source {
    #[default]
    Region,
    Reference,
}

#[derive(Clone, Copy)]
enum Pixel {
    Fixed(Source, i8, i8),
    At(Source, usize),
}

impl Pixel {
    fn locate(self, grat: &[i8; 4]) -> (Source, i8, i8) {
        match self {
            Fixed(source, dx, dy) => (source, dx, dy),
            At(source, at) => (source, grat[2 * at], grat[2 * at + 1]),
        }
    }
}

const TEMPLATE_0: [Pixel; 13] = [
    At(Region, 0),
    Fixed(Region, 0, -1),
    Fixed(Region, 1, -1),
    Fixed(Region, -1, 0),
    At(Reference, 1),
    Fixed(Reference, 0, -1),
    Fixed(Reference, 1, -1),
    Fixed(Reference, -1, 0),
    Fixed(Reference, 0, 0),
    Fixed(Reference, 1, 0),
    Fixed(Reference, -1, 1),
    Fixed(Reference, 0, 1),
    Fixed(Reference, 1, 1),
];

const TEMPLATE_1: [Pixel; 10] = [
    Fixed(Region, -1, -1),
    Fixed(Region, 0, -1),
    Fixed(Region, 1, -1),
    Fixed(Region, -1, 0),
    Fixed(Reference, 0, -1),
    Fixed(Reference, -1, 0),
    Fixed(Reference, 0, 0),
    Fixed(Reference, 1, 0),
    Fixed(Reference, 0, 1),
    Fixed(Reference, 1, 1),
];

const TPGR: [(Source, i8, i8); 9] = [
    (Reference, -1, -1),
    (Reference, 0, -1),
    (Reference, 1, -1),
    (Reference, -1, 0),
    (Reference, 0, 0),
    (Reference, 1, 0),
    (Reference, -1, 1),
    (Reference, 0, 1),
    (Reference, 1, 1),
];

const TEMPLATES: [(&[Pixel], usize); 2] = [
    (&TEMPLATE_0, 0b0000_000010000),
    (&TEMPLATE_1, 0b0000_001000),
];

const MAX_RUNS: usize = TEMPLATE_0.len();

#[derive(Clone, Copy, Default)]
struct Run {
    source: Source,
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

struct Window {
    runs: [Run; MAX_RUNS],
    count: usize,
    keep: u32,
}

impl Window {
    fn new(pixels: impl ExactSizeIterator<Item = (Source, i8, i8)>) -> Self {
        let mut runs = [Run::default(); MAX_RUNS];
        let mut count = 0;
        let last = pixels.len() - 1;
        for (i, (source, dx, dy)) in pixels.enumerate() {
            let (dx, dy) = (i64::from(dx), i64::from(dy));
            let shift = (last - i) as u32;
            match runs[..count].last_mut() {
                Some(run) if run.source == source && run.dy == dy && run.enter() == dx => {
                    run.len += 1;
                    run.shift = shift;
                }
                _ => {
                    runs[count] = Run {
                        source,
                        dx,
                        dy,
                        len: 1,
                        shift,
                    };
                    count += 1;
                }
            }
        }
        let keep = runs[..count].iter().fold(0, |keep, run| {
            keep | ((1 << run.len) - 1) << run.shift & !(1 << run.shift)
        });
        Window { runs, count, keep }
    }

    fn taps(
        &self,
        region: &Jbig2Image,
        reference: &Jbig2Image,
        y: usize,
        (offset_x, offset_y): (i64, i64),
    ) -> Taps<'_> {
        let mut taps = [Tap::default(); MAX_RUNS];
        for (tap, run) in taps.iter_mut().zip(&self.runs[..self.count]) {
            *tap = match run.source {
                Region => Tap::new(run, region, y as i64 + run.dy, 0),
                Reference => Tap::new(run, reference, y as i64 + run.dy - offset_y, offset_x),
            };
        }
        Taps { taps, window: self }
    }
}

struct Taps<'a> {
    taps: [Tap; MAX_RUNS],
    window: &'a Window,
}

impl Taps<'_> {
    fn get(&self) -> &[Tap] {
        &self.taps[..self.window.count]
    }
}

#[derive(Clone, Copy, Default)]
struct Tap {
    row: usize,
    limit: u64,
    run: Run,
}

impl Tap {
    fn new(run: &Run, image: &Jbig2Image, line: i64, offset_x: i64) -> Self {
        let (row, limit) = match u32::try_from(line) {
            Ok(line) if line < image.height => (
                line as usize * image.stride as usize,
                u64::from(image.width),
            ),
            _ => (0, 0),
        };
        Tap {
            row,
            limit,
            run: Run {
                dx: run.dx - offset_x,
                ..*run
            },
        }
    }
}

struct Row<'a> {
    region: &'a mut [u8],
    reference: &'a [u8],
    start: usize,
    width: usize,
}

impl Row<'_> {
    fn pixel(&self, tap: &Tap, x: i64) -> u32 {
        if (x as u64) < tap.limit {
            let data = match tap.run.source {
                Region => &*self.region,
                Reference => self.reference,
            };
            let x = x as usize;
            u32::from(data[tap.row + x / 8] >> (7 - x % 8) & 1)
        } else {
            0
        }
    }

    fn gather(&self, taps: &Taps) -> u32 {
        taps.get().iter().fold(0, |cx, tap| {
            let run = &tap.run;
            (0..run.len).fold(cx, |cx, i| {
                cx | self.pixel(tap, run.dx + i64::from(i)) << (run.shift + run.len - 1 - i)
            })
        })
    }

    fn slide(&self, taps: &Taps, cx: u32, x: usize) -> u32 {
        taps.get()
            .iter()
            .fold(cx << 1 & taps.window.keep, |cx, tap| {
                cx | self.pixel(tap, x as i64 + tap.run.enter()) << tap.run.shift
            })
    }

    fn decode(
        self,
        state: &mut ArithState,
        gr_stats: &mut [ArithCx],
        taps: &Taps,
        predict: Option<&Taps>,
    ) -> Result<()> {
        let mut cx = self.gather(taps);
        let mut neighbourhood = predict.map(|tpgr| self.gather(tpgr));
        for x in 0..self.width {
            let value = match neighbourhood {
                Some(0) => 0,
                Some(0x1FF) => 1,
                _ => state.decode(&mut gr_stats[cx as usize])?,
            };
            if value != 0 {
                self.region[self.start + x / 8] |= 0x80 >> (x % 8);
            }
            cx = self.slide(taps, cx, x);
            if let (Some(neighbourhood), Some(tpgr)) = (&mut neighbourhood, predict) {
                *neighbourhood = self.slide(tpgr, *neighbourhood, x);
            }
        }
        Ok(())
    }
}
