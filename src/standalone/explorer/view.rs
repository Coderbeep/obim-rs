mod actions;
pub(super) use actions::{ControlFocus, FileControl};
mod drag;
pub(super) use drag::DragState;
mod menu;
mod panels;
mod picker;
mod workspace;
use super::super::{chrome::KeyTarget, menus, tabs};
use super::sections::HEADING;
use super::*;
use accesskit::Role;
pub(super) use menu::FileMenu;
use obim_native_editor::ui::context_menu::ContextMenuExt;

pub(super) const ROW: f32 = 24.;
pub(super) const RAIL: f32 = 40.;
use crate::standalone::chrome::{WORKSPACE_INSET as FRAME, bottom_inset};
const INSET: f32 = 10.;
const MIN_WIDTH: f32 = 220.;
const MAX_WIDTH: f32 = 520.;
const PAGE_MIN: f32 = 330.;

use obim_native_editor::ui::*;

fn glyph(kind: Kind, expanded: bool, p: Palette) -> impl IntoElement {
    let image = match kind {
        Kind::Folder => icons::tree_disclosure(expanded, p.muted, px(metrics::ICON)),
        Kind::Note => mask(icons::TREE_NOTE, p.muted),
        Kind::Canvas => mask(icons::CANVAS, p.accent),
        Kind::Image => mask(icons::FILE_IMAGE, p.accent),
        Kind::Archive => mask(icons::TREE_ARCHIVE, p.archive),
        Kind::Pdf | Kind::PdfNotes => return icons::pdf_icon(px(metrics::ICON)),
        Kind::Other => mask(icons::FILE, p.muted),
    };
    div().flex_shrink_0().size(px(metrics::ICON)).child(image)
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Files,
    Bookmarks,
    Recent,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Bookmarks => "Bookmarks",
            Self::Recent => "Recent",
        }
    }
}

impl Explorer {
    pub(super) fn visible(&self, w: &Window) -> bool {
        self.shown
            && (zoom::base(w.viewport_size().width) >= RAIL + PAGE_MIN + MIN_WIDTH
                || self.creation.as_ref().is_some_and(|e| e.header.is_none())
                || self.focus.is_focused(w))
    }

    fn warning(&self) -> Option<&str> {
        self.creation
            .as_ref()
            .filter(|edit| edit.header.is_none())
            .and_then(|edit| edit.error.as_deref())
            .or(self.refresh_error.as_deref())
            .or(self.bookmark_error.as_deref())
            .or(self.storage_error.as_deref())
            .or(self.workspace_error.as_deref())
            .or(self.workspace_warning.as_deref())
            .or(self.roots_error.as_deref())
            .or(self.layout_error.as_deref())
    }
}
// Both sidebars share one content-width budget. With limited space an
// explicitly opened inspector floats over the document. Temporary constraints
// never change either saved width.
#[derive(Clone, Copy, Debug)]
struct Panes {
    files: f32,
    files_max: f32,
    content: f32,
    // Side panels supply their own outside gutters when docked.
    files_gap: f32,
    inspector_gap: f32,
    compact: bool,
    inspector: f32,
    overlay: bool,
}

impl Panes {
    fn new(total: f32, files: Option<f32>, inspector: Option<f32>) -> Self {
        let available = (total - RAIL).max(0.);
        let compact = available < PAGE_MIN + MIN_WIDTH;
        let dock_files = files.is_some() && !compact;
        let min_docked = PAGE_MIN + MIN_WIDTH + if dock_files { MIN_WIDTH } else { 0. };
        let overlay = inspector.is_some() && available < min_docked;
        let reserve = if inspector.is_some() && !overlay {
            MIN_WIDTH
        } else {
            0.
        };
        let files_max = (available - PAGE_MIN - reserve).clamp(MIN_WIDTH, MAX_WIDTH);
        let files = if dock_files {
            files.unwrap_or_default().min(files_max)
        } else {
            0.
        };
        let page = available - files;
        let inspector = inspector.unwrap_or_default().min(if overlay {
            available
        } else {
            (page - PAGE_MIN).max(0.)
        });
        let content = if overlay { page } else { page - inspector };
        let empty_edges = u8::from(files == 0.) + u8::from(overlay || inspector == 0.);
        let floor = if compact { MIN_WIDTH } else { PAGE_MIN };
        let gap = ((content - floor) / f32::from(empty_edges.max(1))).clamp(0., FRAME);
        let files_gap = if files == 0. { gap } else { 0. };
        let inspector_gap = if overlay || inspector == 0. { gap } else { 0. };
        Self {
            files,
            files_max,
            content: content - files_gap - inspector_gap,
            files_gap,
            inspector_gap,
            compact,
            inspector,
            overlay,
        }
    }
}

impl AppView {
    pub(in crate::standalone) fn focus_files_width(&self, w: &Window) -> f32 {
        (self.explorer.width + RAIL).min(zoom::base(w.viewport_size().width) - 8.)
    }

    fn panes(&self, w: &Window) -> Panes {
        if self.chrome.focused() {
            let width = zoom::base(w.viewport_size().width);
            return Panes {
                files: 0.,
                files_max: MAX_WIDTH,
                content: width,
                files_gap: 0.,
                inspector_gap: 0.,
                compact: false,
                inspector: self.inspector.width().unwrap_or_default().min(width - 8.),
                overlay: true,
            };
        }
        Panes::new(
            zoom::base(w.viewport_size().width),
            self.explorer.shown.then_some(self.explorer.width),
            self.inspector.width(),
        )
    }

    pub(in crate::standalone) fn inspector_overlays_note(&self, w: &Window) -> bool {
        self.panes(w).overlay
    }

    pub(in crate::standalone) fn separators(&self, w: &Window) -> Vec<KeyTarget> {
        let layout = self.panes(w);
        let mut targets = Vec::new();
        let files = layout.files > 0.;
        let inspector = layout.inspector > 0. && !self.chrome.focused();
        if self.explorer.right && inspector {
            targets.push(KeyTarget::Inspector);
        }
        if !self.explorer.right && files {
            targets.push(KeyTarget::Files);
        }
        let count = self
            .tabs
            .columns(layout.content, self.tasks.shown || self.chrome.single())
            .len();
        targets.extend((1..count).map(|i| KeyTarget::Pair(i - 1)));
        if self.explorer.right && files {
            targets.push(KeyTarget::Files);
        }
        if !self.explorer.right && inspector {
            targets.push(KeyTarget::Inspector);
        }
        targets
    }

    pub(in crate::standalone) fn resize_control(
        &mut self,
        control: KeyTarget,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = self.panes(w);
        match control {
            KeyTarget::Files if layout.files > 0. => {
                self.explorer.width = crate::standalone::chrome::resized(
                    layout.files,
                    MIN_WIDTH,
                    layout.files_max,
                    300.,
                    self.explorer.right,
                    key,
                );
                self.explorer.remember_layout();
            }
            KeyTarget::Inspector if layout.inspector > 0. && !self.chrome.focused() => {
                self.resize_inspector_key(layout.inspector, key, cx);
            }
            KeyTarget::Pair(i) if !self.chrome.single() && !self.tasks.shown => {
                let widths = self.tabs.columns(layout.content, false);
                self.tabs.resize_pair_key(widths, i, key);
            }
            _ => return,
        }
        cx.notify();
    }

    fn distance_to_files_edge(&self, x: Pixels, w: &Window) -> f32 {
        if self.explorer.right {
            zoom::base(w.viewport_size().width - x)
        } else {
            zoom::base(x)
        }
    }

    fn indent(&self, depth: usize, w: &Window) -> f32 {
        let layout = self.panes(w);
        let width = if self.chrome.focused() {
            self.focus_files_width(w) - RAIL
        } else if layout.compact {
            zoom::base(w.viewport_size().width) - RAIL
        } else {
            layout.files
        };
        (20.5 * depth as f32).min((width - 172.).max(40.))
    }

    fn toolbar(&self, p: Palette, cx: &Context<Self>) -> Div {
        let panel = &self.explorer;
        let path = panel
            .opening
            .as_deref()
            .or_else(|| panel.root())
            .or_else(|| panel.failed.as_ref().map(|(path, _)| path.as_path()));
        let title = path
            .map(|path| {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_else(|| "Explorer".to_owned());
        let hint = path
            .map(|path| format!("{}\nSwitch workspace…  ⌥⌘O", path.display()))
            .unwrap_or_else(|| "Open Folder…  ⇧⌘O".to_owned());
        let desc = panel.tree.descending;
        let sort_by = if panel.tree.by_type {
            "Type, then name"
        } else {
            "Name"
        };
        let direction = if desc { "Z to A" } else { "A to Z" };
        div()
            .flex()
            .items_center()
            .h(px(40.))
            .mb(px(8.))
            .flex_shrink_0()
            .pr(px(2.))
            .text_size(px(metrics::DIALOG_TEXT))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                Button::Ghost
                    .control("choose-folder", format!("{title}, Switch workspace"), p)
                    .when(panel.at_control(FileControl::Workspace), |el| {
                        actions::ring(el, p)
                    })
                    .tooltip(tip(hint, p))
                    .flex_shrink(1.)
                    .justify_start()
                    .px(px(6.))
                    .gap(px(6.))
                    .on_click(cx.listener(|app, _, w, cx| app.workspace_menu(w, cx)))
                    .child(div().min_w_0().truncate().child(title))
                    .child(mask(icons::CHEVRON, p.muted).size(px(12.))),
            )
            .child(div().flex_1())
            .when(panel.folder.is_some(), |bar| {
                bar.child(
                    icon_button(
                        "search-files",
                        self.chrome.bindings.hint("Search Files", &menus::QuickOpen),
                        icons::SEARCH,
                        p,
                    )
                    .when(panel.at_control(FileControl::Search), |el| {
                        actions::ring(el, p)
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.quick_open(w, cx))),
                )
            })
            .when(panel.folder.is_some(), |bar| {
                bar.child(
                    icon_button(
                        "sort-files",
                        format!("Sort files, {sort_by}, {direction}"),
                        if desc {
                            icons::SORT_UP
                        } else {
                            icons::SORT_DOWN
                        },
                        p,
                    )
                    .when(panel.at_control(FileControl::Sort), |el| {
                        actions::ring(el, p)
                    })
                    .on_click(cx.listener(|app, event: &ClickEvent, w, cx| {
                        app.sort_menu(event.position(), w, cx);
                    })),
                )
            })
    }

    fn heading(&self, section: Section, p: Palette, cx: &Context<Self>) -> Div {
        let panel = &self.explorer;
        let open = match section {
            Section::Files => panel.sections.files,
            Section::Bookmarks => panel.sections.bookmarks,
            Section::Recent => panel.sections.recent,
        };
        let name = section.name();
        let mut heading = div()
            .flex()
            .items_center()
            .h(px(HEADING))
            .flex_shrink_0()
            .pr(px(2.))
            .text_color(rgb(p.muted))
            .text_size(px(metrics::DIALOG_TEXT))
            .font_weight(FontWeight::MEDIUM)
            .child(
                Button::Ghost
                    .control(name, format!("{name} section"), p)
                    .group(name)
                    .when(
                        section == Section::Files && panel.at_control(FileControl::Files),
                        |el| actions::ring(el, p),
                    )
                    .aria_expanded(open)
                    .px(px(6.))
                    .justify_between()
                    .flex_1()
                    .h_full()
                    .gap(px(6.))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        let panel = &mut app.explorer;
                        match section {
                            Section::Files => {
                                panel.toggle_files_section(w, cx);
                            }
                            Section::Bookmarks => {
                                panel.sections.bookmarks = !panel.sections.bookmarks
                            }
                            Section::Recent => panel.sections.recent = !panel.sections.recent,
                        }
                        panel.remember_session();
                        cx.notify();
                    }))
                    .child(name)
                    .child(
                        div()
                            .invisible()
                            .group_hover(name, |el| el.visible())
                            .child(icons::Direction::disclosure(open).chevron(p.muted, px(10.))),
                    ),
            );
        if section == Section::Files {
            heading = heading
                .when(panel.drop_highlight(Path::new("")), |el| {
                    el.rounded(px(metrics::CONTROL_RADIUS))
                        .bg(rgb(p.hover))
                        .text_color(rgb(p.text))
                })
                .on_drop(cx.listener(|app, drag: &drag::FilesDrag, w, cx| {
                    app.drop_files(drag, true, w, cx)
                }))
                .on_drag_move(cx.listener(Self::external_drag))
                .on_drop(cx.listener(|app, files: &ExternalPaths, w, cx| {
                    app.drop_external(files, true, w, cx)
                }))
                .when(panel.manual_refresh, |h| {
                    h.child(div().text_size(px(metrics::CAPTION)).child("Refreshing…"))
                })
                .child(self.create_actions(p, cx));
        } else if section == Section::Bookmarks
            && let Some(path) = panel.current.clone()
        {
            let pinned = panel.bookmarks.contains(&path);
            heading = heading.child(
                icon_button(
                    "pin-note",
                    if pinned {
                        "Remove current bookmark"
                    } else {
                        "Bookmark current note"
                    },
                    if pinned { icons::MINUS } else { icons::PLUS },
                    p,
                )
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.toggle_bookmark(path.clone(), w, cx);
                    cx.notify();
                })),
            );
        }
        heading
    }

    fn entry(
        &self,
        item: &Item,
        depth: usize,
        section: Section,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let panel = &self.explorer;
        let path = item.path.clone();
        let kind = item.kind;
        let in_files = section == Section::Files;
        let focused =
            in_files && panel.tree.focus.as_ref() == Some(&path) && panel.tree_has_focus(w);
        let selected = in_files && panel.tree.selected.contains(&path);
        let resource = item.physical();
        let current = panel.current.as_ref() == Some(&resource);
        let expanded = panel.tree.expanded.contains(path.as_ref());
        let disabled = !(kind.branch() || kind.opens());
        let target = item.clone();
        let task = kind == Kind::Note && self.is_task(&path, cx);
        let inode = item.inode;
        let pending = panel.pending.as_ref() == Some(&resource);
        let label = item.label();
        let mut hint = path.display().to_string();
        if disabled {
            hint.push_str("\nOnly Markdown notes and PDFs can be opened here.");
        }
        if kind == Kind::PdfNotes {
            hint = format!(
                "{}\nOpen PDF. Use Notes or Space to show companion notes.",
                resource.display()
            );
        }
        let row = div()
            .id(path.clone())
            .role(if in_files {
                Role::TreeItem
            } else {
                Role::Button
            })
            .aria_label(SharedString::from(label.clone()))
            .aria_description(hint.clone())
            .when(in_files, |el| {
                el.aria_level(depth + 1).aria_selected(selected)
            })
            .when(!in_files, |el| el.aria_selected(current))
            .when(kind.branch(), |el| el.aria_expanded(expanded))
            .when(focused, |el| el.aria_active_descendant())
            .tooltip(tip(hint, p))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .h(px(ROW))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .pl(px(9. + self.indent(depth, w)))
            .pr(px(7.))
            .overflow_hidden()
            .when(focused || selected || current, |el| el.bg(rgb(p.selected)))
            .when(!selected && !current, |el| {
                el.hover(move |el| el.bg(rgb(p.hover)))
            })
            .when(focused && panel.keyboard, |el| el.border_color(rgb(p.ring)))
            .when(in_files && panel.drop_highlight(&path), |el| {
                el.border_color(rgb(p.ring)).bg(rgb(p.hover))
            })
            .when(in_files && panel.moving_rows() && selected, |el| {
                el.opacity(0.6)
            })
            .when(!self.busy, |el| self.draggable(el, item, in_files, p, cx))
            .when(kind.opens(), |el| {
                let path = resource.clone();
                el.on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |app, _, w, cx| {
                        app.open_another_tab(path.clone(), in_files, inode, w, cx);
                        cx.stop_propagation();
                    }),
                )
            })
            .when(!disabled, |el| el.cursor_pointer())
            .when(disabled, |el| el.text_color(rgb(p.muted)))
            .on_context_menu(cx.listener(move |app, event: &MouseDownEvent, w, cx| {
                app.show_context(target.clone(), in_files, event.position, w, cx);
            }))
            .on_click(cx.listener({
                let path = path.clone();
                move |app, event: &ClickEvent, w, cx| {
                    if !in_files && disabled {
                        return;
                    }
                    let m = event.modifiers();
                    if kind.opens() && (!in_files || !(m.shift || m.platform)) {
                        if m.alt {
                            app.open_another_tab(resource.clone(), in_files, inode, w, cx);
                        } else {
                            app.request_chosen_note(resource.clone(), in_files, inode, None, w, cx);
                        }
                        return;
                    }
                    let panel = &mut app.explorer;
                    panel.keyboard = false;
                    panel.reveal = None;
                    w.focus(&panel.focus, cx);
                    panel.tree.select(path.clone(), m.shift, m.platform);
                    if kind.branch() && !m.shift && !m.platform {
                        panel.tree.toggle(&path);
                        panel.remember_session();
                        app.project(cx);
                    }
                    cx.notify();
                }
            }))
            .child(if task {
                mask(icons::TASK, p.muted).into_any_element()
            } else {
                glyph(kind, expanded, p).into_any_element()
            })
            .child(div().flex_1().min_w_0().truncate().child(label))
            .when(pending, |el| {
                el.child(div().text_color(rgb(p.muted)).child("…"))
            })
            .when(kind == Kind::PdfNotes, |el| {
                el.child(
                    Button::Outline
                        .control(
                            "pdf-companions",
                            if expanded {
                                "Hide companion notes"
                            } else {
                                "Show companion notes"
                            },
                            p,
                        )
                        .aria_expanded(expanded)
                        .px_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            let panel = &mut app.explorer;
                            panel.keyboard = false;
                            panel.reveal = None;
                            w.focus(&panel.focus, cx);
                            panel.tree.select(path.clone(), false, false);
                            panel.tree.toggle(&path);
                            panel.remember_session();
                            app.project(cx);
                            cx.notify();
                        }))
                        .w(px(41.))
                        .h(px(18.))
                        .rounded(px(4.))
                        .text_size(px(10.))
                        .line_height(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(if expanded { p.text } else { p.muted }))
                        .bg(rgb(p.hover))
                        .child("Notes"),
                )
            });
        div().flex().w_full().h(px(ROW)).px(px(5.)).child(row)
    }

    fn file_row(&self, index: usize, p: Palette, w: &Window, cx: &Context<Self>) -> AnyElement {
        match &self.explorer.tree.rows[index] {
            Row::Name(depth) => self.name_row(*depth, p, w, cx),
            Row::Entry(_, depth) if self.explorer.tree.name_row == Some(index) => {
                self.name_row(*depth, p, w, cx)
            }
            Row::Entry(item, depth) => self
                .entry(item, *depth, Section::Files, p, w, cx)
                .into_any_element(),
            Row::Hint {
                dir,
                depth,
                message,
            } => {
                let row = div()
                    .w_full()
                    .h(px(ROW))
                    .pl(px(15. + (20.5 * *depth as f32).min(110.)))
                    .flex()
                    .items_center()
                    .text_color(rgb(p.muted))
                    .text_size(px(metrics::DETAIL))
                    .child(div().truncate().child(*message));
                if let Some(Err(message)) = self.explorer.tree.dirs.get(dir) {
                    let dir = dir.clone();
                    row.id(("retry", index))
                        .role(Role::Button)
                        .aria_label("Retry loading folder")
                        .tooltip(tip(message.clone(), p))
                        .cursor_pointer()
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.explorer.tree.dirs.remove(&dir);
                            app.project(cx);
                        }))
                        .into_any_element()
                } else {
                    row.into_any_element()
                }
            }
        }
    }

    fn panel(&self, p: Palette, w: &Window, cx: &Context<Self>) -> Div {
        let panel = &self.explorer;
        let inside = column()
            .size_full()
            .overflow_hidden()
            .bg(rgb(p.panel))
            .rounded(px(18.))
            .border_1()
            .border_color(rgb(p.line))
            .px(px(INSET))
            .pb(px(8.))
            .font_family(metrics::FONT)
            .text_size(px(metrics::BODY))
            .line_height(px(16.))
            .text_color(rgb(p.text))
            .child(self.toolbar(p, cx))
            .when_some(panel.warning(), |el, warning| {
                el.child(
                    error_message("explorer-warning", warning.to_owned(), p)
                        .px(px(6.))
                        .h(px(20.))
                        .truncate()
                        .tooltip(tip(warning.to_owned(), p)),
                )
            });
        let inside = if panel.opening.is_some() {
            inside.child(
                div()
                    .px(px(6.))
                    .text_color(rgb(p.muted))
                    .child("Opening folder…"),
            )
        } else if panel.folder.is_some() {
            inside.child(self.file_sections(p, w, cx))
        } else {
            let action = if panel.failed.is_some() {
                "Try Again"
            } else {
                "Open Folder…"
            };
            inside.child(
                column()
                    .px(px(6.))
                    .gap(px(12.))
                    .when_some(panel.failed.as_ref(), |el, (_, message)| {
                        el.child(
                            div()
                                .text_color(rgb(p.muted))
                                .child(format!("Couldn’t open this folder. {message}")),
                        )
                    })
                    .child(
                        Button::Outline
                            .control("open-folder", action, p)
                            .gap(px(7.))
                            .h(px(32.))
                            .when(panel.focus.is_focused(w), |el| el.border_color(rgb(p.ring)))
                            .on_click(cx.listener(|app, _, w, cx| {
                                if app.explorer.failed.is_some() {
                                    app.refresh_files(w, cx);
                                } else {
                                    app.open(true, w, cx);
                                }
                            }))
                            .child(mask(icons::FOLDER_OPEN, p.muted))
                            .child(action),
                    ),
            )
        };
        div()
            .size_full()
            .bg(rgb(p.outside))
            .p(px(FRAME))
            .pb(px(bottom_inset(self.chrome.focused())))
            .child(
                div()
                    .size_full()
                    .id("file-explorer")
                    .role(Role::Group)
                    .aria_label("Files")
                    .when(!panel.menu_open(), |el| el.track_focus(&panel.focus))
                    .on_key_down(cx.listener(Self::explorer_key))
                    .child(inside),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{MIN_WIDTH, PAGE_MIN, Panes, RAIL};

    #[test]
    fn inspector_and_files_share_a_bounded_width_budget() {
        for total in (330..=1840).step_by(5) {
            for left in [None, Some(220.), Some(300.), Some(520.)] {
                for right in [None, Some(220.), Some(320.), Some(520.)] {
                    let p = Panes::new(total as f32, left, right);
                    let available = total as f32 - RAIL;
                    let docked = if p.overlay { 0. } else { p.inspector };
                    assert_eq!(
                        p.files + p.files_gap + p.content + p.inspector_gap + docked,
                        available
                    );
                    assert!(p.files_gap == 0. || p.files == 0.);
                    assert!(p.inspector_gap == 0. || docked == 0.);
                    let floor = if p.compact { MIN_WIDTH } else { PAGE_MIN };
                    assert!(p.content >= floor.min(available));
                    if available >= floor + 16. && p.compact && right.is_none() {
                        assert_eq!((p.files_gap, p.inspector_gap), (8., 8.));
                    }
                    assert!(p.files == 0. || p.files >= MIN_WIDTH);
                    assert!(p.inspector <= available);
                    assert!(p.inspector == 0. || p.inspector >= MIN_WIDTH);
                    if right.is_none() {
                        assert_eq!(p.inspector, 0.);
                        assert!(!p.overlay);
                        assert_eq!(
                            p.files,
                            if p.compact {
                                0.
                            } else {
                                left.unwrap_or_default().min(available - PAGE_MIN)
                            }
                        );
                    }
                }
            }
        }
        let wide = Panes::new(1320., Some(300.), Some(320.));
        assert_eq!(
            (wide.files, wide.content, wide.inspector),
            (300., 660., 320.)
        );
        assert!(Panes::new(430., Some(300.), Some(320.)).overlay);
    }
}
