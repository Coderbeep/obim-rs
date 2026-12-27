//! Passwords move from the masked field to a single PDFKit call. They are
//! never cloned into a Source, worker cache, error, editor or undo history.
use std::{fmt, io, ops::Range};
use zeroize::Zeroizing;

// Keep the field in a single allocation so growing it doesn't abandon copies
// of the previous characters. Drop zeroes the entire allocation.
const MAX_BYTES: usize = 16 * 1024;

pub(super) struct Password(Zeroizing<String>);

impl Default for Password {
    fn default() -> Self {
        Self(Zeroizing::new(String::with_capacity(MAX_BYTES)))
    }
}

impl Password {
    pub fn text(&self) -> &str {
        &self.0
    }

    pub fn replace(&mut self, bytes: Range<usize>, text: &str) -> bool {
        if self.0.get(bytes.clone()).is_none()
            || self.0.len() - bytes.len() + text.len() > MAX_BYTES
            || text.contains(['\n', '\r', '\0'])
        {
            return false;
        }
        self.0.replace_range(bytes, text);
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Required {
    Needed,
    Incorrect,
}

impl Required {
    pub fn error(self) -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, self)
    }

    pub fn from_error(error: &io::Error) -> Option<Self> {
        error.get_ref()?.downcast_ref::<Self>().copied()
    }
}

impl fmt::Display for Required {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Needed => "This PDF is password protected",
            Self::Incorrect => "That password was not accepted",
        })
    }
}

impl std::error::Error for Required {}
