//! A host may put controls before the first source line. Keeping them in the
//! same list item gives the whole note one scroll position, without shifting
//! byte positions, line numbers or the list indices used by session restore.
use super::*;

type RenderHeader = Rc<dyn Fn(&Window, &mut App) -> Option<AnyElement>>;

#[derive(Clone)]
pub(super) struct Header {
    pub(super) focus: FocusHandle,
    render: RenderHeader,
}

#[derive(IntoElement)]
struct Page {
    editor: Entity<PlainTextEditor>,
    render: RenderHeader,
}

impl RenderOnce for Page {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.editor.update(cx, |editor, cx| {
            if let Some(header) = &mut editor.header {
                header.render = self.render;
            } else {
                // Keep a focused title or property input mounted even when the
                // user scrolls past it. Splicing must not reset a saved offset.
                let focus = cx.focus_handle();
                let top = editor.list.logical_scroll_top();
                editor.list.splice_focusable(0..1, [Some(focus.clone())]);
                if top.item_ix == 0 {
                    editor.list.scroll_to(top);
                }
                editor.header = Some(Header {
                    focus,
                    render: self.render,
                });
            }
        });
        self.editor
    }
}

impl PlainTextEditor {
    /// Mount with a header rendered on demand. The callback must not take
    /// ownership of the editor or mutate its list while the list is measuring.
    pub fn with_header(
        editor: Entity<Self>,
        render: impl Fn(&Window, &mut App) -> Option<AnyElement> + 'static,
    ) -> impl IntoElement {
        Page {
            editor,
            render: Rc::new(render),
        }
    }

    pub(super) fn replace_lines(&self, range: Range<usize>, count: usize) {
        if range.start == 0
            && let Some(header) = &self.header
        {
            self.list.splice_focusable(
                range,
                (0..count).map(|i| (i == 0).then(|| header.focus.clone())),
            );
        } else {
            self.list.splice(range, count);
        }
    }

    /// Reveal controls reached by a keyboard command without moving the caret.
    /// Keep a visible row under the mouse when editing a partly scrolled note.
    pub fn reveal_header(&mut self, control: Option<Bounds<Pixels>>, cx: &mut Context<Self>) {
        let view = self.list.viewport_bounds();
        if self.list.logical_scroll_top().item_ix == 0
            && control.is_some_and(|b| {
                b.size.height > px(0.) && b.top() >= view.top() && b.bottom() <= view.bottom()
            })
        {
            return;
        }
        self.restore_scroll_position(0, 0.);
        cx.notify();
    }
}

impl Header {
    pub(super) fn prepend(&self, line: AnyElement, w: &Window, cx: &mut App) -> AnyElement {
        let Some(header) = (self.render)(w, cx) else {
            return line;
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
                    .id("document-header")
                    .track_focus(&self.focus)
                    .w_full()
                    .flex_shrink_0()
                    .cursor_default()
                    // A header click must not start a document selection.
                    .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .child(header),
            )
            .child(line)
            .into_any_element()
    }
}
