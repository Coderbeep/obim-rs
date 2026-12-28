//! Route native UTF-16 input through the current view's composition state.
use super::*;

impl PlainTextEditor {
    pub(in crate::surface) fn mark_text(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let before = self.input.session.snapshot();
        let doc = if self.input.marked().is_none() && !self.is_source_mode() {
            self.structure()
        } else {
            None
        };
        let result = if let Some(state) = self.markdown.as_mut() {
            state
                .composition
                .mark(&mut self.input, doc, range, text, selected)
        } else {
            self.input.mark(range, text, selected)
        };
        self.changed(before, result.map(Some), cx);
    }

    pub(in crate::surface) fn finish_cell_ime(
        &mut self,
        replacement: Option<(Option<Range<usize>>, &str)>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input.marked().is_none() {
            return false;
        }
        let Some(state) = self.markdown.as_mut() else {
            return false;
        };
        let before = self.input.session.snapshot();
        let Some(result) = state.composition.finish(&mut self.input, replacement) else {
            return false;
        };
        self.changed(before, result.map(Some), cx);
        true
    }
}
