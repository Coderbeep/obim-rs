//! Canvas controls use the workspace palette, focus owner and menu system.
use super::*;
use accesskit::{Role, Toggled};
use ui::{
    Button, column,
    context_menu::{ContextMenu, ContextMenuExt, MenuHost, MenuItem as Menu},
    icon_action, icon_button, icons, metrics, row, tip,
};

#[derive(Clone, Copy)]
pub(super) enum Action {
    Add(&'static str, Pt),
    Files(Pt),
    Edit,
    Open,
    Hand,
    Color(Option<&'static str>),
    Direction,
    Duplicate,
    Reorder(bool),
    Delete,
    Zoom(ZoomChange),
    Fit(bool),
    Key(&'static str),
    Help,
    Source,
    More,
}

impl MenuHost<Action> for Board {
    fn active_menu(&mut self) -> Option<&mut ContextMenu<Action>> {
        self.menu.as_mut()
    }
    fn finish_menu(&mut self, action: Option<Action>, w: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if let Some(action) = action {
            self.run(action, w, cx);
        }
        cx.notify();
    }
}

fn tools(id: &'static str, label: &'static str, p: Palette) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::Toolbar)
        .aria_label(label)
        .occlude()
        .gap(px(2.))
        .p(px(4.))
        .border_1()
        .border_color(rgb(p.line))
        .bg(rgb(p.panel))
        .rounded(px(11.))
        .shadow(vec![
            BoxShadow::new(
                px(0.),
                px(3.),
                black().opacity(if p.dark() { 0.3 } else { 0.09 }),
            )
            .blur_radius(px(12.))
            .spread_radius(px(-2.)),
        ])
}

fn divider(p: Palette) -> Div {
    div().w(px(1.)).h(px(17.)).mx(px(3.)).bg(rgb(p.line))
}

impl Board {
    pub(super) fn show_source(&mut self, source: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.finish_edit(w, cx);
        self.deselect();
        self.help = false;
        self.source = source;
        self.focus(w, cx);
        if !source && !self.scene.is_current(&self.snapshot(cx)) {
            self.initial_fit = true;
            self.sync(w, cx);
        }
        cx.notify();
    }

    fn run(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked {
            return;
        }
        self.finish_edit(w, cx);
        self.focus(w, cx);
        self.find = None;
        self.help = false;
        self.notice = None;
        match action {
            Action::Add(kind, at) => self.new_card(kind, at, w, cx),
            Action::Files(at) if self.writable(cx) => cx.emit(Request::Choose(at)),
            Action::Files(_) => {}
            Action::Edit => self.edit_selection(w, cx),
            Action::Open => self.activate(w, cx),
            Action::Hand => self.hand = !self.hand,
            Action::Color(color) => self.color(color, cx),
            Action::Direction => self.direction(cx),
            Action::Duplicate => self.duplicate_selection(cx),
            Action::Reorder(front) => self.reorder(front, cx),
            Action::Delete => self.delete(cx),
            Action::Zoom(change) => self.zoom(change),
            Action::Fit(selected) => self.fit(selected),
            Action::Key(key) => self.menu_key(key, w, cx),
            Action::Help => self.help = true,
            Action::Source => self.show_source(!self.source, w, cx),
            Action::More => self.show_menu(w.mouse_position(), self.camera.center, cx),
        }
        cx.notify();
    }

    pub(super) fn show_menu(&mut self, at: Point<Pixels>, world: Pt, cx: &mut Context<Self>) {
        let writable = self.writable(cx);
        let mut items = Vec::new();
        if let Some(Item::Node(i)) = self.primary() {
            if matches!(
                self.scene.nodes()[i].content,
                Content::File { .. } | Content::Link(_)
            ) {
                items.push(
                    Menu::action("Open", Action::Open)
                        .icon(icons::ARROW_UP_RIGHT)
                        .shortcut("↵"),
                );
            }
            if self.scene.nodes()[i].editable().is_some() {
                items.push(
                    Menu::action("Edit", Action::Edit)
                        .icon(icons::PENCIL)
                        .shortcut("E")
                        .disabled(!writable),
                );
            }
        }
        if self.edge.is_some() {
            items.push(
                Menu::action("Edit label", Action::Edit)
                    .icon(icons::PENCIL)
                    .disabled(!writable),
            );
            items.push(
                Menu::action("Change direction", Action::Direction)
                    .icon(icons::ARROW_RIGHT)
                    .disabled(!writable),
            );
        }
        if !self.selected.is_empty() || self.edge.is_some() {
            let mut colors = vec![Menu::action("Default", Action::Color(None))];
            colors.extend(
                paint::PRESETS
                    .into_iter()
                    .map(|(id, name, _)| Menu::action(name, Action::Color(Some(id)))),
            );
            items.push(Menu::submenu("Color", colors).disabled(!writable));
            items.push(Menu::action("Zoom to selection", Action::Fit(true)).shortcut("⇧2"));
            if !self.selected.is_empty() {
                items.push(
                    Menu::action("Duplicate", Action::Duplicate)
                        .shortcut("⌘D")
                        .icon(icons::COPY)
                        .disabled(!writable),
                );
                items.push(
                    Menu::submenu(
                        "Arrange",
                        vec![
                            Menu::action("Bring to front", Action::Reorder(true)),
                            Menu::action("Send to back", Action::Reorder(false)),
                        ],
                    )
                    .disabled(!writable),
                );
            }
            items.push(
                Menu::action("Remove from canvas", Action::Delete)
                    .icon(icons::TRASH)
                    .shortcut("⌫")
                    .disabled(!writable),
            );
            items.push(Menu::separator());
        }
        items.extend([
            Menu::action("Add text card", Action::Add("text", world))
                .icon(icons::TEXT)
                .shortcut("T")
                .disabled(!writable),
            Menu::action("Add files…", Action::Files(world))
                .icon(icons::FILE_PLUS)
                .disabled(!writable),
            Menu::action("Add web link", Action::Add("link", world))
                .icon(icons::LINK)
                .shortcut("L")
                .disabled(!writable),
            Menu::action("Create group", Action::Add("group", world))
                .icon(icons::CANVAS)
                .shortcut("G")
                .disabled(!writable),
            Menu::separator(),
            Menu::action("Zoom to fit", Action::Fit(false))
                .icon(icons::FULLSCREEN)
                .shortcut("⇧1"),
            Menu::action("Find on canvas", Action::Key("cmd-f"))
                .icon(icons::SEARCH)
                .shortcut("⌘F"),
            Menu::action("Edit JSON source", Action::Source).icon(icons::CODE),
            Menu::action("Canvas controls", Action::Help)
                .icon(icons::INFO)
                .shortcut("?"),
        ]);
        self.menu = Some(ContextMenu::new("Canvas", at, items));
        cx.notify();
    }

    fn context(&mut self, event: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.finish_edit(w, cx);
        self.focus(w, cx);
        self.find = None;
        self.cancel_gesture();
        let at = self.world(event.position);
        match self.hit(at) {
            Hit::Blank => self.clear_selection(),
            Hit::Wire(i) | Hit::Endpoint(i, _) => {
                self.clear_selection();
                self.edge = Some(i);
            }
            Hit::Card(i) | Hit::Corner(i, _) | Hit::Port(i, _) => {
                if !self.selected.contains(&i) {
                    self.clear_selection();
                    self.selected.insert(i);
                }
            }
        }
        self.show_menu(event.position, at, cx);
    }

    fn action(
        &self,
        label: &'static str,
        icon: &'static [u8],
        action: Action,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        icon_action(
            label,
            label,
            icon,
            enabled,
            self.palette,
            cx.listener(move |board, _, w, cx| board.run(action, w, cx)),
        )
    }

    fn bottom(&self, width: f64, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let at = self.camera.center;
        let writable = self.writable(cx);
        let edit = |label, icon, action| self.action(label, icon, action, writable, cx);
        let mut controls = tools("canvas-tools", "Canvas tools", p);
        if width > 245. {
            controls = controls
                .child(
                    self.action("Pan  H", icons::HAND, Action::Hand, true, cx)
                        .aria_toggled(Toggled::from(self.hand))
                        .when(self.hand, |el| el.bg(rgb(p.selected))),
                )
                .child(divider(p));
        }
        if width > 98. {
            controls = controls.child(edit(
                "Add text card  T",
                icons::TEXT,
                Action::Add("text", at),
            ));
        }
        if width > 130. {
            controls = controls.child(edit(
                "Add files. Files outside the workspace are copied.",
                icons::FILE_PLUS,
                Action::Files(at),
            ));
        }
        if width > 194. {
            controls = controls
                .child(edit(
                    "Add web link  L",
                    icons::LINK,
                    Action::Add("link", at),
                ))
                .child(edit(
                    "Create group  G",
                    icons::CANVAS,
                    Action::Add("group", at),
                ));
        }
        if width > 343. {
            let session = &self.owner.read(cx).input.session;
            controls = controls
                .child(divider(p))
                .child(self.action(
                    "Undo  ⌘Z",
                    icons::UNDO,
                    Action::Key("cmd-z"),
                    session.can_undo(),
                    cx,
                ))
                .child(self.action(
                    "Redo  ⇧⌘Z",
                    icons::REDO,
                    Action::Key("cmd-shift-z"),
                    session.can_redo(),
                    cx,
                ));
        }
        controls = controls.child(self.action(
            "More canvas actions",
            icons::ELLIPSIS,
            Action::More,
            true,
            cx,
        ));
        row()
            .absolute()
            .bottom(px(16.))
            .left_0()
            .w_full()
            .justify_center()
            .child(controls)
    }

    fn zoom_bar(&self, width: f64, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let mut controls = tools("canvas-zoom", "Zoom", p)
            .absolute()
            .top(px(12.))
            .right(px(12.));
        if width > 200. {
            let percent = self.camera.zoom * 100.;
            controls =
                controls
                    .child(self.action(
                        "Zoom out",
                        icons::MINUS,
                        Action::Zoom(ZoomChange::Out),
                        true,
                        cx,
                    ))
                    .child(
                        Button::Ghost
                            .control("canvas-percent", "Reset zoom", p)
                            .tooltip(tip("Reset zoom  ⌘0", p))
                            .px_0()
                            .w(px(48.))
                            .text_size(px(12.))
                            .child(if percent < 1. {
                                format!("{percent:.1}%")
                            } else {
                                format!("{percent:.0}%")
                            })
                            .on_click(cx.listener(|b, _, w, cx| {
                                b.run(Action::Zoom(ZoomChange::Reset), w, cx)
                            })),
                    )
                    .child(self.action(
                        "Zoom in",
                        icons::PLUS,
                        Action::Zoom(ZoomChange::In),
                        true,
                        cx,
                    ))
                    .child(divider(p));
        }
        controls.child(self.action(
            "Zoom to fit  ⇧1",
            icons::FULLSCREEN,
            Action::Fit(false),
            true,
            cx,
        ))
    }

    fn find_bar(&self, search: &find::Find, width: f64, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let count = search.matches.len();
        let counter = if count == 0 {
            "0".to_owned()
        } else {
            format!("{} / {}", search.index + 1, count)
        };
        let mut bar = tools("canvas-find", "Find on canvas", p)
            .absolute()
            .left(px(12.))
            .top(px(if width < 565. { 57. } else { 12. }))
            .w(px((width as f32 - 24.).clamp(115., 340.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .child(search.field.clone()),
            )
            .child(
                div()
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(rgb(p.label))
                    .child(counter),
            );
        if width > 260. {
            for (id, label, icon, step) in [
                ("find-prev", "Previous match", icons::ARROW_LEFT, -1),
                ("find-next", "Next match", icons::ARROW_RIGHT, 1),
            ] {
                bar = bar.child(icon_action(
                    id,
                    label,
                    icon,
                    count > 0,
                    p,
                    cx.listener(move |b, _, w, cx| {
                        b.reveal_match(step, cx);
                        if let Some(f) = &b.find {
                            w.focus(&f.field.focus_handle(cx), cx);
                        }
                    }),
                ));
            }
        }
        bar.child(
            icon_button("find-close", "Close find", icons::CLOSE, p).on_click(cx.listener(
                |b, _, w, cx| {
                    b.find = None;
                    b.focus(w, cx);
                    cx.notify();
                },
            )),
        )
    }

    fn selection_bar(&self, width: f64, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let writable = self.writable(cx);
        let edit = |label, icon, action| self.action(label, icon, action, writable, cx);
        let mut controls = tools("canvas-selection", "Selection", p)
            .absolute()
            .top(px(if width < 530. { 57. } else { 12. }))
            .left(px(12.));
        if let Some(item) = self.primary() {
            let open = matches!(item,Item::Node(i) if matches!(self.scene.nodes()[i].content,Content::File{..} | Content::Link(_)));
            if open {
                controls = controls.child(self.action(
                    "Open",
                    icons::ARROW_UP_RIGHT,
                    Action::Open,
                    true,
                    cx,
                ));
            }
            if !matches!(item,Item::Node(i) if self.scene.nodes()[i].editable().is_none()) {
                controls = controls.child(edit("Edit  E", icons::PENCIL, Action::Edit));
            }
        } else {
            controls = controls.child(edit(
                "Group selection  G",
                icons::CANVAS,
                Action::Add("group", self.camera.center),
            ));
        }
        if self.edge.is_some() {
            controls = controls.child(edit(
                "Change direction",
                icons::ARROW_RIGHT,
                Action::Direction,
            ));
        } else if width > 180. {
            controls = controls.child(edit("Duplicate  ⌘D", icons::COPY, Action::Duplicate));
        }
        if width > 348. && writable {
            controls = controls.child(divider(p));
            for (id, name, color) in
                std::iter::once(("", "Default color", p.ring)).chain(paint::PRESETS)
            {
                let value = (!id.is_empty()).then_some(id);
                controls = controls.child(
                    Button::Ghost
                        .control(name, name, p)
                        .tooltip(tip(name, p))
                        .px_0()
                        .w(px(20.))
                        .child(
                            div()
                                .size(px(14.))
                                .rounded_full()
                                .bg(rgb(color))
                                .when(id.is_empty(), |el| {
                                    el.bg(rgb(p.page)).border_1().border_color(rgb(p.ring))
                                }),
                        )
                        .on_click(
                            cx.listener(move |b, _, w, cx| b.run(Action::Color(value), w, cx)),
                        ),
                );
            }
            controls = controls.child(divider(p));
        }
        controls.child(edit("Remove from canvas", icons::TRASH, Action::Delete))
    }

    fn edit_view(&self, edit: &Editing, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let pos = match edit.item {
            Item::Node(i) => self.scene.nodes()[i].rect.center(),
            Item::Edge(i) => self.curve(i).map_or(self.camera.center, |c| c.at(0.5)),
        };
        let pos = self.camera.screen(pos);
        let multiline = edit.property == Field::Text;
        let size = self.camera.size;
        let width = (size.x - 24.).clamp(48., if multiline { 420. } else { 340. });
        let height = (size.y - 24.).clamp(48., if multiline { 248. } else { 90. });
        let start = |at: f64, extent: f64, limit: f64| {
            px((at - extent / 2.).min(limit - extent - 12.).max(4.) as f32)
        };
        let title = match edit.property {
            Field::Url => "Web link",
            Field::Text => "Text card",
            Field::Label => "Label",
        };
        column()
            .id("canvas-edit")
            .role(Role::Group)
            .aria_label(title)
            .occlude()
            .absolute()
            .left(start(pos.x, width, size.x))
            .top(start(pos.y, height, size.y))
            .w(px(width as f32))
            .h(px(height as f32))
            .bg(rgb(p.page))
            .border_1()
            .border_color(rgb(p.accent))
            .rounded(px(10.))
            .overflow_hidden()
            .shadow_md()
            .child(
                row()
                    .w_full()
                    .h(px(36.))
                    .px(px(10.))
                    .flex_shrink_0()
                    .justify_between()
                    .bg(rgb(p.panel))
                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                    .child(
                        Button::Ghost
                            .text("canvas-done", "Done", p)
                            .text_color(rgb(p.accent))
                            .tooltip(tip("Done  ⌘↵", p))
                            .on_click(cx.listener(|b, _, w, cx| b.finish_edit(w, cx))),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .when(!multiline, |el| el.p(px(9.)))
                    .child(edit.field.clone()),
            )
    }

    fn help_panel(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let mut help = column()
            .id("canvas-help")
            .role(Role::Group)
            .aria_label("Canvas controls")
            .occlude()
            .absolute()
            .bottom(px(64.))
            .w(px(328.))
            .max_w_full()
            .p(px(14.))
            .gap(px(9.))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.panel))
            .shadow_md()
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Canvas controls"),
                    )
                    .child(
                        icon_button("canvas-help-close", "Close", icons::CLOSE, p).on_click(
                            cx.listener(|b, _, _, cx| {
                                b.help = false;
                                cx.notify();
                            }),
                        ),
                    ),
            );
        for (label, hint) in [
            ("Pan", "Drag background or scroll"),
            ("Zoom", "Pinch or ⌘ scroll"),
            ("Create text", "Double-click background"),
            ("Select several", "Shift-click or Shift-drag"),
            ("Connect", "Drag a side dot to a card"),
            ("Reconnect", "Select line, then drag an end"),
            ("Resize", "Drag a corner. Hold ⇧ to keep proportions."),
            ("Edit or open", "Double-click or Return"),
            ("Duplicate", "⌥ drag or ⌘D"),
            ("Fit all / selection", "⇧1 / ⇧2"),
        ] {
            help = help.child(
                row()
                    .justify_between()
                    .child(label)
                    .child(div().text_color(rgb(p.label)).child(hint)),
            );
        }
        help
    }
}

impl Render for Board {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let focus = self.owner.focus_handle(cx);
        let mut page = column()
            .id(("canvas", self.owner.entity_id().as_u64()))
            .relative()
            .font_family(metrics::FONT)
            .text_size(px(metrics::BODY))
            .text_color(rgb(p.text))
            .size_full()
            .overflow_hidden()
            .bg(rgb(if p.dark() { 0x17191c } else { 0xf9fafb }));
        if self.source {
            return page
                .child(
                    row()
                        .w_full()
                        .h(px(38.))
                        .px(px(12.))
                        .bg(rgb(p.panel))
                        .justify_between()
                        .child("JSON Canvas")
                        .child(
                            Button::Ghost
                                .text("canvas-show", "Show canvas", p)
                                .on_click(cx.listener(|b, _, w, cx| b.show_source(false, w, cx))),
                        ),
                )
                .child(div().min_h_0().flex_1().w_full().child(self.owner.clone()));
        }
        page=page.track_focus(&focus).role(Role::Canvas).aria_label(format!("Canvas, {} cards, {} connections", self.scene.nodes().len(),self.scene.edges().len()))
            .aria_description("Tab selects a card. Return opens it. Drag the background to pan. Press ? for controls.")
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(|b,e:&KeyUpEvent,_,cx|{
                if matches!(e.keystroke.key.as_str(),"space"|" ") {b.space=false;cx.notify();}
            }));
        if !self.ready() {
            return page
                .items_center()
                .justify_center()
                .gap(px(12.))
                .p(px(18.))
                .when_some(self.load_error.clone(), |el, reason| {
                    el.child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Couldn’t display this canvas"),
                    )
                    .child(div().text_color(rgb(p.label)).child(reason))
                    .child(
                        Button::Outline
                            .text("canvas-inspect", "Edit JSON source", p)
                            .on_click(cx.listener(|b, _, w, cx| b.show_source(true, w, cx))),
                    )
                })
                .when(self.load_error.is_none(), |el| el.child("Opening canvas…"));
        }
        let board = cx.entity();
        let paint = board.clone();
        let layer = gpui::canvas(
            move |area, w, cx| board.update(cx, |b, cx| b.frame(area, w, cx)),
            move |_, frame, w, cx| paint.update(cx, |b, cx| b.paint(frame, w, cx)),
        )
        .absolute()
        .inset_0();
        let cursor = match (&self.gesture, self.hover) {
            (Some(Gesture::Pan { .. } | Gesture::Move { .. }), _) => CursorStyle::ClosedHand,
            (Some(Gesture::Connect { .. } | Gesture::Box { .. }), _) => CursorStyle::Crosshair,
            _ if self.space || self.hand => CursorStyle::OpenHand,
            (_, Hit::Corner(_, h)) if h.x == h.y => CursorStyle::ResizeUpLeftDownRight,
            (_, Hit::Corner(..)) => CursorStyle::ResizeUpRightDownLeft,
            (_, Hit::Card(_)) => CursorStyle::OpenHand,
            (_, Hit::Port(..) | Hit::Endpoint(..)) => CursorStyle::Crosshair,
            (_, Hit::Wire(_)) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        };
        let mut surface = div()
            .absolute()
            .inset_0()
            .cursor(cursor)
            .child(layer)
            .on_context_menu(cx.listener(Self::context))
            .on_mouse_move(cx.listener(Self::motion))
            .on_scroll(cx.listener(Self::scroll))
            .on_pinch(cx.listener(Self::pinch));
        page = page
            .on_drag_move(
                cx.listener(|b, event: &DragMoveEvent<ExternalPaths>, w, cx| {
                    PlainTextEditor::track_file_drag(event, w, cx);
                    let at = (b.writable(cx)
                        && b.bounds.contains(&event.event.position)
                        && (1..=PlainTextEditor::MAX_FILE_DROP).contains(&event.drag(cx).0.len()))
                    .then_some(event.event.position);
                    b.preview_drop(at, cx);
                }),
            )
            .on_file_drop_exit(cx.listener(|b, _, _, cx| b.preview_drop(None, cx)))
            .on_drop(cx.listener(|b, paths: &ExternalPaths, w, cx| {
                b.preview_drop(None, cx);
                if b.writable(cx) {
                    b.finish_edit(w, cx);
                    b.focus(w, cx);
                    let at = b.world(w.mouse_position());
                    cx.emit(Request::Import(
                        paths.0.iter().cloned().map(host::Import::Path).collect(),
                        at,
                    ));
                    cx.stop_propagation();
                }
            }));
        for button in [MouseButton::Left, MouseButton::Middle] {
            surface = surface
                .on_mouse_down(button, cx.listener(Self::down))
                .on_mouse_up(button, cx.listener(Self::release))
                .on_mouse_up_out(button, cx.listener(Self::release));
        }
        let width = self.camera.size.x;
        if self.scene.nodes().is_empty()
            && self.camera.size.y > 230.
            && self.editing.is_none()
            && self.drop_at.is_none()
        {
            surface = surface.child(
                column()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .child(ui::mask(icons::CANVAS, p.ring).size(px(30.)))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(16.))
                            .child("Double-click to add a card"),
                    )
                    .when(width > 305., |el| {
                        el.child(
                            div()
                                .text_color(rgb(p.label))
                                .child("Drop notes, images or drawings here"),
                        )
                    })
                    .when(width > 345., |el| {
                        el.child(
                            div()
                                .text_color(rgb(p.muted))
                                .text_size(px(12.))
                                .child("Drag to pan. Pinch or ⌘ scroll to zoom."),
                        )
                    }),
            );
        }
        page = page
            .child(surface)
            .child(self.zoom_bar(width, cx))
            .child(self.bottom(width, cx));
        if let Some(edit) = &self.editing {
            page = page.child(self.edit_view(edit, cx));
        } else if let Some(search) = &self.find {
            page = page.child(self.find_bar(search, width, cx));
        } else if (!self.selected.is_empty() || self.edge.is_some()) && width > 110. {
            page = page.child(self.selection_bar(width, cx));
        }
        if self.help {
            page = page.child(
                row()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .justify_center()
                    .child(self.help_panel(cx)),
            );
        }
        if let Some(message) = &self.notice {
            page = page.child(
                div()
                    .absolute()
                    .bottom(px(66.))
                    .left(px(14.))
                    .p(px(8.))
                    .rounded(px(7.))
                    .bg(rgb(p.panel))
                    .text_color(rgb(p.error))
                    .child(message.clone()),
            );
        }
        if let Some(menu) = &self.menu {
            page = page.child(menu.render_with_palette(p, &focus, w, cx));
        }
        page
    }
}
