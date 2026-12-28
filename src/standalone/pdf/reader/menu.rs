use super::super::layout::{Spread, Zoom};
use super::*;
use obim_native_editor::{
    markdown::PdfReference,
    ui::{
        context_menu::{ContextMenu, MenuItem as Item},
        icons,
    },
};

impl Action {
    // The view menu and command center share configurable workspace keys,
    // even though PDF dispatch must keep its own reader and edition.
    pub(in crate::standalone) fn workspace_binding(self) -> Option<&'static dyn gpui::Action> {
        use crate::standalone::menus::{NewFromTemplate, ZoomIn, ZoomOut, ZoomReset};
        match self {
            Self::Markup(Tool::ReadingNote(_)) => Some(&NewFromTemplate),
            Self::Zoom(factor) if factor > 1. => Some(&ZoomIn),
            Self::Zoom(_) => Some(&ZoomOut),
            Self::Fit(Zoom::Width) => Some(&ZoomReset),
            _ => None,
        }
    }
}

// Use the same labels, shortcuts and bounds in the toolbar menu,
// Commands and keyboard shortcut help.
fn view_options(layout: &Layout) -> [(&'static str, &'static str, Action, bool); 8] {
    [
        ("Zoom in", "", Action::Zoom(1.15), layout.scale() < 5.),
        (
            "Zoom out",
            "",
            Action::Zoom(1. / 1.15),
            layout.scale() > 0.25,
        ),
        ("Fit width", "", Action::Fit(Zoom::Width), true),
        ("Fit page", "", Action::Fit(Zoom::Page), true),
        ("Actual size", "⌘1", Action::Fit(Zoom::Scale(1.)), true),
        ("No spreads", "", Action::Spread(Spread::Single), true),
        ("Odd spreads", "", Action::Spread(Spread::Odd), true),
        ("Even spreads", "", Action::Spread(Spread::Even), true),
    ]
}

impl AppView {
    pub(super) fn quote_shortcut(&self) -> &'static str {
        if self.chrome.bindings.overridden("cmd-shift-c") {
            ""
        } else {
            "⇧⌘C"
        }
    }

    // A watcher can replace a document while a menu is open. Do not copy
    // an old reference or apply a command to a different edition.
    pub(in crate::standalone) fn run_pdf_command(
        &mut self,
        id: EntityId,
        stamp: Stamp,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .file
            .pdf
            .as_ref()
            .is_some_and(|file| file.source.stamp == stamp)
        {
            self.pdf_action(id, action, w, cx);
        }
    }

    pub(in crate::standalone) fn pdf_action_enabled(&self, action: Action) -> bool {
        let Some(reader) = self.pdf.readers.get(&self.editor.entity_id()) else {
            return false;
        };
        let Some(info) = reader.info.as_ref() else {
            return false;
        };
        match action {
            Action::Copy => {
                info.copy && (!reader.selection.text.is_empty() || reader.selecting.is_some())
            }
            Action::SelectPage(page) => info.copy && page < info.pages.len(),
            Action::Result(_) => reader
                .search
                .as_ref()
                .is_some_and(|s| !s.matches.is_empty()),
            _ => true,
        }
    }

    pub(in crate::standalone) fn pdf_commands(
        &self,
        mut add: impl FnMut(&'static str, &'static str, Action, bool),
    ) {
        let id = self.editor.entity_id();
        let Some(reader) = self.pdf.readers.get(&id) else {
            return;
        };
        if reader.error.is_some() {
            add("Retry PDF", "", Action::Retry, true);
        }
        let (Some(layout), Some(info)) = (&reader.layout, &reader.info) else {
            return;
        };
        let page = layout.position().page;
        add("Go to page", "", Action::EnterPage, true);
        add("Previous page", "←", Action::Page(-1), page > 0);
        add(
            "Next page",
            "→",
            Action::Page(1),
            page + 1 < info.pages.len(),
        );
        add("First page", "⌘↑", Action::GoTo(0), true);
        add("Last page", "⌘↓", Action::GoTo(usize::MAX), true);
        add(
            "Copy page reference",
            "",
            Action::CopyPage(page),
            self.pdf_page_link(id, page).is_some(),
        );
        if let Some(p) = &reader.picker {
            if p.field.is_some() {
                add(
                    "Save PDF comment",
                    "⌘↵",
                    Action::Markup(Tool::Save),
                    reader.editable(),
                );
                add(
                    "Cancel PDF comment",
                    "Esc",
                    Action::Markup(Tool::Cancel),
                    true,
                );
            } else {
                add(
                    "Copy passage reference",
                    "",
                    Action::Markup(Tool::Copy),
                    self.pdf_page_link(id, p.page).is_some(),
                );
                let ready = reader.can_quote(p) && self.pdf_page_link(id, p.page).is_some();
                add(
                    excerpt::COPY,
                    self.quote_shortcut(),
                    Action::Markup(Tool::CopyQuote(p.token)),
                    ready,
                );
                add(
                    excerpt::NOTE,
                    "",
                    Action::Markup(Tool::ReadingNote(p.token)),
                    ready,
                );
                if p.hit().is_none() {
                    add(
                        "Highlight selection",
                        "",
                        Action::Markup(Tool::Color(0)),
                        reader.editable(),
                    );
                }
                add(
                    "Edit PDF comment",
                    "",
                    Action::Markup(Tool::Comment),
                    reader.editable(),
                );
            }
        }
        add("Toggle highlights", "", Action::Highlights, true);
        if !info.outline.is_empty() {
            add("Toggle PDF outline", "", Action::Outline, true);
        }
        for (label, key, action, enabled) in view_options(layout) {
            add(label, key, action, enabled);
        }
    }

    pub(super) fn pdf_page_link(&self, id: EntityId, index: usize) -> Option<String> {
        let file = self.tab_file(id);
        file.pdf.as_ref()?;
        let info = self.pdf.readers.get(&id)?.info.as_ref()?;
        if index >= info.pages.len() {
            return None;
        }
        let relative = Self::resource_key(file, self.explorer.root()?)?;
        PdfReference::page_link(relative.to_str()?, index as u64 + 1)
    }

    pub(in crate::standalone) fn pdf_menu<A>(
        &self,
        id: EntityId,
        at: Option<Point<Pixels>>,
        command: impl Fn(Action) -> A,
    ) -> Option<ContextMenu<A>> {
        let reader = self.pdf.readers.get(&id)?;
        let layout = reader.layout.as_ref()?;
        let position = layout.position();
        let mut items = Vec::new();
        if let Some(point) = at {
            let hit = reader.hit(point, true);
            let page = hit.as_ref().map_or(position.page, |p| p.page);
            if let Some(at) = hit
                && let Some(p) = &reader.picker
                && p.page == page
                && p.field.is_none()
                && !p.stale
                && p.regions().iter().any(|q| q.contains(at.x, at.y))
            {
                items.push(
                    Item::action(
                        "Copy passage reference",
                        command(Action::Markup(Tool::Copy)),
                    )
                    .icon(icons::LINK)
                    .disabled(self.pdf_page_link(id, page).is_none()),
                );
                if p.hit().is_none() {
                    items.push(
                        Item::action(
                            "Highlight selection",
                            command(Action::Markup(Tool::Color(0))),
                        )
                        .disabled(!reader.editable()),
                    );
                }
                let comment = if p.hit().is_some_and(|h| !h.comment.is_empty()) {
                    "Edit comment"
                } else {
                    "Add comment"
                };
                items.push(
                    Item::action(comment, command(Action::Markup(Tool::Comment)))
                        .icon(icons::PENCIL)
                        .disabled(!reader.editable()),
                );
                items.push(Item::separator());
            }
            items.extend([
                Item::action("Copy selected text", command(Action::Copy))
                    .icon(icons::COPY)
                    .shortcut("⌘C")
                    .disabled(!self.pdf_action_enabled(Action::Copy)),
                Item::action("Select page text", command(Action::SelectPage(page)))
                    .icon(icons::INPUT_SELECTION)
                    .shortcut("⌘A")
                    .disabled(!self.pdf_action_enabled(Action::SelectPage(page))),
                Item::action("Copy page reference", command(Action::CopyPage(page)))
                    .icon(icons::LINK)
                    .disabled(self.pdf_page_link(id, page).is_none()),
                Item::separator(),
                Item::action("Find in PDF", command(Action::Search))
                    .icon(icons::SEARCH)
                    .shortcut(self.chrome.bindings.label(&crate::standalone::menus::Find)),
                Item::action("View settings", command(Action::Options)),
            ]);
            return Some(ContextMenu::new("PDF page", point, items));
        }
        for (label, key, action, enabled) in view_options(layout) {
            if matches!(
                action,
                Action::Fit(Zoom::Width) | Action::Spread(Spread::Single)
            ) {
                items.push(Item::separator());
            }
            let mut item = Item::action(label, command(action)).disabled(!enabled);
            if let Some(binding) = action.workspace_binding() {
                item = item.shortcut(self.chrome.bindings.label(binding));
            } else if !key.is_empty() {
                item = item.shortcut(key);
            }
            items.push(match action {
                Action::Zoom(factor) if factor > 1. => item.icon(icons::PLUS),
                Action::Zoom(_) => item.icon(icons::MINUS),
                Action::Fit(mode) => item.checked(position.zoom == mode),
                Action::Spread(mode) => item.checked(position.spread == mode),
                _ => item,
            });
        }
        items.push(Item::separator());
        items.push(
            Item::action("Highlights", command(Action::Highlights)).checked(reader.panel.open),
        );
        Some(ContextMenu::new("View settings", reader.options.bottom_right(), items).align_end())
    }
}
