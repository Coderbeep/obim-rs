//! Native editor hosts and optional GPUI surfaces. Re-export the shared
//! editing API so existing hosts and the desktop app use the same types.
pub use obim_core::*;

pub mod host;
pub use host::*;
pub mod probe;
#[cfg(feature = "ui")]
pub mod ui;
// Keep the original module paths available to existing editor hosts.
#[cfg(feature = "ui")]
pub use ui::{context_menu, icons, zoom};
#[cfg(feature = "markdown-editor")]
pub mod surface;
