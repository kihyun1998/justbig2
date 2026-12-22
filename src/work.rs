use crate::budget::Budget;
use crate::error::{Jbig2Error, Result};

const DRAWN_PER_BYTE: u64 = 64;
const INSTANCES_PER_BYTE: u64 = 8;

pub(crate) struct Allowance {
    bytes_left: u64,
    instances_left: u64,
}

impl Allowance {
    pub(crate) fn unlimited() -> Self {
        Allowance {
            bytes_left: u64::MAX,
            instances_left: u64::MAX,
        }
    }

    pub(crate) fn for_segment(length: usize) -> Self {
        let mut allowance = Allowance {
            bytes_left: 0,
            instances_left: 0,
        };
        allowance.extend(length);
        allowance
    }

    pub(crate) fn extend(&mut self, bytes: usize) {
        let more = |per_byte| (bytes as u64).saturating_mul(per_byte);
        self.bytes_left = self.bytes_left.saturating_add(more(DRAWN_PER_BYTE));
        self.instances_left = self.instances_left.saturating_add(more(INSTANCES_PER_BYTE));
    }

    pub(crate) fn draw(&mut self, bytes: u64) -> Result<()> {
        spend(&mut self.bytes_left, bytes)
    }

    pub(crate) fn place_instance(&mut self) -> Result<()> {
        spend(&mut self.instances_left, 1)
    }
}

fn spend(left: &mut u64, amount: u64) -> Result<()> {
    *left = left.checked_sub(amount).ok_or(Jbig2Error::ExcessiveWork)?;
    Ok(())
}

pub(crate) struct Limits<'b> {
    pub(crate) budget: &'b mut Budget,
    pub(crate) allowance: Allowance,
}

#[cfg(test)]
std::thread_local! {
    static STEPS: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

#[inline]
pub(crate) fn step(passes: usize) {
    #[cfg(test)]
    STEPS.with(|steps| steps.set(steps.get() + passes as u64));
    #[cfg(not(test))]
    let _ = passes;
}

#[cfg(test)]
pub(crate) fn steps_of<T>(run: impl FnOnce() -> T) -> (T, u64) {
    let before = STEPS.with(|steps| steps.get());
    let value = run();
    (value, STEPS.with(|steps| steps.get()) - before)
}
