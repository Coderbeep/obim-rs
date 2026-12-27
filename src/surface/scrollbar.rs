//! The document reserves its own gutter and observes thumb drags.
use super::*;

impl PlainTextEditor {
    pub(super) fn document_scrollbar(&self) -> VerticalScrollbar {
        let dark = self
            .markdown
            .as_ref()
            .is_some_and(|s| s.palette.dark && !s.large);
        VerticalScrollbar::list("document-scrollbar", &self.list, dark).in_gutter(&self.scrollbar)
    }

    #[cfg(feature = "markdown-check")]
    pub fn visible_scrollbar(&self) -> Option<Bounds<Pixels>> {
        self.scrollbar.visible_thumb()
    }
}
