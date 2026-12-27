//! Per-pane location and note actions, independent of the scrolling tab strip.
use super::{view::Action, *};
use crate::standalone::{
    explorer::{NoteAction, NoteTarget, file_menu},
    ui::*,
};
use accesskit::Role;
use obim_native_editor::ui::context_menu::{ContextMenuExt, MenuItem as Item};

impl AppView {
    pub(super) fn note_menu_items(
        &self,
        id: EntityId,
        target: NoteTarget,
        cx: &App,
    ) -> Vec<Item<Action>> {
        use NoteAction::*;
        let command = |which| Action::Note(target.clone(), which);
        let file = self.tab_file(id);
        let scope = target.selection();
        let mut open = Vec::new();
        if let Some(pdf) = &file.pdf {
            open.push(
                Item::action(
                    "Open in default app",
                    Action::OpenPdf(id, Box::new(pdf.source.clone())),
                )
                .icon(icons::ARROW_UP_RIGHT),
            );
            open.push(Item::action("Add note", command(AddPdfNote)).icon(icons::FILE_PLUS));
        }

        let mut clipboard = vec![scope.copy(
            command(CopyFile),
            command(Absolute),
            command(Relative),
            false,
        )];
        // A parked image releases its decoded pixels. Copying the file and
        // paths still works, while Copy image needs the foreground preview.
        if target.image
            && id == self.editor.entity_id()
            && !self.tasks.shown
            && self.image_ready(id)
        {
            clipboard.push(
                Item::action("Copy image", command(CopyImage))
                    .icon(icons::IMAGE)
                    .shortcut("⌘C"),
            );
        }
        clipboard.push(file_menu::duplicate(command(Duplicate)));
        if let Some(path) = &file.path
            && file.existed
            && explorer::property::is_markdown_path(path)
        {
            clipboard.push(
                Item::action("Export as PDF…", Action::Export(id, file.id, path.clone()))
                    .icon(icons::FILE_EXPORT),
            );
        }
        let organize = vec![
            scope
                .rename(command(Rename))
                .disabled(!self.can_rename_target(&target, cx)),
            scope.move_to(command(Move)),
        ];
        let add = !target.bookmarked;
        let locations = vec![
            self.explorer.bookmark_item(command(Bookmark(add)), add, 1),
            Item::action("Reveal in Files", command(Reveal)).icon(icons::FILE_TEXT),
            file_menu::finder(command(Finder)),
        ];
        file_menu::groups([
            open,
            clipboard,
            organize,
            locations,
            vec![scope.trash(command(Trash))],
        ])
    }

    pub(in crate::standalone) fn show_note_menu(
        &mut self,
        id: EntityId,
        at: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) || !self.activate_column(id, w, cx) {
            return;
        }
        let Some(target) = self.note_target(id) else {
            return;
        };
        let pane = &self.tabs.panes[if self.tabs.combined() {
            0
        } else {
            self.tabs.position(id).unwrap().0
        }];
        let menu = ContextMenu::new(
            "Current file options",
            at.unwrap_or_else(|| pane.options.bottom_right()),
            self.note_menu_items(id, target, cx),
        )
        .min_width(file_menu::MIN_WIDTH);
        self.tabs.menu_owner = at.is_none().then_some(MenuTriggerOwner::File(id));
        self.tabs.menu = Some(if at.is_none() { menu.align_end() } else { menu });
        w.focus(&self.tabs.focus, cx);
        cx.notify();
    }

    pub(in crate::standalone) fn note_header(
        &self,
        id: EntityId,
        bar: usize,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let target = self.note_target(id);
        let compact = width < panes::TITLED_COLUMN;
        let editing = self.title_field(id, p, cx);
        // Keep the filename visible beneath an icon-only tab. Give the
        // rename field the whole row while it owns keyboard focus.
        let full_field = compact && editing.is_some();
        let enabled = target.is_some() && editing.is_none();
        let expanded = self.tabs.menu_owner == Some(MenuTriggerOwner::File(id));
        let title = editing.unwrap_or_else(|| {
            if let Some(target) = target {
                self.breadcrumbs(target, width, p, cx)
            } else {
                div()
                    .min_w_0()
                    .truncate()
                    .child(self.tab_title(id))
                    .into_any_element()
            }
        });
        row()
            .id(("pane-header", id.as_u64()))
            .role(Role::Toolbar)
            .aria_label(if self.tab_file(id).pdf.is_some() {
                "PDF navigation"
            } else {
                "Note navigation"
            })
            .flex_shrink_0()
            .h(px(LOCATION_HEIGHT))
            .w_full()
            .px(px(if compact { 4. } else { 8. }))
            .gap(px(if compact { panes::SMALL_GAP } else { 8. }))
            .border_b_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.document().paper))
            .font_family(metrics::FONT)
            .text_size(px(metrics::BODY))
            .text_color(rgb(p.text))
            .when(!full_field && width >= panes::SMALL_COLUMN, |row| {
                row.children(self.navigation_buttons(id, compact, p, cx))
            })
            .child(
                row()
                    .flex_1()
                    .justify_center()
                    .overflow_hidden()
                    .child(title),
            )
            .when(!compact || enabled, |row| {
                row.child(
                    icon_action(
                        "pane-options",
                        "Current file options",
                        icons::ELLIPSIS,
                        enabled,
                        p,
                        cx.listener(move |app, _, w, cx| app.show_note_menu(id, None, w, cx)),
                    )
                    .when(compact, |el| el.size(px(panes::SMALL_BUTTON)))
                    .when(enabled, |el| {
                        el.menu_trigger(&self.tabs.panes[bar].options, expanded)
                            .when(expanded, |el| el.bg(rgb(p.hover)))
                    }),
                )
            })
    }

    pub(in crate::standalone) fn title_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "f2"
            && !event.keystroke.modifiers.modified()
            && !event.is_held
            && self.editor.read(cx).has_focus(w)
            && self.can_change_tab(cx)
            && let Some(target) = self.note_target(self.editor.entity_id())
        {
            self.run_note_action(target, NoteAction::Rename, w, cx);
            cx.stop_propagation();
        }
    }
}
