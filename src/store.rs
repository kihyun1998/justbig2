use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::ops::{Index, IndexMut};

use crate::budget::Budget;
use crate::decoder::StoredSegment;
use crate::error::Result;
use crate::page::{Page, PageState};
use crate::work;

#[derive(Default)]
pub(crate) struct Unread {
    bytes: Vec<u8>,
    read: usize,
}

impl Unread {
    pub(crate) fn push(&mut self, data: &[u8]) {
        if self.read > 0 {
            work::step(self.unread().len());
            self.bytes.drain(..self.read);
            self.read = 0;
        }
        self.bytes.extend_from_slice(data);
    }

    pub(crate) fn unread(&self) -> &[u8] {
        &self.bytes[self.read..]
    }

    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn skip(&mut self, length: usize) {
        self.read += length;
    }

    pub(crate) fn take(&mut self, length: usize) -> Vec<u8> {
        let taken = self.unread()[..length].to_vec();
        self.skip(length);
        taken
    }

    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
        self.read = 0;
    }
}

#[derive(Default)]
pub(crate) struct Segments {
    list: Vec<StoredSegment>,
    header_lengths: Vec<usize>,
    first_by_number: BTreeMap<u32, usize>,
}

impl Segments {
    pub(crate) fn already_decoded(list: Vec<StoredSegment>) -> Self {
        let mut segments = Segments::default();
        list.into_iter()
            .for_each(|segment| segments.push(segment, 0));
        segments
    }

    pub(crate) fn push(&mut self, segment: StoredSegment, header_length: usize) {
        self.first_by_number
            .entry(segment.header.number)
            .or_insert(self.list.len());
        self.list.push(segment);
        self.header_lengths.push(header_length);
    }

    pub(crate) fn get(&self, index: usize) -> Option<&StoredSegment> {
        self.list.get(index)
    }

    pub(crate) fn find(&self, number: u32) -> Option<&StoredSegment> {
        work::step(1);
        self.first_by_number
            .get(&number)
            .map(|&index| &self.list[index])
    }

    pub(crate) fn length(&self, index: usize) -> usize {
        self.header_lengths[index] + self.list[index].data.len()
    }

    pub(crate) fn into_list(self) -> Vec<StoredSegment> {
        self.list
    }
}

impl Index<usize> for Segments {
    type Output = StoredSegment;

    fn index(&self, index: usize) -> &StoredSegment {
        &self.list[index]
    }
}

impl IndexMut<usize> for Segments {
    fn index_mut(&mut self, index: usize) -> &mut StoredSegment {
        &mut self.list[index]
    }
}

pub(crate) struct DecodedPage {
    pub(crate) page: Page,
    pub(crate) last_row_modified: Option<u64>,
    pub(crate) region_since_end_row: bool,
}

#[derive(Default)]
pub(crate) struct Pages {
    list: Vec<DecodedPage>,
    by_number: BTreeMap<u32, usize>,
    open: BTreeSet<usize>,
    complete: BTreeSet<usize>,
}

impl Pages {
    pub(crate) fn begin(&mut self, page: Page) {
        let index = self.list.len();
        self.by_number.insert(page.number, index);
        self.open.insert(index);
        self.list.push(DecodedPage {
            page,
            last_row_modified: None,
            region_since_end_row: false,
        });
    }

    pub(crate) fn complete(&mut self, index: usize, budget: &mut Budget) -> Result<()> {
        self.list[index].page.try_complete(budget)?;
        self.open.remove(&index);
        self.complete.insert(index);
        Ok(())
    }

    pub(crate) fn find(&self, number: u32) -> Option<usize> {
        work::step(1);
        self.by_number.get(&number).copied()
    }

    pub(crate) fn is_open(&self, index: usize) -> bool {
        self.list[index].page.state == PageState::New
    }

    pub(crate) fn first_open(&self) -> Option<usize> {
        work::step(1);
        self.open.first().copied()
    }

    pub(crate) fn hand_out(&mut self) -> Option<&Page> {
        work::step(1);
        let page = &mut self.list[self.complete.pop_first()?].page;
        page.state = PageState::Returned;
        Some(page)
    }
}

impl Index<usize> for Pages {
    type Output = DecodedPage;

    fn index(&self, index: usize) -> &DecodedPage {
        &self.list[index]
    }
}

impl IndexMut<usize> for Pages {
    fn index_mut(&mut self, index: usize) -> &mut DecodedPage {
        &mut self.list[index]
    }
}
