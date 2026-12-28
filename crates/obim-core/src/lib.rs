//! Obim's source-preserving editor. Hosts provide input and persist the
//! resulting snapshots. Offsets are UTF-8 bytes unless explicitly marked
//! as UTF-16. Edits preserve the document's line endings.
//!
//! A host can apply a command and undo it without a window or a file.
//! ```
//! use obim_core::{Session, markdown::{Command, Markdown, execute}};
//!
//! let mut note = Session::new("note".into(), "Sketches\r\n");
//! let doc = Markdown::parse(&note.snapshot());
//! execute(&mut note, &doc, Command::Heading(2)).unwrap();
//! assert_eq!(note.snapshot().text(), "## Sketches\r\n");
//! note.undo().unwrap();
//! assert_eq!(note.snapshot().text(), "Sketches\r\n");
//! ```
#![forbid(unsafe_code)]

pub mod document;
pub mod file_type;
pub mod find;
#[cfg(feature = "frontmatter")]
pub mod frontmatter;
pub mod input;
#[cfg(feature = "json")]
pub mod json;
pub mod markdown;
pub mod reconcile;
mod selection;
pub mod session;

pub use document::*;
pub use selection::SelectionSet;
pub use session::*;
