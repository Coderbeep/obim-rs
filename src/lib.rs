//! Source-preserving, headless editing foundation. All offsets are UTF-8 bytes
//! unless explicitly wrapped in `Utf16Offset`; input line endings are preserved.
pub mod document;
pub mod host;
mod selection;
pub mod session;
pub use document::*;
pub use host::*;
pub use selection::SelectionSet;
pub use session::*;
pub mod probe;
#[cfg(feature = "ui")]
pub mod ui;
// Keep the original module paths available to existing editor hosts.
#[cfg(feature = "ui")]
pub use ui::{context_menu, icons, zoom};
pub mod file_type;
pub mod find;
#[cfg(feature = "markdown-editor")]
pub mod frontmatter;
pub mod input;
#[cfg(feature = "markdown-editor")]
pub mod json;
#[cfg(feature = "markdown-editor")]
pub mod surface;

pub mod markdown;
