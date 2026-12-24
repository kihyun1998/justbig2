//! JBIG2 page composition (ITU-T T.88 7.4.8 to 7.4.10, 8.2).

use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};
use crate::image::{ComposeOp, Jbig2Image};

pub(crate) const UNKNOWN_HEIGHT: u32 = 0xFFFF_FFFF;

/// Where a page is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageState {
    /// No page information segment has been read into it.
    Free,
    /// Its page information segment has been read and it is not yet complete.
    New,
    /// Its end of page segment has been read, or
    /// [`Decoder::finish`](crate::Decoder::finish) has ended the input.
    Complete,
    /// Handed out by [`Decoder::page_out`](crate::Decoder::page_out).
    Returned,
    /// Not used by this crate.
    Released,
}

/// A JBIG2 page: its page information (T.88 7.4.8) and its page buffer.
#[derive(Debug, Clone)]
pub struct Page {
    pub state: PageState,
    /// The page association number of the page's segments (7.2.6).
    pub number: u32,
    pub width: u32,
    /// The page bitmap height. `0xFFFFFFFF` while the height is unknown
    /// (7.4.8.2); once such a page is complete, its actual height.
    pub height: u32,
    pub x_resolution: u32,
    pub y_resolution: u32,
    /// The page segment flags (7.4.8.5).
    pub flags: u8,
    /// Bit 15 of the page striping information (7.4.8.6).
    pub striped: bool,
    /// The maximum stripe size, bits 0 to 14 of the page striping information.
    pub stripe_size: u16,
    /// The end row of the last end of stripe segment (7.4.10), `None` before
    /// the first.
    pub end_row: Option<u32>,
    /// The page buffer. A page of unknown height holds the rows its regions
    /// have reached so far.
    pub image: Option<Jbig2Image>,
}

impl Default for Page {
    fn default() -> Self {
        Self::new()
    }
}

impl Page {
    pub fn new() -> Self {
        Page {
            state: PageState::Free,
            number: 0,
            width: 0,
            height: UNKNOWN_HEIGHT,
            x_resolution: 0,
            y_resolution: 0,
            flags: 0,
            striped: false,
            stripe_size: 0,
            end_row: None,
            image: None,
        }
    }

    /// Read a page information segment's data (T.88 7.4.8) and create the
    /// page buffer, filled with the page's default pixel value (8.2).
    pub fn parse_info(&mut self, page_number: u32, data: &[u8]) -> Result<()> {
        self.parse_info_with_budget(page_number, data, &mut Budget::unlimited())
    }

    /// [`parse_info`](Page::parse_info), charging the page buffer to `budget`
    /// before allocating it.
    ///
    /// A page whose height is unknown and that is not striped is
    /// `InvalidData`, as 7.4.8.6 requires such a page to be striped. A page
    /// that might contain coloured segments is `UnsupportedFeature`. On an
    /// error the page is left unchanged.
    pub fn parse_info_with_budget(
        &mut self,
        page_number: u32,
        data: &[u8],
        budget: &mut Budget,
    ) -> Result<()> {
        if data.len() < 19 {
            return Err(Jbig2Error::InvalidData(
                "page information segment too short".into(),
            ));
        }
        let field =
            |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        let width = field(0);
        let height = field(4);
        let x_resolution = field(8);
        let y_resolution = field(12);
        let flags = data[16];
        let striping = u16::from_be_bytes([data[17], data[18]]);
        if flags & 0x80 != 0 {
            return Err(Jbig2Error::UnsupportedFeature("color segments".into()));
        }
        let striped = striping & 0x8000 != 0;
        if height == UNKNOWN_HEIGHT && !striped {
            return Err(Jbig2Error::InvalidData(
                "page of unknown height is not striped".into(),
            ));
        }

        let rows = if height == UNKNOWN_HEIGHT { 0 } else { height };
        let mut image = Jbig2Image::try_new(width, rows, budget)?;
        if flags & 0x04 != 0 {
            image.clear(1);
        }

        *self = Page {
            state: PageState::New,
            number: page_number,
            width,
            height,
            x_resolution,
            y_resolution,
            flags,
            striped,
            stripe_size: striping & 0x7FFF,
            end_row: None,
            image: Some(image),
        };
        Ok(())
    }

    /// Combine a region's bitmap with the page buffer at (`x`, `y`) using
    /// `op` (8.2 step 5 a).
    pub fn add_result(&mut self, src: &Jbig2Image, x: u32, y: u32, op: ComposeOp) -> Result<()> {
        self.add_result_with_budget(src, x, y, op, &mut Budget::unlimited())
    }

    /// [`add_result`](Page::add_result), charging a page of unknown height's
    /// growth to `budget` before allocating it.
    ///
    /// A page of unknown height grows to hold every row the region modifies,
    /// filled with the page's default pixel value. The part of the region
    /// outside the page is clipped.
    pub fn add_result_with_budget(
        &mut self,
        src: &Jbig2Image,
        x: u32,
        y: u32,
        op: ComposeOp,
        budget: &mut Budget,
    ) -> Result<()> {
        let rows = self.rows_modified(x, y, src.width, src.height);
        self.compose_rows(src, x, y, op, rows, budget)
    }

    pub(crate) fn compose_rows(
        &mut self,
        src: &Jbig2Image,
        x: u32,
        y: u32,
        op: ComposeOp,
        rows: Option<(u64, u64)>,
        budget: &mut Budget,
    ) -> Result<()> {
        let default_pixel = self.default_pixel();
        let unknown_height = self.height == UNKNOWN_HEIGHT;
        let image = self
            .image
            .as_mut()
            .ok_or_else(|| Jbig2Error::InvalidData("page has no image".into()))?;
        if let (true, Some((_, last))) = (unknown_height, rows) {
            if last >= u64::from(image.height) {
                let height = u32::try_from(last + 1)
                    .map_err(|_| Jbig2Error::InvalidData("image size overflows u32".into()))?;
                image.try_resize(image.width, height, default_pixel, budget)?;
            }
        }
        image.compose(src, i64::from(x), i64::from(y), op)
    }

    pub(crate) fn contents_of(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        budget: &mut Budget,
    ) -> Result<Jbig2Image> {
        let image = self
            .image
            .as_ref()
            .ok_or_else(|| Jbig2Error::InvalidData("page has no image".into()))?;
        let width = width.min(self.width.saturating_sub(x));
        let height = if self.height == UNKNOWN_HEIGHT {
            height
        } else {
            height.min(self.height.saturating_sub(y))
        };
        let mut contents = Jbig2Image::try_new(width, height, budget)?;
        if self.default_pixel() {
            contents.clear(1);
        }
        contents.compose(image, -i64::from(x), -i64::from(y), ComposeOp::Replace)?;
        Ok(contents)
    }

    pub(crate) fn rows_modified(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Option<(u64, u64)> {
        if width == 0 || height == 0 || x >= self.width {
            return None;
        }
        let first = u64::from(y);
        let mut last = first + u64::from(height) - 1;
        if self.height != UNKNOWN_HEIGHT {
            if first >= u64::from(self.height) {
                return None;
            }
            last = last.min(u64::from(self.height) - 1);
        }
        Some((first, last))
    }

    pub(crate) fn last_row_of_next_stripe(&self) -> u64 {
        u64::from(self.end_row.unwrap_or(0)) + u64::from(self.stripe_size)
    }

    /// Mark the page complete (its end of page segment, 7.4.9).
    ///
    /// # Panics
    ///
    /// Panics where [`try_complete`](Page::try_complete) fails.
    pub fn complete(&mut self) {
        if let Err(error) = self.try_complete(&mut Budget::unlimited()) {
            panic!("page cannot be completed: {error}");
        }
    }

    /// Mark the page complete. A page whose height was unknown takes its
    /// height from its last end row, the last row of the page (7.4.9): its
    /// buffer grows to that row, filled with the default pixel value, and
    /// the growth is charged to `budget` before it is allocated.
    ///
    /// For a page whose height was unknown, fails with `InvalidData` when no
    /// end row has been set (7.4.9 requires an end of stripe segment), when
    /// a row below the end row has been drawn (7.4.10), or when the bitmap
    /// of that height would pass `u32::MAX` bytes, and as
    /// [`Jbig2Image::try_resize`] does, leaving the page unchanged.
    pub fn try_complete(&mut self, budget: &mut Budget) -> Result<()> {
        let default_pixel = self.default_pixel();
        if let (UNKNOWN_HEIGHT, Some(image)) = (self.height, self.image.as_mut()) {
            let end_row = self.end_row.ok_or_else(|| {
                Jbig2Error::InvalidData("page of unknown height has no end row".into())
            })?;
            let height = end_row
                .checked_add(1)
                .ok_or_else(|| Jbig2Error::InvalidData("image size overflows u32".into()))?;
            if image.height > height {
                return Err(Jbig2Error::InvalidData(
                    "page of unknown height has rows drawn below its last end row".into(),
                ));
            }
            image.try_resize(image.width, height, default_pixel, budget)?;
            self.height = height;
        }
        self.state = PageState::Complete;
        Ok(())
    }

    /// Record the end row of an end of stripe segment (7.4.10).
    pub fn set_end_row(&mut self, end_row: u32) {
        self.end_row = Some(end_row);
    }

    fn default_pixel(&self) -> bool {
        self.flags & 0x04 != 0
    }
}
