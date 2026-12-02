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
}

impl fmt::Display for Jbig2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Jbig2Error::InvalidData(msg) => write!(f, "invalid data: {msg}"),
            Jbig2Error::UnsupportedFeature(msg) => write!(f, "unsupported feature: {msg}"),
            Jbig2Error::InternalError(msg) => write!(f, "internal error: {msg}"),
            Jbig2Error::LimitExceeded => write!(f, "allocation limit exceeded"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for Jbig2Error {}

pub type Result<T> = core::result::Result<T, Jbig2Error>;
