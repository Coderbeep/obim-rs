//! Announce changing control values without adding a second visible or
//! focusable element. GPUI forwards roles and labels but has no live setter.
use gpui::{prelude::*, *};

/// Keep the element's ID, actions, role, layout, and accessible name.
/// Only use with a stable ID and a short, user-facing status value.
pub fn live_status<E: Element>(element: E, value: impl Into<String>) -> impl Element {
    LiveStatus {
        element,
        value: value.into(),
    }
}

struct LiveStatus<E> {
    element: E,
    value: String,
}

impl<E: Element> IntoElement for LiveStatus<E> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<E: Element> Element for LiveStatus<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.element.source_location()
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        self.element.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.element.write_a11y_info(node);
        node.set_live(accesskit::Live::Polite);
        node.set_value(self.value.clone());
    }

    fn a11y_synthetic_children(
        &mut self,
        state: &mut Self::PrepaintState,
        tree: &mut A11ySubtreeBuilder,
    ) {
        self.element.a11y_synthetic_children(state, tree);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.element.request_layout(id, inspector, w, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        w: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.element.prepaint(id, inspector, bounds, state, w, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.element
            .paint(id, inspector, bounds, layout, state, w, cx)
    }
}
