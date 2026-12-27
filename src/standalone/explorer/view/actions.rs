use super::*;

// Keep the panel's real focus while moving its active descendant. The
// compact explorer stays visible, and editor shortcuts still see Files.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::standalone::explorer) enum FileControl {
    Workspace,
    Search,
    Sort,
    Files,
    Create,
    Note,
    Folder,
    Canvas,
}

pub(in crate::standalone::explorer) struct ControlFocus {
    target: FileControl,
    _blur: Subscription,
}

pub(super) fn ring(el: Stateful<Div>, p: Palette) -> Stateful<Div> {
    el.aria_active_descendant()
        .bg(rgb(p.hover))
        .border_1()
        .border_color(rgb(p.ring))
}

impl Explorer {
    // The logical selection survives a collapse. It is not a keyboard
    // target while only the section header or toolbar has focus.
    pub(in crate::standalone::explorer) fn tree_has_focus(&self, w: &Window) -> bool {
        self.sections.files && self.control.is_none() && self.focus.is_focused(w)
    }

    pub(in crate::standalone::explorer) fn at_control(&self, target: FileControl) -> bool {
        self.menu.is_none() && self.control.as_ref().is_some_and(|c| c.target == target)
    }

    pub(in crate::standalone::explorer) fn clear_control(&mut self) {
        self.control = None;
        self.new_actions = false;
    }

    pub(super) fn toggle_files_section(&mut self, w: &mut Window, cx: &mut Context<AppView>) {
        self.sections.files = !self.sections.files;
        if self.sections.files {
            w.focus(&self.focus, cx);
        }
    }
}

impl AppView {
    fn focus_file_control(&mut self, target: FileControl, w: &mut Window, cx: &mut Context<Self>) {
        let panel = &mut self.explorer;
        w.focus(&panel.focus, cx);
        panel.keyboard = true;
        panel.new_actions = matches!(
            target,
            FileControl::Note | FileControl::Folder | FileControl::Canvas
        );
        if let Some(cursor) = &mut panel.control {
            cursor.target = target;
        } else {
            panel.control = Some(ControlFocus {
                target,
                _blur: cx.on_blur(&panel.focus, w, |app, _, cx| {
                    app.explorer.clear_control();
                    cx.notify();
                }),
            });
        }
        cx.notify();
    }

    pub(in crate::standalone::explorer) fn file_control_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use FileControl::*;
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let target = self.explorer.control.as_ref().map(|control| control.target);
        if m.platform || m.control || m.alt {
            return target.is_some();
        }
        if key == "tab" && self.explorer.folder.is_some() && self.explorer.opening.is_none() {
            let next = match (target, m.shift) {
                (None, false) => return false,
                (None, true) if self.explorer.new_actions => Canvas,
                (None, true) | (Some(Files), false) => Create,
                (Some(Create | Note), true) | (Some(Sort), false) => Files,
                (Some(Files), true) | (Some(Search), false) => Sort,
                (Some(Sort), true) | (Some(Workspace), false) => Search,
                (Some(Search), true) => Workspace,
                (Some(Note), false) => Folder,
                (Some(Folder), true) => Note,
                (Some(Folder), false) => Canvas,
                (Some(Canvas), true) => Folder,
                (Some(Create | Canvas), false) | (Some(Workspace), true) => {
                    self.explorer.clear_control();
                    if m.shift {
                        self.return_to_editor(w, cx);
                    } else {
                        self.explorer.expand_files();
                        self.explorer.show_cursor();
                    }
                    cx.notify();
                    cx.stop_propagation();
                    return true;
                }
            };
            self.focus_file_control(next, w, cx);
        } else if let Some(target) = target {
            if key == "escape" && matches!(target, Note | Folder | Canvas) {
                self.focus_file_control(Create, w, cx);
            } else if key == "escape" {
                self.explorer.clear_control();
                if self.explorer.sections.files {
                    self.explorer.show_cursor();
                    cx.notify();
                } else {
                    self.return_to_editor(w, cx);
                }
            } else if !event.is_held && matches!(key, "enter" | "space") {
                match target {
                    Workspace => self.workspace_menu(w, cx),
                    Search => self.quick_open(w, cx),
                    Sort => {
                        let panes = self.panes(w);
                        let edge = if self.explorer.right {
                            w.viewport_size().width - px(RAIL)
                        } else if self.chrome.focused() {
                            px(self.focus_files_width(w))
                        } else if panes.compact {
                            w.viewport_size().width
                        } else {
                            px(RAIL + panes.files)
                        };
                        let x = edge - px(FRAME + INSET + 2. + metrics::CONTROL / 2.);
                        self.sort_menu(point(x, px(49.)), w, cx);
                    }
                    Files => {
                        self.explorer.toggle_files_section(w, cx);
                        self.explorer.remember_session();
                        cx.notify();
                    }
                    Create => self.focus_file_control(Note, w, cx),
                    Note => self.start_create(NewKind::Note, Path::new(""), w, cx),
                    Folder => self.start_create(NewKind::Folder, Path::new(""), w, cx),
                    Canvas => self.start_create(NewKind::Canvas, Path::new(""), w, cx),
                }
            }
        } else {
            return false;
        }
        cx.stop_propagation();
        true
    }

    pub(super) fn rail(&self, visible: bool, p: Palette, cx: &Context<Self>) -> Div {
        column()
            .flex_shrink_0()
            .items_center()
            .w(px(RAIL - 4.))
            .when(self.explorer.right, |rail| rail.mr(px(4.)))
            .when(!self.explorer.right, |rail| rail.ml(px(4.)))
            .mt(px(FRAME))
            .mb(px(bottom_inset(self.chrome.focused())))
            .pt(px(4.))
            .gap(px(8.))
            .bg(rgb(if p.dark() { p.panel } else { p.selected }))
            .rounded(px(18.))
            .border_1()
            .border_color(rgb(p.line))
            .child(
                sidebar_toggle(
                    "toggle-explorer",
                    if visible {
                        "Hide File Explorer  ⌥⌘E"
                    } else {
                        "Show File Explorer  ⌥⌘E"
                    },
                    self.explorer.right,
                    visible,
                    p,
                )
                .on_click(cx.listener(|app, _, w, cx| app.toggle_explorer(w, cx))),
            )
            .child(div().w(px(24.)).h(px(1.)).bg(rgb(p.line)))
            .child(
                icon_button("focus-files", "Files  ⌃⌘E", icons::FOLDERS, p)
                    .size(px(32.))
                    .when(visible, |el| el.bg(rgb(p.panel)))
                    .on_click(cx.listener(|app, _, w, cx| app.focus_files(w, cx))),
            )
            .child(
                icon_button("toggle-tasks", "Task Board  ⌥⌘T", icons::BOARD, p)
                    .size(px(32.))
                    .aria_expanded(self.tasks.shown)
                    .when(self.tasks.shown, |el| el.bg(rgb(p.panel)))
                    .on_click(cx.listener(|app, _, w, cx| app.toggle_tasks(w, cx))),
            )
            .child(div().flex_1())
            .child(
                icon_button("settings", "Settings  ⌘,", icons::SETTINGS, p)
                    .aria_label("Settings")
                    .aria_keyshortcuts("⌘,")
                    .size(px(32.))
                    .mb(px(8.))
                    .on_click(cx.listener(|app, _, w, cx| app.show_settings(w, cx))),
            )
    }

    pub(super) fn create_actions(
        &self,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let group = div()
            .id("create-actions")
            .role(Role::Group)
            .aria_label("File actions")
            .flex()
            .items_center()
            .justify_end()
            .flex_shrink_0()
            .h(px(28.))
            .when(self.explorer.control.is_some(), |el| {
                el.on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.explorer.clear_control();
                    cx.notify();
                }))
            })
            .on_hover(cx.listener(|app, hover: &bool, w, cx| {
                if *hover && app.explorer.at_control(FileControl::Create) {
                    app.focus_file_control(FileControl::Note, w, cx);
                } else if !app.explorer.at_control(FileControl::Note)
                    && !app.explorer.at_control(FileControl::Folder)
                    && !app.explorer.at_control(FileControl::Canvas)
                    && app.explorer.new_actions != *hover
                {
                    app.explorer.new_actions = *hover;
                    cx.notify();
                }
            }));
        if self.explorer.new_actions {
            group
                .child(
                    icon_button(
                        "new-note",
                        self.chrome.bindings.hint("New Note", &menus::NewNote),
                        icons::FILE_PLUS,
                        p,
                    )
                    .when(self.explorer.at_control(FileControl::Note), |el| {
                        ring(el, p)
                    })
                    .on_click(cx.listener(|app, _, w, cx| {
                        app.start_create(NewKind::Note, Path::new(""), w, cx)
                    })),
                )
                .child(
                    icon_button("new-folder", "New Folder  ⇧⌘N", icons::FOLDER_PLUS, p)
                        .when(self.explorer.at_control(FileControl::Folder), |el| {
                            ring(el, p)
                        })
                        .on_click(cx.listener(|app, _, w, cx| {
                            app.start_create(NewKind::Folder, Path::new(""), w, cx)
                        })),
                )
                .child(
                    icon_button("new-canvas", "New Canvas", icons::CANVAS, p)
                        .when(self.explorer.at_control(FileControl::Canvas), |el| {
                            ring(el, p)
                        })
                        .on_click(cx.listener(|app, _, w, cx| {
                            app.start_create(NewKind::Canvas, Path::new(""), w, cx)
                        })),
                )
        } else {
            group.child(
                icon_button("create", "Create", icons::PLUS, p)
                    .aria_expanded(false)
                    .when(self.explorer.at_control(FileControl::Create), |el| {
                        ring(el, p)
                    })
                    .on_click(cx.listener(|app, _, w, cx| {
                        app.focus_file_control(FileControl::Note, w, cx);
                    })),
            )
        }
    }

    pub(super) fn name_row(
        &self,
        depth: usize,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(edit) = &self.explorer.creation else {
            return div().into_any_element();
        };
        let kind = if let Some(item) = &edit.rename {
            item.kind
        } else if edit.kind == NewKind::Note {
            Kind::Note
        } else {
            Kind::Folder
        };
        row()
            .id("create-name")
            .w_full()
            .h(px(ROW))
            .pl(px(15. + self.indent(depth, w)))
            .pr(px(5.))
            .gap(px(6.))
            .child(glyph(kind, false, p))
            .child(
                labeled_field(
                    "create-name-input",
                    if edit.rename.is_some() {
                        "Rename item"
                    } else if edit.kind == NewKind::Note {
                        "New note name"
                    } else {
                        "New folder name"
                    },
                    true,
                    edit.error.is_some(),
                    p,
                )
                .flex_1()
                .h_full()
                .bg(rgb(p.panel))
                .rounded(px(6.))
                .px(px(4.))
                .child(field_content(edit.field.clone()).h_full()),
            )
            .on_mouse_down_out(cx.listener(|app, _, w, cx| {
                // A field menu is drawn in window coordinates, outside this row.
                if !app
                    .explorer
                    .name_field()
                    .is_some_and(|field| field.read(cx).context_menu_open(cx))
                {
                    app.cancel_creation(w, cx);
                }
            }))
            .into_any_element()
    }
}

pub(super) fn root_item() -> Item {
    Item {
        path: Arc::from(Path::new("")),
        kind: Kind::Folder,
        inode: None,
        notes_inode: None,
    }
}
