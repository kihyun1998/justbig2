use alloc::collections::BinaryHeap;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Reverse;
use core::ops::{Index, IndexMut};

use crate::budget::Budget;
use crate::decoder::StoredSegment;
use crate::error::Result;
use crate::image::Jbig2Image;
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

const NO_NODE: usize = 0;

struct Node {
    number: u32,
    next_by_bit: [usize; 2],
}

enum Place {
    Taken(usize),
    After { node: usize, bit: usize },
    Root,
}

#[derive(Default)]
struct ByNumber {
    nodes: Vec<Node>,
}

impl ByNumber {
    fn with_room_for(n: usize) -> Self {
        ByNumber {
            nodes: Vec::with_capacity(n),
        }
    }

    fn make_room(&mut self, budget: &mut Budget) -> Result<()> {
        budget.make_room(&mut self.nodes)
    }

    fn place(&self, number: u32) -> Place {
        if self.nodes.is_empty() {
            return Place::Root;
        }
        let mut index = 0;
        let mut bits = number;
        loop {
            work::step(1);
            let node = &self.nodes[index];
            if node.number == number {
                return Place::Taken(index);
            }
            let bit = (bits & 1) as usize;
            bits >>= 1;
            match node.next_by_bit[bit] {
                NO_NODE => return Place::After { node: index, bit },
                next => index = next,
            }
        }
    }

    fn find(&self, number: u32) -> Option<usize> {
        match self.place(number) {
            Place::Taken(index) => Some(index),
            Place::After { .. } | Place::Root => None,
        }
    }

    fn push(&mut self, number: u32) {
        if let Place::After { node, bit } = self.place(number) {
            self.nodes[node].next_by_bit[bit] = self.nodes.len();
        }
        self.nodes.push(Node {
            number,
            next_by_bit: [NO_NODE; 2],
        });
    }
}

#[derive(Default)]
pub(crate) struct Segments {
    list: Vec<StoredSegment>,
    header_lengths: Vec<usize>,
    by_number: ByNumber,
}

impl Segments {
    pub(crate) fn already_decoded(list: Vec<StoredSegment>) -> Self {
        let mut by_number = ByNumber::with_room_for(list.len());
        list.iter()
            .for_each(|segment| by_number.push(segment.header.number));
        Segments {
            header_lengths: vec![0; list.len()],
            list,
            by_number,
        }
    }

    pub(crate) fn push(
        &mut self,
        segment: StoredSegment,
        header_length: usize,
        budget: &mut Budget,
    ) -> Result<()> {
        budget.make_room(&mut self.list)?;
        budget.make_room(&mut self.header_lengths)?;
        self.by_number.make_room(budget)?;
        self.by_number.push(segment.header.number);
        self.list.push(segment);
        self.header_lengths.push(header_length);
        Ok(())
    }

    pub(crate) fn get(&self, index: usize) -> Option<&StoredSegment> {
        self.list.get(index)
    }

    pub(crate) fn find(&self, number: u32) -> Option<&StoredSegment> {
        self.by_number.find(number).map(|index| &self.list[index])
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
    by_number: ByNumber,
    first_open: usize,
    complete: BinaryHeap<Reverse<usize>>,
}

impl Pages {
    pub(crate) fn begin(&mut self, page: Page, budget: &mut Budget) -> Result<()> {
        budget.make_room(&mut self.list)?;
        self.by_number.make_room(budget)?;
        let room = self.list.capacity();
        if self.complete.capacity() < room {
            budget.charge_items::<Reverse<usize>>(room, "page list overflows")?;
            self.complete.reserve_exact(room - self.complete.len());
        }
        self.by_number.push(page.number);
        self.list.push(DecodedPage {
            page,
            last_row_modified: None,
            region_since_end_row: false,
        });
        Ok(())
    }

    pub(crate) fn complete(&mut self, index: usize, budget: &mut Budget) -> Result<()> {
        self.list[index].page.try_complete(budget)?;
        self.complete.push(Reverse(index));
        while self.first_open().is_some_and(|index| !self.is_open(index)) {
            work::step(1);
            self.first_open += 1;
        }
        Ok(())
    }

    pub(crate) fn completed(&self) -> usize {
        self.complete.len()
    }

    pub(crate) fn find(&self, number: u32) -> Option<usize> {
        self.by_number.find(number)
    }

    pub(crate) fn is_open(&self, index: usize) -> bool {
        self.list[index].page.state == PageState::New
    }

    pub(crate) fn first_open(&self) -> Option<usize> {
        (self.first_open < self.list.len()).then_some(self.first_open)
    }

    pub(crate) fn hand_out(&mut self) -> Option<Jbig2Image> {
        work::step(1);
        let Reverse(index) = self.complete.pop()?;
        let page = &mut self.list[index].page;
        page.state = PageState::Returned;
        let mut image = page.image.take()?;
        image.data.shrink_to_fit();
        Some(image)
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
