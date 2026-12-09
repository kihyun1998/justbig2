use alloc::vec;
use alloc::vec::Vec;

use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeOp {
    Or = 0,
    And = 1,
    Xor = 2,
    Xnor = 3,
    Replace = 4,
}

impl ComposeOp {
    pub(crate) fn from_u8(op: u8) -> Option<Self> {
        match op {
            0 => Some(ComposeOp::Or),
            1 => Some(ComposeOp::And),
            2 => Some(ComposeOp::Xor),
            3 => Some(ComposeOp::Xnor),
            4 => Some(ComposeOp::Replace),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Jbig2Image {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub data: Vec<u8>,
}

impl Jbig2Image {
    /// Create a blank image.
    ///
    /// # Panics
    ///
    /// Panics if the image would hold more than `u32::MAX` bytes; use
    /// [`try_new`](Jbig2Image::try_new) to get an error instead.
    pub fn new(width: u32, height: u32) -> Self {
        Self::try_new(width, height, &mut Budget::unlimited()).expect("image size overflows u32")
    }

    /// Create a blank image, charging its bytes to `budget` before
    /// allocating.
    ///
    /// Fails with [`Jbig2Error::InvalidData`] if the image would hold more
    /// than `u32::MAX` bytes, and with [`Jbig2Error::LimitExceeded`] if the
    /// budget has fewer bytes left than the image needs.
    pub fn try_new(width: u32, height: u32, budget: &mut Budget) -> Result<Self> {
        let (stride, len) = layout(width, height)?;
        budget.charge(len)?;
        Ok(Jbig2Image {
            width,
            height,
            stride,
            data: vec![0u8; len],
        })
    }

    pub fn get_pixel(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let byte_idx = (y * self.stride + x / 8) as usize;
        let bit_idx = 7 - (x % 8);
        (self.data[byte_idx] >> bit_idx) & 1
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, v: u8) {
        if x >= self.width || y >= self.height {
            return;
        }
        let byte_idx = (y * self.stride + x / 8) as usize;
        let bit_idx = 7 - (x % 8);
        if v != 0 {
            self.data[byte_idx] |= 1 << bit_idx;
        } else {
            self.data[byte_idx] &= !(1 << bit_idx);
        }
    }

    pub fn clear(&mut self, v: u8) {
        let fill = if v != 0 { 0xFF } else { 0x00 };
        self.data.fill(fill);
    }

    /// Resize the image, preserving existing content. New rows are filled with `fill_value`.
    ///
    /// # Panics
    ///
    /// Panics if the image would hold more than `u32::MAX` bytes; use
    /// [`try_resize`](Jbig2Image::try_resize) to get an error instead.
    pub fn resize(&mut self, new_width: u32, new_height: u32, fill_black: bool) {
        self.try_resize(new_width, new_height, fill_black, &mut Budget::unlimited())
            .expect("image size overflows u32")
    }

    /// Resize the image, preserving existing content, charging the bytes it
    /// adds to `budget` before allocating them.
    ///
    /// Fails as [`try_new`](Jbig2Image::try_new) does, leaving the image
    /// unchanged.
    pub fn try_resize(
        &mut self,
        new_width: u32,
        new_height: u32,
        fill_black: bool,
        budget: &mut Budget,
    ) -> Result<()> {
        let (new_stride, new_len) = layout(new_width, new_height)?;
        let fill = if fill_black { 0xFF } else { 0x00 };

        if new_stride == self.stride {
            budget.charge(new_len.saturating_sub(self.data.len()))?;
            self.data.resize(new_len, fill);
        } else {
            budget.charge(new_len)?;
            let mut new_data = vec![fill; new_len];
            let copy_rows = self.height.min(new_height);
            let copy_bytes = self.stride.min(new_stride) as usize;
            for row in 0..copy_rows {
                let src_off = (row * self.stride) as usize;
                let dst_off = (row * new_stride) as usize;
                new_data[dst_off..dst_off + copy_bytes]
                    .copy_from_slice(&self.data[src_off..src_off + copy_bytes]);
            }
            self.data = new_data;
        }

        self.width = new_width;
        self.height = new_height;
        self.stride = new_stride;
        Ok(())
    }

    /// Combine `src` onto this image with its top-left pixel at (`dx`, `dy`),
    /// using `op`.
    ///
    /// The part of `src` that falls outside this image is clipped; a `src`
    /// entirely outside it leaves the image unchanged.
    pub fn compose(&mut self, src: &Jbig2Image, dx: i64, dy: i64, op: ComposeOp) -> Result<()> {
        let columns = overlap(dx, src.width, self.width);
        let rows = overlap(dy, src.height, self.height);
        let ((src_x_start, dst_x_start, copy_w), (src_y_start, dst_y_start, copy_h)) =
            match (columns, rows) {
                (Some(columns), Some(rows)) => (columns, rows),
                _ => return Ok(()),
            };

        for row in 0..copy_h {
            for col in 0..copy_w {
                let sv = src.get_pixel(src_x_start + col, src_y_start + row);
                let sx = dst_x_start + col;
                let sy = dst_y_start + row;
                let dv = self.get_pixel(sx, sy);
                let result = match op {
                    ComposeOp::Or => dv | sv,
                    ComposeOp::And => dv & sv,
                    ComposeOp::Xor => dv ^ sv,
                    ComposeOp::Xnor => (dv ^ sv) ^ 1,
                    ComposeOp::Replace => sv,
                };
                self.set_pixel(sx, sy, result);
            }
        }
        Ok(())
    }
}

fn overlap(offset: i64, src_len: u32, dst_len: u32) -> Option<(u32, u32, u32)> {
    let start = offset.max(0);
    let end = offset
        .saturating_add(i64::from(src_len))
        .min(i64::from(dst_len));
    if start >= end {
        return None;
    }
    Some((
        u32::try_from(start - offset).ok()?,
        u32::try_from(start).ok()?,
        u32::try_from(end - start).ok()?,
    ))
}

fn layout(width: u32, height: u32) -> Result<(u32, usize)> {
    let stride = width / 8 + u32::from(width % 8 != 0);
    let len = stride
        .checked_mul(height)
        .ok_or_else(|| Jbig2Error::InvalidData("image size overflows u32".into()))?;
    let len = usize::try_from(len)
        .ok()
        .filter(|&len| len <= isize::MAX as usize)
        .ok_or_else(|| Jbig2Error::InvalidData("image size overflows isize".into()))?;
    Ok((stride, len))
}
