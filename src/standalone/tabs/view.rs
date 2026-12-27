use super::super::ui::*;
use super::{
    panes::{BUTTON_GAP, TAB_GAP, TAB_HEIGHT},
    *,
};
use accesskit::Role;
use obim_native_editor::ui::context_menu::{ContextMenuExt, MenuHost, MenuItem as Item};

#[derive(Clone)]
pub(super) enum Action {
    Note(explorer::NoteTarget, explorer::NoteAction),
    Export(EntityId, uuid::Uuid, PathBuf),
    OpenPdf(EntityId, Box<pdf::Source>),
    Image(EntityId, Box<media::Source>, media::ImageAction),
    Pdf(EntityId, disk::Stamp, pdf::Action),
    Select(EntityId),
    Navigate(EntityId, Direction),
    Inspector,
    Board,
    CloseBoard,
    Close(EntityId),
    Reopen,
    Place(EntityId, Placement),
    OpenInNewPane(EntityId),
}

struct TabLabel {
    id: EntityId,
    title: String,
    path: Option<String>,
}

pub(super) struct Drag {
    pub(super) id: EntityId,
    start: Point<Pixels>,
    pub(super) copy: bool,
    pub(super) position: Option<Point<Pixels>>,
    scrolling: Option<Task<()>>,
}

fn edge_step(scroll: &ScrollHandle, position: Point<Pixels>) -> Pixels {
    let b = scroll.bounds();
    if !b.contains(&position) {
        return px(0.);
    }
    // Obim accelerates through the last 40 px up to 18 px per frame.
    // Retain a stationary middle for the smallest icon-only tab strips.
    let edge = (zoom::base(b.size.width) / 3.).min(40.);
    let left = zoom::base(position.x - b.left());
    let right = zoom::base(b.right() - position.x);
    if left.min(right) < edge {
        let speed = ((edge - left.min(right)) * 18. / edge).ceil();
        return px(if left < right { speed } else { -speed });
    }
    px(0.)
}

fn scroll_by(scroll: &ScrollHandle, step: Pixels) -> bool {
    let old = scroll.offset().x;
    let new = (old + step).clamp(-scroll.max_offset().x, px(0.));
    if old == new {
        return false;
    }
    scroll.set_offset(point(new, px(0.)));
    true
}

impl Pane {
    pub(super) fn insert_at(&self, point: Point<Pixels>, len: usize) -> Option<usize> {
        let bounds = self.scroll.bounds();
        if !bounds.contains(&point) {
            return None;
        }
        let x = point.x - self.scroll.offset().x;
        Some(
            (0..len)
                .find(|&i| {
                    self.scroll
                        .bounds_for_item(i)
                        .is_some_and(|b| x < b.center().x)
                })
                .unwrap_or(len),
        )
    }

    pub(super) fn insertion_x(&self, index: usize, len: usize) -> Option<Pixels> {
        if len == 0 {
            return None;
        }
        let b = self.scroll.bounds_for_item(index.min(len - 1))?;
        let x = if index == len { b.right() } else { b.left() };
        Some((x + self.scroll.offset().x).clamp(
            self.scroll.bounds().left(),
            (self.scroll.bounds().right() - px(2.)).max(self.scroll.bounds().left()),
        ))
    }
}

impl AppView {
    pub(in crate::standalone) fn tab_title(&self, id: EntityId) -> String {
        let name = self.tab_name(id);
        let path = Path::new(&name);
        if obim_native_editor::file_type::FileType::of(path)
            == obim_native_editor::file_type::FileType::Markdown
        {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            name
        }
    }

    // Obim uses the complete workspace-relative path for every repeated
    // title in this strip, including another view of the same file.
    fn tab_labels(&self, order: impl Iterator<Item = EntityId>) -> Vec<TabLabel> {
        let mut labels = Vec::new();
        let mut counts = HashMap::<String, usize>::new();
        for id in order {
            let title = self.tab_title(id);
            *counts.entry(title.clone()).or_default() += 1;
            labels.push(TabLabel {
                id,
                title,
                path: None,
            });
        }
        let root = self.explorer.root();
        for label in &mut labels {
            if counts[&label.title] > 1
                && let Some(path) = self.tab_file(label.id).location()
            {
                label.path = Some(
                    root.and_then(|root| path.strip_prefix(root).ok())
                        .unwrap_or(path)
                        .display()
                        .to_string(),
                );
            }
        }
        labels
    }

    fn tab_path(&self, id: EntityId) -> String {
        let doc = self.tab_file(id);
        doc.resource()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| self.tab_title(id))
    }

    fn tab_icon(&self, id: EntityId) -> &'static [u8] {
        let file = self.tab_file(id);
        if file.is_canvas() {
            icons::CANVAS
        } else if file.pdf.is_some() {
            icons::PDF
        } else {
            file.preview
                .as_deref()
                .map_or(icons::FILE_TEXT, media::Source::icon)
        }
    }

    fn show_board_tab_menu(&mut self, at: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.board || !self.can_change_tab(cx) {
            return;
        }
        self.tabs.menu = Some(ContextMenu::new(
            "Task Board",
            at,
            vec![Item::action("Close tab", Action::CloseBoard).icon(icons::CLOSE)],
        ));
        w.focus(&self.tabs.focus, cx);
        cx.notify();
    }

    pub(in crate::standalone) fn show_image_menu(
        &mut self,
        id: EntityId,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use media::ImageAction;
        if !self.can_change_tab(cx) || !self.activate_column(id, w, cx) {
            return;
        }
        let Some(source) = &self.file.preview else {
            return;
        };
        let command = |action| Action::Image(id, source.clone(), action);
        let rows = vec![
            Item::action("Copy image", command(ImageAction::Copy))
                .icon(icons::COPY)
                .shortcut("⌘C")
                .disabled(!self.image_ready(id)),
            Item::separator(),
            Item::action("Open in default app", command(ImageAction::Open))
                .icon(icons::ARROW_UP_RIGHT),
            Item::action("Show in Finder", command(ImageAction::Reveal)).icon(icons::FOLDER_OPEN),
            Item::action("Save a copy", command(ImageAction::Save)).icon(icons::COPY),
        ];
        self.tabs.menu = Some(ContextMenu::new("Image actions", at, rows));
        w.focus(&self.tabs.focus, cx);
        cx.notify();
    }

    pub(in crate::standalone) fn show_pdf_menu(
        &mut self,
        id: EntityId,
        at: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) || !self.activate_column(id, w, cx) {
            return;
        }
        let Some(file) = &self.file.pdf else {
            return;
        };
        let stamp = file.source.stamp;
        let Some(menu) = self.pdf_menu(id, at, |cmd| Action::Pdf(id, stamp, cmd)) else {
            return;
        };
        self.tabs.menu = Some(menu);
        w.focus(&self.tabs.focus, cx);
        cx.notify();
    }

    // At the narrowest widths, keep the document and All tabs in place.
    // Displaced controls remain reachable from the same pane's menu.
    fn strip_controls(&self, bar: usize, width: f32) -> (bool, bool) {
        let board = self.tabs.board && bar == 0 && width >= panes::ONE_EXTRA;
        let enough = if board {
            panes::SMALL_COLUMN
        } else {
            panes::ONE_EXTRA
        };
        let inspector = !self.chrome.focused()
            && self.on_inspector_side(bar, self.tabs.header_count())
            && width >= enough;
        (board, inspector)
    }

    fn overflow_controls(&self, owner: EntityId, rows: &mut Vec<Item<Action>>) {
        use crate::standalone::menus::{GoBack, GoForward, ToggleInspector};

        let bar = if self.tabs.combined() {
            0
        } else {
            self.tabs.position(owner).unwrap().0
        };
        let pane = &self.tabs.panes[bar];
        let width = zoom::base(pane.toolbar.get().size.width);
        let (board, inspector) = self.strip_controls(bar, width);
        let mut actions = Vec::new();
        if !self.tasks.shown && zoom::base(pane.bounds.get().size.width) < panes::SMALL_COLUMN {
            let back = self.tabs.destination(owner, Direction::Back);
            let forward = self.tabs.destination(owner, Direction::Forward);
            if back.is_some() || forward.is_some() {
                actions.push(
                    Item::action("Go back", Action::Navigate(owner, Direction::Back))
                        .shortcut(self.chrome.bindings.label(&GoBack))
                        .disabled(back.is_none()),
                );
                actions.push(
                    Item::action("Go forward", Action::Navigate(owner, Direction::Forward))
                        .shortcut(self.chrome.bindings.label(&GoForward))
                        .disabled(forward.is_none()),
                );
            }
        }
        if !inspector
            && !self.chrome.focused()
            && self.on_inspector_side(bar, self.tabs.header_count())
        {
            let visible = self.inspector.visible;
            actions.push(
                Item::action("Toggle note inspector", Action::Inspector)
                    .compact_label("Inspector")
                    .icon(icons::sidebar_icon(!self.explorer.right, visible))
                    .shortcut(self.chrome.bindings.label(&ToggleInspector))
                    .checked(visible),
            );
        }
        if !board && self.tabs.board && bar == 0 {
            actions.push(Item::action("Close Task Board", Action::CloseBoard).icon(icons::CLOSE));
        }
        if !actions.is_empty() {
            rows.push(Item::separator());
            rows.extend(actions);
        }
    }

    fn tab_and_pane_items(&self, selected: Option<EntityId>) -> Vec<Item<Action>> {
        let mut rows = vec![
            Item::action("Reopen closed tab", Action::Reopen)
                .compact_label("Reopen tab")
                .icon(icons::UNDO)
                .shortcut(
                    self.chrome
                        .bindings
                        .label(&crate::standalone::menus::ReopenTab),
                )
                .disabled(!self.can_reopen_tab()),
        ];
        if let Some(id) = selected.filter(|_| !self.tasks.shown) {
            rows.push(Item::separator());
            let (i, _) = self.tabs.position(id).unwrap();
            let count = self.tabs.panes.len();
            rows.push(
                Item::action("Open in new pane", Action::OpenInNewPane(id))
                    .compact_label("New pane")
                    .icon(icons::NEW_PANE)
                    .shortcut("⌘\\")
                    .disabled(!self.tabs.can_split()),
            );
            let mut add = |title: &'static str, compact, icon: &'static [u8], target| {
                rows.push(
                    Item::action(title, Action::Place(id, target))
                        .compact_label(compact)
                        .icon(icon),
                );
            };
            if self.tabs.panes[i].tabs.len() > 1 && self.tabs.can_split() {
                add(
                    "Split left",
                    "Split left",
                    icons::sidebar_icon(false, true),
                    Placement::Split(i),
                );
                add(
                    "Split right",
                    "Split right",
                    icons::sidebar_icon(true, true),
                    Placement::Split(i + 1),
                );
            }
            if i > 0 {
                add(
                    "Move tab to left pane",
                    "Move left",
                    icons::ARROW_LEFT,
                    Placement::Insert(i - 1, self.tabs.panes[i - 1].tabs.len()),
                );
            }
            if i + 1 < count {
                add(
                    "Move tab to right pane",
                    "Move right",
                    icons::ARROW_RIGHT,
                    Placement::Insert(i + 1, 0),
                );
            }
        }
        rows
    }

    pub(in crate::standalone) fn show_tabs_menu(
        &mut self,
        context: Option<(EntityId, Point<Pixels>)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) {
            return;
        }
        let owner = self.editor.entity_id();
        let mut rows = Vec::new();
        if let Some((id, _)) = context {
            rows.push(
                Item::action("Close tab", Action::Close(id))
                    .icon(icons::CLOSE)
                    .shortcut(
                        self.chrome
                            .bindings
                            .label(&crate::standalone::menus::CloseNote),
                    ),
            );
            if let Some(target) = self.note_target(id) {
                rows.push(Item::separator());
                rows.extend(self.note_menu_items(id, target, cx));
            }
        } else {
            let pane = self.tabs.position(owner).unwrap().0;
            let combined = self.tabs.combined();
            rows.push(Item::heading("Open tabs"));
            if self.tabs.board && (combined || pane == 0) {
                rows.push(
                    Item::action("Task Board", Action::Board)
                        .icon(icons::BOARD)
                        .checked(self.tasks.shown),
                );
            }
            for TabLabel {
                id,
                mut title,
                path,
            } in self.tab_labels(
                self.tabs
                    .panes
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| combined || *index == pane)
                    .flat_map(|(_, group)| group.tabs.iter().copied())
                    .filter(|&id| !self.tasks.temporary_view(id)),
            ) {
                if combined && self.shared_tab(id) {
                    title.push_str(&format!(", pane {}", self.tabs.position(id).unwrap().0 + 1));
                }
                if let Some(phase) = self.tab_save_phase(id, cx) {
                    title.push_str(", ");
                    title.push_str(phase.label());
                }
                let mut row = Item::action(title, Action::Select(id))
                    .icon(self.tab_icon(id))
                    .checked(!self.tasks.shown && id == self.editor.entity_id());
                if let Some(path) = path {
                    row = row.detail(path);
                }
                rows.push(row);
            }
            let selected = (!self.tasks.shown).then_some(owner);
            rows.push(Item::separator());
            if let Some(id) = selected
                && let Some(target) = self.note_target(id)
            {
                rows.push(
                    Item::submenu("Current file options", self.note_menu_items(id, target, cx))
                        .compact_label("File options")
                        .icon(self.tab_icon(id)),
                );
            }
            rows.extend(self.tab_and_pane_items(selected));
            self.overflow_controls(owner, &mut rows);
        }
        let menu = ContextMenu::new(
            if context.is_some() {
                "Tab actions"
            } else {
                "Open tabs"
            },
            context.map_or_else(
                || {
                    self.tabs.panes[if self.tabs.combined() {
                        0
                    } else {
                        self.tabs.position(self.editor.entity_id()).unwrap().0
                    }]
                    .anchor
                    .bottom_right()
                },
                |(_, p)| p,
            ),
            rows,
        );
        self.tabs.menu_owner = context.is_none().then(|| {
            if self.chrome.keyboard(w) == Some(chrome::KeyTarget::Tabs) {
                MenuTriggerOwner::KeyboardTabs(owner)
            } else {
                MenuTriggerOwner::AllTabs(owner)
            }
        });
        self.tabs.menu = Some(if context.is_some() {
            menu.min_width(explorer::file_menu::MIN_WIDTH)
        } else {
            menu.align_end()
        });
        w.focus(&self.tabs.focus, cx);
        cx.notify();
    }

    fn toolbar_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if ContextMenu::<Action>::key(self, e, w, cx) {
            return;
        }
        if e.keystroke.key == "escape" {
            let held = self.tabs.dragging();
            self.cancel_tab_gesture(w, cx);
            if !held {
                self.return_to_editor(w, cx);
            }
            cx.stop_propagation();
        }
    }

    pub(in crate::standalone) fn cancel_tab_gesture(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = self.tabs.dragging();
        self.tabs.cancel();
        if held {
            self.end_tab_press(w, cx);
        }
    }

    // The toolbar owns Escape while a pointer is held. A click and a
    // cancelled drag both leave the pressed tab active, including any
    // unfinished property field that came back with that tab.
    fn end_tab_press(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.focus.is_focused(w) {
            if let Some(field) = self.property_focus(cx) {
                w.focus(&field, cx);
            } else {
                self.return_to_editor(w, cx);
            }
        }
        cx.notify();
    }

    // Middle-click closes on release. Dragging off the original tab must
    // neither close it nor dismiss the tab under the pointer on mouse-up.
    fn middle_close(
        &self,
        tab: Stateful<Div>,
        target: CloseTarget,
        width: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        tab.on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |app, _, _, cx| {
                app.tabs.middle_press = app.can_change_tab(cx).then_some(target);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .when(self.tabs.middle_press == Some(target), |tab| {
            tab.on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|app, _, _, cx| {
                    app.tabs.middle_press = None;
                    cx.notify();
                }),
            )
        })
        .on_mouse_up(
            MouseButton::Middle,
            cx.listener(move |app, _, w, cx| {
                if app.tabs.middle_press.take() == Some(target) && app.can_change_tab(cx) {
                    match target {
                        CloseTarget::Document(id) => app.pointer_close_tab(id, width, w, cx),
                        CloseTarget::Board => app.close_board(w, cx),
                    }
                    cx.stop_propagation();
                }
            }),
        )
    }

    // Keep the following close button underneath the pointer, but only
    // when the tab actually closed without a prompt or a layout change.
    fn pointer_close_tab(
        &mut self,
        id: EntityId,
        width: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, slot)) = self.tabs.position(id) else {
            return;
        };
        let (bar, index) = if self.tabs.combined() {
            (
                0,
                self.tabs.panes[..pane]
                    .iter()
                    .map(|p| p.tabs.len())
                    .sum::<usize>()
                    + slot,
            )
        } else {
            (pane, slot)
        };
        let owner = self.tabs.panes[bar].id;
        let remaining = self.tabs.header_len(bar) - 1;
        self.close_tab(id, w, cx);
        if let Some(row) = self.tabs.panes.get(bar)
            && row.id == owner
            && self.tabs.header_len(bar) == remaining
        {
            row.frozen_width
                .set((index < remaining).then_some((remaining, width)));
        }
    }

    fn note_tab(
        &self,
        TabLabel {
            id,
            title: label,
            path,
        }: TabLabel,
        selected: EntityId,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focused = id == self.editor.entity_id();
        let active = !self.tasks.board_visible() && id == selected;
        let phase = self.tab_save_phase(id, cx);
        let ink = if active { p.text } else { p.muted };
        let close_label = match &path {
            Some(context) => format!("Close {label}, {context}"),
            None => format!("Close {label}"),
        };
        let parent = self.pdf_parent_label(id);
        let is_pdf = self.tab_file(id).pdf.is_some();
        let mut tip_text = self.tab_path(id);
        if let Some(phase) = phase {
            tip_text.push_str(", ");
            tip_text.push_str(phase.label());
        }
        let icon_only = width < 56.;
        let small = width < 90.;
        let tab = row()
            .id(("workspace-tab", id.as_u64()))
            .role(Role::Tab)
            .aria_selected(active)
            .aria_label(tip_text.clone())
            .when_some(parent.clone(), |tab, name| {
                tab.aria_description(format!(
                    "Note in {name}. Press Down to open the parent PDF."
                ))
                .on_hover(cx.listener(move |app, inside: &bool, _, cx| {
                    app.pdf_parent_hover(id, *inside, false, cx)
                }))
            })
            .group("workspace-tab")
            .relative()
            .h(px(TAB_HEIGHT))
            .w(px(width))
            .flex_shrink_0()
            .pr(px(if small { 1. } else { 5. }))
            .rounded(px(metrics::CONTROL_RADIUS))
            .text_color(rgb(ink))
            .border_1()
            .border_color(transparent_black())
            .when(!active && self.tabs.drag.is_none(), |el| {
                el.hover(move |el| el.bg(rgb(p.hover)).text_color(rgb(p.text)))
            })
            .when(active, |el| el.bg(rgb(p.document().paper)))
            .when(active && focused, |tab| {
                self.keyboard_target(chrome::KeyTarget::Tabs, tab, p, cx)
            })
            .when(active && focused && self.tabs.header_count() > 1, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(8.))
                        .right(px(8.))
                        .h(px(2.))
                        .rounded(px(1.))
                        .bg(rgb(p.accent)),
                )
            })
            .when(
                self.tabs
                    .drag
                    .as_ref()
                    .is_some_and(|a| a.id == id && a.position.is_some()),
                |el| el.opacity(0.55),
            )
            .on_context_menu(cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                app.show_tabs_menu(Some((id, e.position)), w, cx);
            }))
            .child(
                row()
                    .id("tab-name")
                    .flex_1()
                    .h_full()
                    .pl(px(if small { 2. } else { 9. }))
                    .gap(px(if small { 2. } else { 7. }))
                    .cursor_pointer()
                    .when(parent.is_none(), |el| {
                        el.tooltip(tip(
                            format!("{tip_text}\nDrag to split. Option-drag for another view."),
                            p,
                        ))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                            if !app.can_change_tab(cx) || app.tabs.position(id).is_none() {
                                return;
                            }
                            // Obim activates on the primary press, before the
                            // pointer can cross the drag threshold.
                            app.select_tab(id, true, w, cx);
                            app.tabs.drag = Some(Drag {
                                id,
                                start: e.position,
                                copy: e.modifiers.alt,
                                position: None,
                                scrolling: None,
                            });
                            w.focus(&app.tabs.focus, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |app, e: &ClickEvent, w, cx| {
                        if e.is_keyboard() && app.can_change_tab(cx) {
                            app.select_tab(id, true, w, cx);
                        }
                    }))
                    .when(is_pdf && !small, |el| {
                        el.child(icons::pdf_icon(px(metrics::ICON)))
                    })
                    // Obim labels a normal note tab by title alone. Retain
                    // the file glyph for icon-only tabs and media previews.
                    .when(
                        icon_only
                            || (!small
                                && (self.tab_file(id).preview.is_some()
                                    || self.tab_file(id).is_canvas())),
                        |el| {
                            el.child(
                                mask(self.tab_icon(id), if active { p.accent } else { ink })
                                    .size(px(15.)),
                            )
                        },
                    )
                    .when(!icon_only, |el| {
                        el.child(match path {
                            None => div().min_w_0().flex_1().truncate().child(label),
                            Some(context) => column()
                                .flex_1()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(metrics::DETAIL))
                                        .line_height(px(15.))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(10.))
                                        .line_height(px(12.))
                                        .text_color(rgb(p.muted))
                                        .child(context),
                                ),
                        })
                    })
                    .when(parent.is_some() && width > 120., |el| {
                        el.child(
                            div()
                                .px(px(4.))
                                .h(px(15.))
                                .rounded(px(4.))
                                .text_size(px(10.))
                                .font_weight(FontWeight::MEDIUM)
                                .bg(rgb(p.hover))
                                .text_color(rgb(p.muted))
                                .child("PDF"),
                        )
                    })
                    .when_some(phase, |d, phase| {
                        let color = phase.color(p);
                        d.child(
                            row()
                                .flex_shrink_0()
                                .size(px(11.))
                                .when(icon_only, |dot| dot.absolute().left_0().top_0())
                                .justify_center()
                                .rounded_full()
                                .when(phase == chrome::SavePhase::Conflict, |dot| {
                                    dot.bg(rgba((color << 8) | 0x33))
                                })
                                .child(dot(color).size(px(7.))),
                        )
                    }),
            )
            .child(
                icon_button("close-tab", "Close tab", icons::CLOSE, p)
                    .size(px(if icon_only { 16. } else { 20. }))
                    .aria_label(close_label)
                    .when(!active, |d| {
                        d.opacity(0.)
                            .group_hover("workspace-tab", |d| d.opacity(1.))
                    })
                    .on_click(cx.listener(move |app, event: &ClickEvent, w, cx| {
                        cx.stop_propagation();
                        if event.is_keyboard() {
                            app.close_tab(id, w, cx);
                        } else {
                            app.pointer_close_tab(id, width, w, cx);
                        }
                    })),
            );
        self.middle_close(tab, CloseTarget::Document(id), width, cx)
    }

    pub(super) fn navigation_buttons(
        &self,
        active: EntityId,
        compact: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        // Keep Back and Forward in stable positions when navigating to
        // the end of either stack. With no history, let the title expand.
        if compact
            && self.tabs.destination(active, Direction::Back).is_none()
            && self.tabs.destination(active, Direction::Forward).is_none()
        {
            return None;
        }
        let button = |dir: Direction, label: &'static str| {
            let path = self.tabs.destination(active, dir);
            let name = path
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy());
            let hint = match name {
                Some(name) => format!("{label} to {name}"),
                None => label.to_owned(),
            };
            arrow_button(
                (label, active.as_u64()),
                hint,
                dir == Direction::Forward,
                path.is_some(),
                p,
                cx.listener(move |app, _, w, cx| {
                    if app.activate_column(active, w, cx) {
                        app.navigate(dir, w, cx)
                    }
                }),
            )
            .w(px(if compact { panes::SMALL_BUTTON } else { 26. }))
            .h(px(metrics::CONTROL))
        };
        Some(
            row()
                .flex_shrink_0()
                .child(button(Direction::Back, "Go back"))
                .child(button(Direction::Forward, "Go forward")),
        )
    }

    pub(in crate::standalone) fn workspace_toolbar(
        &self,
        bar: usize,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let state = &self.tabs;
        let pane = &state.panes[bar];
        let (board, show_inspector) = self.strip_controls(bar, width);
        let controls = !self.chrome.focused();
        let active = self.pane_content(bar);
        let expanded = matches!(
            state.menu_owner,
            Some(MenuTriggerOwner::AllTabs(id) | MenuTriggerOwner::KeyboardTabs(id)) if id == active
        );
        // All tabs stays next to the titles, including in focus mode.
        let buttons = 1. + f32::from(show_inspector) + f32::from(board);
        let compact = width < 78. + buttons * (TAB_HEIGHT + BUTTON_GAP);
        let (button, gap) = if width < panes::TITLED_COLUMN {
            (panes::SMALL_BUTTON, panes::SMALL_GAP)
        } else if compact {
            (metrics::COMPACT, BUTTON_GAP)
        } else {
            (TAB_HEIGHT, BUTTON_GAP)
        };
        let available = width - 2. * gap - buttons * (button + gap);
        // Preserve two usable drag targets
        // in a compact bar. Scroll when even two short titles won't fit.
        let min_width = ((available - TAB_GAP) / 2.).clamp(104., 128.);
        let count = state.header_len(bar);
        let sizing = (px(available), state.combined());
        let resized = pane.width.replace(sizing) != sizing;
        if resized || pane.frozen_width.get().is_some_and(|(len, _)| len != count) {
            pane.frozen_width.set(None);
        }
        let tab_width = pane.frozen_width.get().map_or_else(
            || {
                ((available + TAB_GAP) / count as f32 - TAB_GAP)
                    .clamp(min_width, 180.)
                    .min(available.max(panes::MIN_TAB))
            },
            |(_, width)| width,
        );
        let all;
        let order = if state.combined() {
            all = state.order().collect::<Vec<_>>();
            &all
        } else {
            &pane.tabs
        };
        // ScrollHandle has no prior horizontal overflow on the first frame.
        // On mount and when combining bars, position the selected title using
        // the same widths as the flex row. Leave manual scrolling alone.
        if resized && let Some(index) = order.iter().position(|&id| id == active) {
            let start = (tab_width + TAB_GAP) * index as f32;
            let x = zoom::base(pane.scroll.offset().x)
                .clamp(-start, (available - start - tab_width).max(-start).min(0.));
            pane.scroll.set_offset(point(px(x), px(0.)));
        }
        let tabs = row()
            .id("workspace-tab-list")
            .role(Role::TabList)
            .aria_label(if state.combined() {
                "All pane tabs".to_string()
            } else {
                format!("Pane {} tabs", bar + 1)
            })
            .flex_1()
            .h(px(TAB_HEIGHT))
            .gap(px(TAB_GAP))
            .overflow_x_scroll()
            .track_scroll(&pane.scroll)
            .on_hover(cx.listener(move |app, inside: &bool, _, cx| {
                if !inside
                    && let Some(pane) = app.tabs.panes.get(bar)
                    && pane.frozen_width.take().is_some()
                {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |app, e: &MouseMoveEvent, _, cx| {
                if let Some(pane) = app.tabs.panes.get(bar)
                    && let Some((len, _)) = pane.frozen_width.get()
                    && !(0..len).any(|i| {
                        pane.scroll
                            .bounds_for_item(i)
                            .is_some_and(|b| b.contains(&(e.position - pane.scroll.offset())))
                    })
                {
                    pane.frozen_width.set(None);
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |app, e: &ScrollEvent, _, cx| {
                let delta = match e.delta {
                    ScrollDelta::Pixels(p) => p,
                    ScrollDelta::Lines(p) => point(px(p.x * TAB_HEIGHT), px(p.y * TAB_HEIGHT)),
                };
                if delta.y.abs() > delta.x.abs() {
                    let Some(pane) = app.tabs.panes.get(bar) else {
                        return;
                    };
                    let handle = &pane.scroll;
                    let x = (handle.offset().x + delta.y).clamp(-handle.max_offset().x, px(0.));
                    handle.set_offset(point(x, px(0.)));
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .children(
                self.tab_labels(
                    order
                        .iter()
                        .copied()
                        .filter(|&id| !self.tasks.temporary_view(id)),
                )
                .into_iter()
                .map(|label| self.note_tab(label, active, tab_width, p, cx)),
            );
        row()
            .id(("workspace-toolbar", bar))
            .role(Role::Toolbar)
            .aria_label("Workspace tabs")
            .relative()
            .child(pane.toolbar.measure())
            // The last menu and the first tab sit inside the sidebar hover
            // zones. Let the pointer reach them without opening an overlay.
            .when(!controls && self.chrome.edge().is_none(), |row| {
                row.on_mouse_move(|_, _, cx| cx.stop_propagation())
            })
            .when(bar == 0, |row| {
                row.track_focus(&state.focus)
                    .on_key_down(cx.listener(Self::toolbar_key))
                    .on_modifiers_changed(cx.listener(|app, e: &ModifiersChangedEvent, _, cx| {
                        if let Some(drag) = &mut app.tabs.drag
                            && drag.copy != e.modifiers.alt
                        {
                            drag.copy = e.modifiers.alt;
                            cx.notify();
                        }
                    }))
            })
            .flex_shrink_0()
            .w(px(width))
            .h(px(HEIGHT))
            .px(px(gap))
            .gap(px(gap))
            .font_family(metrics::FONT)
            .text_size(px(metrics::BODY))
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(if p.dark() { p.panel } else { p.hover }))
            .border_b_1()
            .border_color(rgb(p.line))
            .when(show_inspector && self.explorer.right, |row| {
                row.child(self.inspector_toggle(p, cx).size(px(button)))
            })
            .when(board, |row| {
                let tab = icon_button("board-tab", "Task Board", icons::BOARD, p)
                    .size(px(button))
                    .role(Role::Tab)
                    .aria_selected(self.tasks.board_visible())
                    .when(self.tasks.board_visible(), |el| {
                        self.keyboard_target(chrome::KeyTarget::Tabs, el.bg(rgb(p.panel)), p, cx)
                    })
                    .on_context_menu(cx.listener(|app, e: &MouseDownEvent, w, cx| {
                        app.show_board_tab_menu(e.position, w, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, _, w, cx| {
                            if !app.tasks.shown && app.can_change_tab(cx) {
                                app.toggle_tasks(w, cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .on_click(cx.listener(|app, e: &ClickEvent, w, cx| {
                        if e.is_keyboard() && !app.tasks.shown && app.can_change_tab(cx) {
                            app.toggle_tasks(w, cx);
                        }
                    }));
                row.child(self.middle_close(tab, CloseTarget::Board, button, cx))
            })
            .child(tabs)
            .child(
                icon_button("workspace-tabs-menu", "All tabs", icons::CHEVRON, p)
                    .size(px(button))
                    .menu_trigger(&pane.anchor, expanded)
                    .when(expanded, |el| el.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.tasks.shown || app.activate_column(active, w, cx) {
                            app.show_tabs_menu(None, w, cx);
                        }
                    })),
            )
            .when(show_inspector && !self.explorer.right, |row| {
                row.child(self.inspector_toggle(p, cx).size(px(button)))
            })
    }

    // Continue at the current speed while the pointer rests near an edge.
    // Dropping, leaving the edge or pressing Escape cancels the task.
    fn track_tab_drag(&mut self, pt: Point<Pixels>, copy: bool, cx: &mut Context<Self>) {
        let Some(drag) = &self.tabs.drag else { return };
        if drag.position.is_none() && !moved(drag.start, pt) {
            return;
        }
        let at = self.tabs.header_at(pt);
        let last = drag.position.and_then(|p| self.tabs.header_at(p));
        let drag = self.tabs.drag.as_mut().unwrap();
        drag.copy = copy;
        let old = drag.position.replace(pt);
        let Some(bar) = at else {
            drag.scrolling = None;
            cx.notify();
            return;
        };
        let scroll = &self.tabs.panes[bar].scroll;
        let step = edge_step(scroll, pt);
        if last != at || old.is_none_or(|last| edge_step(scroll, last) != step) {
            drag.scrolling = None;
            if step != px(0.) && scroll_by(scroll, step) {
                drag.scrolling = Some(cx.spawn(async move |app, cx| {
                    loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(16))
                            .await;
                        let active = app.update(cx, |app, cx| {
                            let Some(pos) = app.tabs.drag.as_ref().and_then(|d| d.position) else {
                                return false;
                            };
                            if app.tabs.header_at(pos) != Some(bar) {
                                return false;
                            }
                            let scroll = &app.tabs.panes[bar].scroll;
                            if edge_step(scroll, pos) != step || !scroll_by(scroll, step) {
                                return false;
                            }
                            cx.notify();
                            true
                        });
                        if !matches!(active, Ok(true)) {
                            break;
                        }
                    }
                }));
            }
        }
        cx.notify();
    }

    fn finish_tab_gesture(
        &mut self,
        pt: Point<Pixels>,
        copy: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.tabs.drag.take() else {
            return;
        };
        if self.can_change_tab(cx)
            && (drag.position.is_some() || moved(drag.start, pt))
            && let Some(intent) = self.tabs.drop_intent(drag.id, pt, self.tasks.shown, copy)
            && intent.blocked.is_none()
        {
            if copy {
                self.copy_view(drag.id, intent.target, w, cx);
            } else {
                self.place_tab(drag.id, intent.target, w, cx);
            }
        }
        self.end_tab_press(w, cx);
    }

    pub(in crate::standalone) fn tab_overlays(
        &self,
        mut body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        if let Some(preview) = self.pdf_parent_preview(p, w, cx) {
            body = body.child(preview);
        }
        if let Some(menu) = &self.tabs.menu {
            body = body.child(menu.render_with_palette(p, &self.tabs.focus, w, cx));
        }
        if self.tabs.resize.is_some() {
            body = body.child(self.resizing_columns(cx));
        }
        if let Some(drag) = &self.tabs.drag {
            let mut pane = div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, w, cx| {
                    if e.pressed_button != Some(MouseButton::Left) {
                        app.tabs.drag = None;
                        app.end_tab_press(w, cx);
                    } else {
                        app.track_tab_drag(e.position, e.modifiers.alt, cx);
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|app, e: &MouseUpEvent, w, cx| {
                        app.finish_tab_gesture(e.position, e.modifiers.alt, w, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|app, _, w, cx| {
                        app.tabs.drag = None;
                        app.end_tab_press(w, cx);
                    }),
                );
            if let Some(pt) = drag.position {
                let width = px(248.).min((w.viewport_size().width - px(8.)).max(px(1.)));
                let left = (pt.x + px(12.))
                    .min(w.viewport_size().width - width - px(4.))
                    .max(px(4.));
                let intent = self
                    .tabs
                    .drop_intent(drag.id, pt, self.tasks.shown, drag.copy);
                let mut hint = None;
                if let Some(intent) = intent {
                    let (marker, label) = self
                        .tabs
                        .placement_marker(drag.id, pt, intent, drag.copy, p);
                    pane = pane.child(marker);
                    hint = Some(intent.blocked.unwrap_or(label));
                }
                let blocked = intent.is_none_or(|it| it.blocked.is_some());
                let cursor = if blocked {
                    CursorStyle::OperationNotAllowed
                } else if drag.copy {
                    CursorStyle::DragCopy
                } else {
                    CursorStyle::ClosedHand
                };
                pane = pane.cursor(cursor).child(
                    row()
                        .absolute()
                        .left(left)
                        .top(
                            (pt.y + px(12.))
                                .min(w.viewport_size().height - px(64.))
                                .max(px(4.)),
                        )
                        .max_w(width)
                        .px(px(10.))
                        .py(px(6.))
                        .gap(px(7.))
                        .shadow_md()
                        .bg(rgb(p.panel))
                        .rounded(px(metrics::CONTROL_RADIUS))
                        .border_1()
                        .border_color(rgb(p.line))
                        .font_family(metrics::FONT)
                        .text_size(px(metrics::BODY))
                        .text_color(rgb(p.text))
                        .child(mask(self.tab_icon(drag.id), p.muted))
                        .child(
                            column()
                                .child(div().truncate().child(self.tab_title(drag.id)))
                                .when_some(hint, |col, label| {
                                    col.child(
                                        div()
                                            .text_size(px(metrics::DETAIL))
                                            .text_color(rgb(if blocked {
                                                p.error
                                            } else {
                                                p.muted
                                            }))
                                            .truncate()
                                            .child(label),
                                    )
                                }),
                        ),
                );
            }
            body = body.child(pane);
        }
        body
    }
}

fn moved(start: Point<Pixels>, end: Point<Pixels>) -> bool {
    (start.x - end.x).abs().max((start.y - end.y).abs()) >= px(4.)
}

impl MenuHost<Action> for AppView {
    fn active_menu(&mut self) -> Option<&mut ContextMenu<Action>> {
        self.tabs.menu.as_mut()
    }
    fn finish_menu(&mut self, action: Option<Action>, w: &mut Window, cx: &mut Context<Self>) {
        self.tabs.menu = None;
        let owner = self.tabs.menu_owner.take();
        self.return_to_editor(w, cx);
        if !self.can_change_tab(cx) {
            return;
        }
        match action {
            Some(Action::Note(target, action)) => self.run_note_action(target, action, w, cx),
            Some(Action::Export(id, document, path)) => {
                // A background target may be renamed, replaced or closed while
                // its menu is open. Never export the current tab as a fallback.
                if self.note_target(id).is_some()
                    && self.tab_file(id).id == document
                    && self.tab_file(id).path.as_ref() == Some(&path)
                    && self.activate_column(id, w, cx)
                {
                    self.export_note_pdf(w, cx);
                }
            }
            Some(Action::OpenPdf(id, source)) => {
                if self.note_target(id).is_some()
                    && self
                        .tab_file(id)
                        .pdf
                        .as_ref()
                        .is_some_and(|p| p.source == *source)
                {
                    match source.validate() {
                        Ok(()) => cx.open_with_system(&source.path),
                        Err(error) => Self::error("PDF changed", &error.to_string(), w, cx),
                    }
                }
            }
            Some(Action::Image(id, source, action)) => {
                self.image_action(id, *source, action, w, cx)
            }
            Some(Action::Pdf(id, stamp, action)) => self.run_pdf_command(id, stamp, action, w, cx),
            Some(Action::Select(id)) => self.select_tab(id, true, w, cx),
            Some(Action::Navigate(id, dir)) => {
                if self.tabs.position(id).is_some() && self.activate_column(id, w, cx) {
                    self.navigate(dir, w, cx);
                }
            }
            Some(Action::Inspector) => self.toggle_inspector(false, w, cx),
            Some(Action::Board) if !self.tasks.shown => self.toggle_tasks(w, cx),
            Some(Action::CloseBoard) if self.tabs.board => self.close_board(w, cx),
            Some(Action::Close(id)) => self.close_tab(id, w, cx),
            Some(Action::Reopen) => self.reopen_tab(w, cx),
            Some(Action::OpenInNewPane(id)) => self.open_in_new_pane(id, w, cx),
            Some(Action::Place(id, target)) => self.place_tab(id, target, w, cx),
            None if owner == Some(MenuTriggerOwner::KeyboardTabs(self.editor.entity_id())) => {
                self.focus_tabs(w, cx)
            }
            _ => {}
        }
    }
}
