//! Group an empty Actions list without making headings selectable. Search keeps
//! its own flat ranking. Command identity, eligibility and recents stay separate.
use super::*;

impl Entry {
    fn purpose(&self) -> &'static str {
        match (self.group, self.label) {
            ("Files", "New note") | ("Daily notes", _) => "Notes",
            ("Markdown", label) if label.starts_with("Insert ") => "Insert",
            ("Task Board" | "Tasks", _) => "Tasks",
            ("Appearance" | "Integrations" | "Obim MCP" | "Navigation", _) => "Workspace",
            ("Markdown" | "Editor", _) => "Editor",
            _ => self.group,
        }
    }

    fn order(&self) -> (u8, &'static str) {
        let group = self.purpose();
        let rank = match group {
            "Workspace" => 0,
            "Files" => 1,
            "Notes" => 2,
            "Insert" => 3,
            "Tasks" => 4,
            _ => 5,
        };
        (rank, group)
    }
}

impl Sheet {
    pub(super) fn group_actions(&mut self, query: &str) {
        self.groups = None;
        if self.kind != Kind::Commands || !query.trim().is_empty() {
            return;
        }
        // Keep history in usage order. Its entries are already excluded from
        // their ordinary sections, so every shortcut has one keyboard stop.
        self.hits[self.recent_count..].sort_by_key(|&index| self.entries[index].order());
        self.groups = Some(ListState::new(
            self.hits.len(),
            ListAlignment::Top,
            px(100.),
        ));
    }

    pub(super) fn group_at(&self, i: usize) -> &'static str {
        if i < self.recent_count {
            "Recent"
        } else {
            self.entries[self.hits[i]].purpose()
        }
    }

    pub(super) fn actions_list(
        &self,
        state: &ListState,
        p: Palette,
        narrow: bool,
        cx: &Context<AppView>,
    ) -> AnyElement {
        let host = cx.entity();
        let field = self.field.entity_id();
        list(state.clone(), move |i, _, cx| {
            host.update(cx, |app, cx| {
                let Some(sheet) = app.chrome.sheet.as_ref().filter(|s| {
                    s.field.entity_id() == field && s.groups.is_some() && i < s.hits.len()
                }) else {
                    return div().into_any_element();
                };
                let group = sheet.group_at(i);
                let heading = i == 0 || sheet.group_at(i - 1) != group;
                div()
                    .w_full()
                    .when(heading, |row| {
                        row.child(
                            div()
                                .id(("action-group", i))
                                .role(Role::Heading)
                                .aria_label(group)
                                .when(i != 0, |el| {
                                    el.mt(px(6.)).border_t_1().border_color(rgb(p.line))
                                })
                                .flex()
                                .items_center()
                                .h(px(28.))
                                .px(px(10.))
                                .text_size(px(metrics::DETAIL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.muted))
                                .child(group),
                        )
                    })
                    .child(sheet.row(app, i, p, narrow, cx))
                    .into_any_element()
            })
        })
        .size_full()
        .into_any_element()
    }
}
