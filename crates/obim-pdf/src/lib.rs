//! Portable PDF reading, citation and highlight rules for Obim.
//!
//! A host opens one immutable snapshot and supplies a [Backend]. A [Document]
//! keeps bounded text and annotation caches on that backend's owning thread.
//! The caller owns passwords, rendering, resource lifetimes and durable writes.
//!
//! A host can also use layout and page transforms without opening a document.
//!
//! ```
//! use obim_pdf::{geometry::Projection, layout::{Layout, Position, Size}};
//! let size = Size { width: 400., height: 600. };
//! let page = Projection { matrix: [1.,0.,0.,1.,-20.,-50.], size };
//! let layout = Layout::new(&[size], Size { width: 432., height: 632. }, Position::default()).unwrap();
//! let hit = layout.hit(116., 166., true).unwrap();
//! assert_eq!(hit.page, 0);
//! assert_eq!(page.pdf_point(hit.x, hit.y), Some((120., 500.)));
//! ```
#![forbid(unsafe_code)]

pub mod annotations;
pub mod citations;
mod document;
pub mod geometry;
pub mod layout;
mod model;
pub mod quote;
pub mod search;
pub mod text;

pub use document::{Access, Backend, Document};
pub use model::*;
pub use obim_core::markdown::{PdfFocus, PdfReference};

pub const MAX_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_PAGES: usize = 20_000;
pub const MAX_MATCHES: usize = 2_000;
pub const MAX_QUADS: usize = 2_000;

fn check_document_limits(bytes: &[u8], count: usize) -> std::io::Result<()> {
    use std::io;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other(
            "This PDF exceeds the 256 MiB reader limit.",
        ));
    }
    if count == 0 {
        return Err(io::Error::other("This PDF has no readable pages."));
    }
    if count > MAX_PAGES {
        return Err(io::Error::other(
            "This PDF exceeds the 20,000 page reader limit.",
        ));
    }
    check_header(bytes)
}
