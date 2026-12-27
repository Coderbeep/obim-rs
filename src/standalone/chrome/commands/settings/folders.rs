//! The folder menu owns its draft search. Neither navigation nor cancellation
//! changes the enclosing Settings search, its selection, or the document.
use super::*;
use explorer::CreationChoice;

impl CreationFolder {
    fn description(self) -> &'static str {
        match self {
            Self::Daily => "Folder for daily notes",
            Self::Task => "Default folder for new tasks",
        }
    }
}

pub(in crate::standalone::chrome::commands) struct Menu {
    kind: CreationFolder,
    previous: PathBuf,
    field: Entity<PlainTextEditor>,
    _subscription: Subscription,
    _lifetime: Arc<()>,
    choices: Vec<CreationChoice>,
    hits: Vec<usize>,
    cursor: Option<usize>,
    scroll: UniformListScrollHandle,
    partial: bool,
}

impl Menu {
    fn filter(&mut self, cx: &App) {
        let query = self.field.read(cx).input.text().to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        self.hits.clear();
        self.hits.extend(
            self.choices
                .iter()
                .enumerate()
                .filter(|(_, row)| words.iter().all(|word| row.search.contains(word)))
                .map(|(i, _)| i),
        );
        self.cursor = None;
        self.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
    }

    fn count(&self) -> usize {
        self.hits.len() + usize::from(self.partial)
    }

    fn accepts_input(&self, cx: &App) -> bool {
        let field = self.field.read(cx);
        !field.input.held() && field.input.marked().is_none() && !field.context_menu_open(cx)
    }
}

impl AppView {
    /// File menu and palette actions reveal the same controls as Settings.
    /// The selected row remains the keyboard target when the popup closes.
    pub(in crate::standalone) fn show_creation_settings(
        &mut self,
        kind: CreationFolder,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) || self.explorer.opening.is_some() {
            return;
        }
        if self.explorer.folder.is_none() {
            Self::error(
                "Open a workspace first",
                "Choose a workspace before setting its folders.",
                w,
                cx,
            );
            return;
        }
        if self.chrome.sheet.is_none() {
            self.show_settings(w, cx);
        }
        self.select_settings_section("Workspace", w, cx);
        let Some(sheet) = self.chrome.sheet.as_mut().filter(|s| {
            s.kind == Kind::Settings && s.section == "Workspace" && s.folder_menu.is_none()
        }) else {
            return;
        };
        let setting = Setting::Creation(kind);
        if let Some(position) = sheet
            .hits
            .iter()
            .position(|&i| matches!(sheet.entries[i].run, Run::Setting(s) if s == setting))
        {
            sheet.select(position);
            self.apply_setting(setting, None, w, cx);
        }
    }

    pub(super) fn open_creation_menu(
        &mut self,
        kind: CreationFolder,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let field = cx.new(|cx| PlainTextEditor::search_field("Search folders…", self.dark, w, cx));
        let id = field.entity_id();
        let mut revision = field.read(cx).input.session.snapshot().revision;
        let subscription = cx.observe(&field, move |app, owner, cx| {
            let Some(menu) = app.creation_menu_mut(id) else {
                return;
            };
            let next = owner.read(cx).input.session.snapshot().revision;
            if revision != next {
                revision = next;
                menu.filter(cx);
                cx.notify();
            }
        });
        let Some(sheet) = self.chrome.sheet.as_mut() else {
            return;
        };
        let lifetime = Arc::new(());
        let alive = Arc::downgrade(&lifetime);
        sheet.folder_error = None;
        field.update(cx, |field, cx| field.focus(w, cx));
        sheet.folder_menu = Some(Box::new(Menu {
            kind,
            previous: kind.current(&self.explorer).to_owned(),
            field,
            _subscription: subscription,
            _lifetime: lifetime,
            choices: Vec::new(),
            hits: Vec::new(),
            cursor: None,
            scroll: UniformListScrollHandle::new(),
            partial: false,
        }));
        let job = cx
            .background_executor()
            .spawn(async move { folder.creation_choices(|| alive.strong_count() > 0) });
        cx.spawn(async move |app, cx| {
            let (rows, complete) = job.await;
            let _ = app.update(cx, |app, cx| {
                let Some(menu) = app.creation_menu_mut(id) else {
                    return;
                };
                menu.choices = rows;
                menu.partial = !complete;
                menu.filter(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn creation_menu_mut(&mut self, id: EntityId) -> Option<&mut Menu> {
        self.chrome
            .sheet
            .as_mut()?
            .folder_menu
            .as_deref_mut()
            .filter(|menu| menu.field.entity_id() == id)
    }

    fn close_creation_menu(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        if !sheet
            .folder_menu
            .as_ref()
            .is_some_and(|menu| menu.field.entity_id() == id)
        {
            return;
        }
        if !sheet.current(self) {
            self.dismiss_commands(w, cx);
            return;
        }
        let sheet = self.chrome.sheet.as_mut().unwrap();
        sheet.folder_menu = None;
        sheet.field.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    fn choose_creation_folder(
        &mut self,
        id: EntityId,
        position: usize,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        let Some(menu) = sheet.folder_menu.as_ref() else {
            return;
        };
        if menu.field.entity_id() != id
            || menu.hits.get(position) != Some(&index)
            || !menu.accepts_input(cx)
            || !self.can_change_tab(cx)
        {
            return;
        }
        if !sheet.current(self) {
            self.dismiss_commands(w, cx);
            return;
        }
        let kind = menu.kind;
        let row = &menu.choices[index];
        let result = if kind.current(&self.explorer) != menu.previous
            || !self
                .explorer
                .folder
                .as_ref()
                .is_some_and(|root| row.available(root))
        {
            Err("The folder changed. Reopen the menu and choose a folder again.".to_string())
        } else if row.path.as_ref() == menu.previous {
            Ok(())
        } else {
            self.explorer
                .save_creation_directory(kind, &row.path)
                .map_err(|error| {
                    format!(
                        "Couldn’t save the folder. Your previous folder is still selected. {error}"
                    )
                })
        };
        self.close_creation_menu(id, w, cx);
        if let Some(sheet) = self.chrome.sheet.as_mut() {
            sheet.folder_error = result.err().map(|message| (kind, message));
        }
        self.refresh_provider_settings(cx);
    }

    // Keep an explicit system fallback for a partially readable workspace.
    fn browse_missing_folder(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.chrome.sheet.as_ref().filter(|s| s.current(self)) else {
            return;
        };
        let Some(menu) = sheet.folder_menu.as_deref().filter(|m| {
            m.field.entity_id() == id
                && m.partial
                && m.accepts_input(cx)
                && m.kind.current(&self.explorer) == m.previous
        }) else {
            return;
        };
        let kind = menu.kind;
        self.close_creation_menu(id, w, cx);
        self.choose_creation_directory(kind, w, cx);
    }

    fn creation_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self
            .chrome
            .sheet
            .as_mut()
            .and_then(|s| s.folder_menu.as_mut())
        else {
            return;
        };
        if !menu.accepts_input(cx) {
            return;
        }
        let id = menu.field.entity_id();
        let count = menu.count();
        let current = menu.cursor.unwrap_or(0);
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.close_creation_menu(id, w, cx),
            "enter" => {
                if !event.is_held
                    && let Some(position) = menu.cursor
                {
                    if let Some(&index) = menu.hits.get(position) {
                        self.choose_creation_folder(id, position, index, w, cx);
                    } else if menu.partial && position == menu.hits.len() {
                        self.browse_missing_folder(id, w, cx);
                    }
                }
            }
            "down" | "up" | "tab" | "pageup" | "pagedown" | "home" | "end" if count > 0 => {
                let next = match key {
                    "home" => 0,
                    "end" => count - 1,
                    "pageup" => current.saturating_sub(6),
                    "pagedown" => (current + 6).min(count - 1),
                    "up" => (current + count - 1) % count,
                    "tab" if event.keystroke.modifiers.shift => (current + count - 1) % count,
                    _ => menu.cursor.map_or(0, |i| (i + 1) % count),
                };
                menu.cursor = Some(next);
                menu.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Sheet {
    pub(in crate::standalone::chrome::commands) fn folder_trigger(
        &self,
        kind: CreationFolder,
        caption: &str,
        p: Palette,
        narrow: bool,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        let field = self.field.entity_id();
        let expanded = self
            .folder_menu
            .as_ref()
            .is_some_and(|menu| menu.kind == kind);
        picker_button(
            kind.description(),
            kind.description(),
            caption.to_owned(),
            expanded,
            p,
        )
        .child(self.folder_anchors[kind as usize].measure())
        .when(narrow, |el| el.max_w_full())
        .when(!narrow, |el| el.max_w(px(286.)))
        .on_click(cx.listener(move |app, _, w, cx| {
            cx.stop_propagation();
            if app.provider_settings_id() == Some(field) {
                app.apply_setting(Setting::Creation(kind), None, w, cx);
            }
        }))
    }
}

const ITEM: f32 = 42.;

impl Menu {
    fn row(&self, i: usize, p: Palette, cx: &Context<AppView>) -> Stateful<Div> {
        let Some(&index) = self.hits.get(i) else {
            let id = self.field.entity_id();
            return row()
                .id("browse-missing-folder")
                .role(Role::MenuItem)
                .aria_label("Choose a folder with Finder")
                .w_full()
                .h(px(ITEM))
                .gap(px(8.))
                .px(px(9.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(self.cursor == Some(i), |el| {
                    el.aria_active_descendant().bg(rgb(p.fill))
                })
                .hover(move |el| el.bg(rgb(p.selected)))
                .child(mask(icons::FOLDER_OPEN, p.muted))
                .child("Choose another folder…")
                .on_click(cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    app.browse_missing_folder(id, w, cx);
                }));
        };
        let choice = &self.choices[index];
        let checked = choice.path.as_ref() == self.previous;
        let id = self.field.entity_id();
        let title = explorer::folder_caption(&choice.path);
        row()
            .id(("creation-choice", index))
            .role(Role::MenuItemRadio)
            .aria_label(title.clone())
            .aria_toggled(accesskit::Toggled::from(checked))
            .tooltip(tip(title, p))
            .w_full()
            .h(px(ITEM))
            .gap(px(8.))
            .px(px(9.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(self.cursor == Some(i), |el| {
                el.aria_active_descendant().bg(rgb(p.fill))
            })
            .hover(move |el| el.bg(rgb(p.selected)))
            .child(mask(icons::FOLDER, p.muted))
            .child(
                column()
                    .flex_1()
                    .child(
                        div()
                            .when(checked, |el| el.font_weight(FontWeight::MEDIUM))
                            .line_height(px(17.))
                            .truncate()
                            .child(choice.label.clone()),
                    )
                    .when_some(choice.hint.clone(), |el, hint| {
                        el.child(
                            div()
                                .line_height(px(15.))
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(p.muted))
                                .truncate()
                                .child(hint),
                        )
                    }),
            )
            .when(checked, |el| {
                el.child(mask(icons::CHECK, p.text).size(px(15.)))
            })
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                app.choose_creation_folder(id, i, index, w, cx);
            }))
    }

    pub(super) fn layer(&self, sheet: &Sheet, p: Palette, cx: &Context<AppView>) -> Div {
        let id = self.field.entity_id();
        let count = self.count();
        let host = cx.entity();
        let list = if count == 0 {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(p.muted))
                .child(if self.choices.is_empty() {
                    "Loading folders…"
                } else {
                    "No matching folders"
                })
                .into_any_element()
        } else {
            uniform_list("creation-choices", count, move |range, _, cx| {
                host.update(cx, |app, cx| {
                    let Some(menu) = app
                        .chrome
                        .sheet
                        .as_ref()
                        .and_then(|sheet| sheet.folder_menu.as_ref())
                        .filter(|m| m.field.entity_id() == id)
                    else {
                        return vec![];
                    };
                    range
                        .take_while(|&i| i < menu.count())
                        .map(|i| menu.row(i, p, cx))
                        .collect()
                })
            })
            .size_full()
            .track_scroll(&self.scroll)
            .into_any_element()
        };
        let trigger = sheet.folder_anchors[self.kind as usize].clone();
        let gap = 6.;
        let rows = ITEM * count.clamp(1, 8) as f32;
        let warning = if self.partial { metrics::COMPACT } else { 0. };
        let height = px(PICKER_FRAME_HEIGHT + gap + rows + warning).min(px(384.));
        let card = popover(p)
            .id("creation-folder-menu")
            .role(Role::Menu)
            .aria_label(self.kind.description())
            .p(px(PICKER_PADDING))
            .gap(px(gap))
            .on_key_down(cx.listener(AppView::creation_key))
            .child(
                query_field("creation-folder-query", "Search folders", true, p)
                    .child(field_content(self.field.clone())),
            )
            .when(self.partial, |el| {
                el.child(
                    error_message(
                        "creation-folders-error",
                        "Some folders couldn’t be read.",
                        p,
                    )
                    .px(px(6.))
                    .truncate(),
                )
            })
            .child(div().flex_1().min_h_0().child(list));
        let card = menus::text_field_keys(card, &self.field);
        let popup = settings_dropdown(trigger, card, height);
        backdrop()
            .bg(transparent_black())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    app.close_creation_menu(id, w, cx);
                }),
            )
            .child(popup)
    }
}

#[cfg(feature = "markdown-check")]
impl Menu {
    pub(in crate::standalone::chrome::commands) fn visible_rows(&self) -> Vec<String> {
        self.hits
            .iter()
            .map(|&i| explorer::folder_caption(&self.choices[i].path))
            .collect()
    }
    pub(in crate::standalone::chrome::commands) fn list_bounds(&self) -> Bounds<Pixels> {
        self.scroll.0.borrow().base_handle.bounds()
    }
}

#[cfg(all(test, feature = "markdown-check"))]
impl AppView {
    pub(in crate::standalone) fn creation_rows_for_test(&self) -> Option<Vec<String>> {
        Some(
            self.chrome
                .sheet
                .as_ref()?
                .folder_menu
                .as_ref()?
                .visible_rows(),
        )
    }
    pub(in crate::standalone) fn creation_caption_for_test(
        &self,
        kind: CreationFolder,
    ) -> (&str, Option<&str>) {
        let sheet = self.chrome.sheet.as_ref().unwrap();
        let caption = sheet
            .entries
            .iter()
            .find(|row| matches!(row.run, Run::Setting(Setting::Creation(which)) if which == kind))
            .unwrap()
            .folder_caption
            .as_deref()
            .unwrap();
        (
            caption,
            sheet
                .folder_error
                .as_ref()
                .filter(|(k, _)| *k == kind)
                .map(|(_, msg)| msg.as_str()),
        )
    }
}
