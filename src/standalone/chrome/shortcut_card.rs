//! A device-local reference, independent of the modal shortcut search.
//! No focus handle, backdrop or keyboard bindings live on the card.
use super::*;
use menus::bindings::{SHORTCUTS, display};

const MAX_WIDTH: f32 = 512.;

struct Row {
    label: &'static str,
    keys: Vec<String>,
}

impl Chrome {
    fn shortcut_rows(&self) -> impl Iterator<Item = Row> + '_ {
        SHORTCUTS.iter().map(|shortcut| {
            let label = match shortcut.id {
                "action-menu" => "Action menu",
                "shortcut-help" => "Show shortcut card",
                _ => shortcut.label,
            };
            let mut keys: Vec<_> = self
                .bindings
                .effective_values(shortcut)
                .map(|raw| display(raw))
                .collect();
            if keys.is_empty() {
                keys.push("Unassigned".to_owned());
            }
            Row { label, keys }
        })
    }
}

impl Row {
    fn element(self, i: usize, width: f32, p: Palette) -> Stateful<Div> {
        let detail = self.keys.join(" or ");
        row()
            .id(("shortcut-reference-row", i))
            .role(Role::Group)
            .aria_label(format!("{}  {detail}", self.label))
            .w(px(width))
            .min_h(px(metrics::CONTROL))
            .justify_between()
            .gap(px(8.))
            .py(px(3.))
            .child(div().min_w_0().child(self.label))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .justify_end()
                    .max_w(px((width * 0.49).max(86.)))
                    .gap(px(3.))
                    .children(
                        self.keys
                            .into_iter()
                            .map(|key| keycap(key, p).bg(rgb(p.hover))),
                    ),
            )
    }
}

impl AppView {
    pub(in crate::standalone) fn set_shortcut_card(&mut self, open: bool, cx: &mut Context<Self>) {
        self.chrome.disarm_escape();
        self.chrome.shortcut_card = open;
        cx.notify();
    }

    pub(in crate::standalone) fn toggle_shortcut_card(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.read(cx).input.marked().is_some()
            || self
                .explorer
                .name_field()
                .is_some_and(|field| field.read(cx).input.marked().is_some())
        {
            return;
        }
        if self.chrome.sheet.is_some() {
            self.dismiss_commands(w, cx);
            self.set_shortcut_card(true, cx);
        } else {
            self.set_shortcut_card(!self.chrome.shortcut_card, cx);
        }
    }

    pub(in crate::standalone) fn search_shortcuts(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_commands(true, w, cx);
        if self.chrome.sheet.is_some() {
            self.set_shortcut_card(false, cx);
        }
    }

    pub(in crate::standalone) fn shortcut_card(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.chrome.shortcut_card
            || self.chrome.sheet_open()
            || self.external.reviewing()
            || self.calendar.modal()
            || self.tasks.floating()
        {
            return None;
        }
        let viewport = w.viewport_size();
        let screen = zoom::base(viewport.width);
        let width = (screen - 32.).clamp(180., MAX_WIDTH);
        let columns = if screen <= 520. { 1 } else { 2 };
        let row_width = (width - 30. - if columns == 2 { 20. } else { 0. }) / columns as f32;
        let mut grid = column()
            .id("shortcut-reference-grid")
            .w_full()
            .max_h(px((zoom::base(viewport.height) - 154.).max(46.)))
            .overflow_y_scroll()
            .px(px(14.))
            .py(px(8.))
            .gap(px(1.));
        let mut entries = self.chrome.shortcut_rows().enumerate().peekable();
        while entries.peek().is_some() {
            grid = grid.child(
                div().flex().flex_shrink_0().gap(px(20.)).children(
                    entries
                        .by_ref()
                        .take(columns)
                        .map(|(i, row)| row.element(i, row_width, p)),
                ),
            );
        }
        let header = row()
            .flex_shrink_0()
            .gap(px(8.))
            .px(px(14.))
            .h(px(54.))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(
                column()
                    .flex_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Keyboard shortcuts"),
                    )
                    .when(width >= 296., |el| {
                        el.child(
                            div()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(p.muted))
                                .child("Keep working while this reference is open."),
                        )
                    }),
            )
            .child(
                icon_button(
                    "close-shortcut-card",
                    "Close keyboard shortcuts",
                    icons::CLOSE,
                    p,
                )
                .on_click(cx.listener(|app, _, _, cx| app.set_shortcut_card(false, cx))),
            );
        Some(
            popover(p)
                .id("shortcut-reference")
                .role(Role::Complementary)
                .aria_label("Keyboard shortcuts")
                .absolute()
                .bottom(px(18.))
                .left(px(((screen - width) / 2.).round()))
                .w(px(width))
                .on_any_mouse_down(|_, w, _| w.prevent_default())
                .rounded(px(12.))
                .shadow_md()
                .bg(rgb(p.panel))
                .line_height(px(17.))
                .overflow_hidden()
                .child(header)
                .child(grid)
                .child(self.shortcut_footer(width, p, cx)),
        )
    }

    fn shortcut_footer(&self, width: f32, p: Palette, cx: &Context<Self>) -> Div {
        let available = self.can_change_tab(cx) && !self.tabs.dragging();
        // All bindings are on the row. Keep the footer compact even when
        // someone has assigned all eight alternatives to the card itself.
        let aliases: Vec<_> = SHORTCUTS
            .iter()
            .filter(|item| item.id == "shortcut-help")
            .flat_map(|item| self.chrome.bindings.effective_values(item))
            .map(|raw| display(raw))
            .collect();
        let toggle = match aliases.as_slice() {
            [] => "Unassigned".to_owned(),
            [key] => key.clone(),
            [first, second] if first.chars().count() + second.chars().count() <= 10 => {
                format!("{first} or {second}")
            }
            [first, rest @ ..] => format!("{first}  +{}", rest.len()),
        };
        row()
            .gap(px(6.))
            .px(px(12.))
            .h(px(38.))
            .border_t_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.outside))
            .text_color(rgb(p.muted))
            .text_size(px(metrics::CAPTION))
            .when(width >= 430., |row| {
                row.child("Toggle this card").child(keycap(toggle, p))
            })
            .when(width >= 240., |row| row.child("Close"))
            .child(keycap("Esc", p))
            .child(div().flex_1())
            .child(
                Button::Ghost
                    .action(
                        "search-all-shortcuts",
                        "Search all shortcuts",
                        available,
                        p,
                        cx.listener(|app, _, w, cx| app.search_shortcuts(w, cx)),
                    )
                    .px(px(6.))
                    .h(px(26.))
                    .rounded(px(6.))
                    .text_color(rgb(p.text))
                    .when(width >= 260., |el| {
                        el.child(mask(icons::SEARCH, p.muted).size(px(13.)))
                    })
                    .child("Search all shortcuts"),
            )
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests {
    use super::display;
    use crate::standalone::explorer::{Store, check::Check};

    #[test]
    fn card_tracks_all_commands_and_only_effective_bindings() {
        let mut h = Check::new(None, 800., 600.);
        h.update(|app, _, _| {
            let rows: Vec<_> = app.chrome.shortcut_rows().collect();
            assert_eq!(rows.len(), super::SHORTCUTS.len());
            assert_eq!(rows[0].label, "New note");
            assert_eq!(rows[3].keys, [display("cmd-/"), display("cmd-shift-/")]);
            assert_eq!(rows[7].keys.len(), 3);
            assert_eq!(rows[14].label, "New note from template");
            assert_eq!(rows[14].keys, [display("ctrl-cmd-n")]);
            assert_eq!(rows[15].label, "Insert template");
            assert_eq!(rows[15].keys, [display("alt-cmd-k")]);
            assert_eq!(rows[16].label, "Insert link");
        });
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("shortcuts.json"),
            r#"{"shortcut-help":["ctrl-cmd-u","f9"],"focus-mode":["cmd-="],"bold":[],"new-note":["ctrl-cmd-n"],"italic":["alt-cmd-k"]}"#,
        )
        .unwrap();
        h.update(|app, w, cx| {
            app.load_preferences(&Store::at(dir.path()), w, cx);
            let rows: Vec<_> = app.chrome.shortcut_rows().collect();
            assert_eq!(rows[3].keys, [display("ctrl-cmd-u"), display("f9")]);
            assert_eq!(rows[5].keys, [display("cmd-=")]);
            assert_eq!(rows[7].keys.len(), 2);
            assert!(!rows[7].keys.contains(&display("cmd-=")));
            assert_eq!(rows[11].keys, ["Unassigned"]);
            assert_eq!(rows[0].keys, [display("ctrl-cmd-n")]);
            assert_eq!(rows[12].keys, [display("alt-cmd-k")]);
            assert_eq!(rows[14].keys, ["Unassigned"]);
            assert_eq!(rows[15].keys, ["Unassigned"]);
        });
    }
}
