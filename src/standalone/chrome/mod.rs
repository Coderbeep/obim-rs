//! Transient workspace controls. File mutations, tab ownership and input
//! remain in their respective controllers.
mod commands;
mod focus;
mod keyboard;
mod shortcut_card;
mod status;
use super::*;
use accesskit::Role;
pub(super) use commands::Sheet;
#[cfg(feature = "markdown-check")]
pub(super) use commands::check;
pub(super) use focus::{Edge, Layout};
pub(super) use keyboard::{Target as KeyTarget, resized};
use obim_native_editor::ui::*;
pub(super) use status::SavePhase;

pub(super) const STATUS_HEIGHT: f32 = 26.;
pub(super) const WORKSPACE_INSET: f32 = 8.;

// Floating panels in focus mode have no status bar beneath them.
pub(super) fn bottom_inset(focused: bool) -> f32 {
    if focused { WORKSPACE_INSET } else { 0. }
}

#[derive(Default)]
pub(super) struct Chrome {
    status: status::Status,
    articles: Vec<commands::article::Notice>,
    composed: Option<commands::compose::Notice>,
    export: commands::export::State,
    pub(super) bindings: menus::bindings::Bindings,
    pub(super) shortcut_card: bool,
    sheet: Option<Sheet>,
    history: commands::history::History,
    layout: Layout,
    pub(super) hide_window_controls: bool,
    focus: Option<focus::Focus>,
    keyboard: Option<keyboard::Keyboard>,
    pub(super) errors: std::collections::HashMap<uuid::Uuid, String>,
}

impl Chrome {
    pub(super) fn clear_article_notices(&mut self) {
        self.articles.clear();
    }
}

// The workspace owns the macOS preference. Other hosts supply their own.
#[cfg(target_os = "macos")]
pub(super) fn system_reduce_motion() -> bool {
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    // SAFETY: NSWorkspace declares this zero-argument BOOL getter on macOS
    // 10.12 and later. The retained workspace stays alive for the call.
    unsafe { objc2::msg_send![&*workspace, accessibilityDisplayShouldReduceMotion] }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn system_reduce_motion() -> bool {
    false
}
