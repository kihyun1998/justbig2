use core::fmt;
extern crate alloc;
use alloc::string::String;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Jbig2Error {
    InvalidData(String),
    UnsupportedFeature(String),
    InternalError(String),
    /// The decode would allocate more than the limit given to a
    /// `*_with_limit` function. Raised before the allocation.
    LimitExceeded,
    /// A text region, halftone region or symbol dictionary segment would draw
    /// more than 64 bytes, or place more than 8 symbol instances, for each
    /// byte of the segment and of the bitmaps it has drawn on so far: the
    /// bitmap of a region, or those of a dictionary's symbols made of several
    /// instances, in the order they are coded. ITU-T T.88 permits such a
    /// segment; it is refused, with or without a limit, because the work would
    /// otherwise not be bounded by the input and the bitmaps.
    ExcessiveWork,
}

impl fmt::Display for Jbig2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Jbig2Error::InvalidData(msg) => write!(f, "invalid data: {msg}"),
            Jbig2Error::UnsupportedFeature(msg) => write!(f, "unsupported feature: {msg}"),
            Jbig2Error::InternalError(msg) => write!(f, "internal error: {msg}"),
            Jbig2Error::LimitExceeded => write!(f, "allocation limit exceeded"),
            Jbig2Error::ExcessiveWork => write!(
                f,
                "segment draws too much for its size and the bitmaps it draws on"
            ),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for Jbig2Error {}

pub type Result<T> = core::result::Result<T, Jbig2Error>;
