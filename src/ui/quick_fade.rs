//! Match the 75 ms opacity-only entrance of Obim's search and action dialogs.
//! Input is ready on the first frame and closing always releases focus now.
use gpui::{prelude::*, *};
use std::time::Duration;

/// Short, opacity-only entrance for a transient overlay. Store once for the
/// lifetime of the overlay so query edits never restart the animation.
pub struct QuickFade(bool);

impl QuickFade {
    /// The host can check platform preferences or disable motion for this
    /// particular overlay. Skip that check in tests and reduced-motion mode.
    pub fn new(cx: &App, allow: impl FnOnce() -> bool) -> Self {
        Self(!cx.is_test() && !cx.reduce_motion() && allow())
    }

    /// Use a stable, distinct owner for each opening.
    pub fn wrap(&self, layer: Div, owner: EntityId) -> AnyElement {
        if !self.0 {
            return layer.into_any_element();
        }
        let open = Animation::new(Duration::from_millis(75))
            .with_easing(ease_out)
            .with_max_fps(60.);
        layer
            .with_animation(("quick-open", owner), open, |el, fraction| {
                el.opacity(fraction)
            })
            .into_any_element()
    }
}

fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(2)
}

#[cfg(test)]
mod tests {
    use super::ease_out;

    #[test]
    fn quick_overlay_starts_transparent_and_settles_without_overshoot() {
        let opacity = (0..=75)
            .map(|ms| ease_out(ms as f32 / 75.))
            .collect::<Vec<_>>();
        assert_eq!(opacity[0], 0.);
        assert_eq!(opacity[75], 1.);
        assert!(opacity.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(opacity[25] > 0.5);
    }
}
