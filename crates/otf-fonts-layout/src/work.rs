//! A limit on the work of one call (D41).

use core::cell::Cell;

use crate::Error;

/// What a call may still do before it stops with [`Error::TooMuchWork`].
///
/// A step is about a byte of text, a glyph or a piece of a box that is looked
/// at or placed. Work is counted before it is done, a line or a list at a
/// time, so a call goes over its limit by none of the lines it sets.
#[derive(Debug)]
pub(crate) struct Work {
    max: u64,
    left: Cell<u64>,
}

impl Work {
    pub fn new(max: u64) -> Self {
        Self {
            max,
            left: Cell::new(max),
        }
    }

    /// Counts `steps`, or fails if fewer are left.
    pub fn spend(&self, steps: usize) -> Result<(), Error> {
        let left = self.left.get().checked_sub(steps as u64);
        self.left.set(left.unwrap_or(0));
        match left {
            Some(_) => Ok(()),
            None => Err(Error::TooMuchWork { max: self.max }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_at_the_limit_and_stays_stopped() {
        let work = Work::new(10);
        assert_eq!(work.spend(4), Ok(()));
        assert_eq!(work.spend(6), Ok(()));
        assert_eq!(work.spend(0), Ok(()));
        let stopped = Err(Error::TooMuchWork { max: 10 });
        assert_eq!(work.spend(1), stopped);
        assert_eq!(work.spend(usize::MAX), stopped);
    }
}
