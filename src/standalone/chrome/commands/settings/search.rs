//! Search live controls across sections. Clearing the query restores the
//! selected page, including its own Shortcuts filter.
use super::*;

impl Sheet {
    // Only a new search suggests a format. A later click can override it
    // even while the same query stays in the field.
    pub(in crate::standalone::chrome::commands) fn searched_agent_format(
        &self,
        query: &str,
    ) -> Option<ConfigFormat> {
        if self.kind != Kind::Settings
            || !self.hits.first().is_some_and(|&index| {
                let item = &self.entries[index];
                item.enabled && matches!(item.run, Run::Setting(Setting::CopyAgent))
            })
        {
            return None;
        }
        let has = |format| {
            query
                .split_whitespace()
                .any(|word| word.eq_ignore_ascii_case(format))
        };
        match (
            has("json") || has("mcpservers"),
            has("toml") || has("config.toml"),
        ) {
            (true, false) => Some(ConfigFormat::Json),
            (false, true) => Some(ConfigFormat::Toml),
            _ => None,
        }
    }

    pub(in crate::standalone::chrome::commands) fn filter_settings(&mut self, text: &str) {
        let text = text.trim();
        // Provider actions may temporarily select their owning section.
        // Preserve the page (and any local Shortcuts filter) across refreshes.
        if text.is_empty() {
            if let Some(origin) = self.settings_search_origin.take() {
                self.section = origin;
            }
        } else {
            self.settings_search_origin.get_or_insert(self.section);
        }
        let page = |i: usize| matches!(self.entries[i].run, Run::Setting(Setting::Section(_)));
        self.hits = if self.searching_settings() {
            let mut hits = rank::rank(&self.entries, text);
            hits.retain(|&i| !page(i));
            if rank::shortcut(text).is_none() {
                let query = text.to_lowercase();
                let direct = |i: usize| {
                    let entry = &self.entries[i];
                    query.split_whitespace().all(|word| {
                        entry
                            .fields
                            .iter()
                            .chain(&entry.shortcuts)
                            .any(|s| s.contains(word))
                    })
                };
                if hits.iter().any(|&i| direct(i)) {
                    hits.retain(|&i| direct(i));
                } else {
                    // A setting can be hidden behind a permission or connection.
                    // Offer its section before an unrelated fuzzy match. Never
                    // substitute an enable switch for a hidden control.
                    let sections: Vec<_> = (0..self.entries.len())
                        .filter(|&i| {
                            page(i)
                                && self.entries[i]
                                    .fields
                                    .last()
                                    .is_some_and(|s| s.contains(&query))
                        })
                        .collect();
                    if !sections.is_empty() {
                        hits = sections;
                    }
                }
            }

            // Keep the best match first, and the ranked order within each section.
            let mut groups = Vec::new();
            for &i in &hits {
                let group = self.entries[i].group;
                if !groups.contains(&group) {
                    groups.push(group);
                }
            }
            hits.sort_by_key(|&i| {
                groups
                    .iter()
                    .position(|&group| group == self.entries[i].group)
            });
            hits
        } else if let Some(page) = self.shortcut_page() {
            page.matches(&self.entries)
        } else {
            (0..self.entries.len())
                .filter(|&i| {
                    self.entries[i].group == self.section
                        && !page(i)
                        && !matches!(self.entries[i].run, Run::Setting(Setting::RevealWorkspace))
                })
                .collect()
        };
        self.cursor = 0;
        self.setting_lost = false;
        self.settings_scroll.set_offset(point(px(0.), px(0.)));
        self.reveal_section();
    }
}

impl AppView {
    pub(super) fn focus_settings_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.chrome.sheet.as_mut() else {
            return;
        };
        let field = sheet.field.read(cx);
        if sheet.kind != Kind::Settings
            || sheet.binding.is_some()
            || sheet.folder_menu.is_some()
            || sheet.shortcut_field_busy(cx)
            || field.input.held()
            || field.input.marked().is_some()
            || field.context_menu_open(cx)
        {
            return;
        }
        sheet.field.update(cx, |field, cx| {
            field.focus(w, cx);
            field.menu_key("cmd-a", w, cx);
        });
        cx.notify();
    }
}
