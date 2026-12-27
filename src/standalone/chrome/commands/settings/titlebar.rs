//! Only change the three AppKit controls owned by this application window.
//! GPUI's virtual windows return HandleError::NotSupported.
#[cfg(target_os = "macos")]
pub(super) fn set_hidden(window: &gpui::Window, hidden: bool) {
    use objc2_app_kit::{NSView, NSWindowButton};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI supplies its live NSView in the AppKit window handle.
    // The borrow stays inside this main-thread window update. No reference
    // or pointer escapes the lifetime of the borrowed handle.
    let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
    let Some(native) = view.window() else { return };
    for kind in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = native.standardWindowButton(kind) {
            button.setHidden(hidden);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn set_hidden(_: &gpui::Window, _: bool) {}
