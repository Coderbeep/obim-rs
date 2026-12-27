//! Reusable GPUI presentation for the editor and its hosts.
//!
//! Enable the `ui` feature, or use `markdown-editor` which includes it.
//! Resolve a [Palette] for the current window at render time. Pass stable
//! element IDs and accessible names to controls, then compose their GPUI
//! elements with the host's data, focus handles and listeners.
//!
//! UI code owns presentation, accessibility and geometry. A host owns the
//! selected value, command eligibility, persistence and focus restoration.
//! Use [live_status] on a stable control to announce state changes politely.
//! See docs/ui.md for composition examples and the dependency boundary.

/// Common types for a GPUI host. Re-exporting the pinned dependencies lets
/// a consumer use compatible types without repeating their exact revisions.
pub mod prelude {
    pub use super::{ActionExt, Button, Palette};
    pub use accesskit;
    pub use chrono::NaiveDate;
    pub use gpui::{self, prelude::*};
}

mod choices;
pub mod context_menu;
mod controls;
pub mod date_input;
pub mod date_picker;
mod fields;
pub mod icons;
mod image_viewport;
mod layout;
mod live;
pub mod metrics;
mod overlay;
mod quick_fade;
mod scrollbar;
pub mod search;
mod theme;
pub mod zoom;

pub use choices::{
    check_mark, checkbox, checkbox_action, checkbox_row, compact_switch, segment, segment_action,
    segment_index, segments, switch,
};
pub use controls::{
    ActionExt, Button, arrow_button, focus_button, focus_ring, icon_action, icon_button,
    sidebar_toggle, tool_button,
};
pub use fields::{
    error_message, field_content, field_frame, inline_field, labeled_field, picker_button,
    query_field,
};
pub use image_viewport::ImageViewport;
pub use layout::{
    HitBox, body, column, dot, insertion_line, keycap, mask, muted, reveal_list_item, row, tip,
};
pub use live::live_status;
pub use overlay::{
    backdrop, dialog, dropdown, dropdown_bounds, notice, notice_message, popover, suggestions,
};
pub use quick_fade::QuickFade;
pub use scrollbar::{ScrollbarMonitor, VerticalScrollbar};
pub use search::CommandSurface;
pub use theme::{DocumentPalette, Palette, plain};
