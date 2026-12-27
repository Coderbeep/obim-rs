//! Mirror the workspace's documentInfo.ts counts. A coalesced background
//! read of a rope snapshot keeps Markdown scanning off the keystroke path.
use super::*;
use disk::Recovery;
use obim_native_editor::Revision;
use regex::Regex;
use std::{sync::LazyLock, time::Duration};

const MAX_BYTES: usize = 10 * 1024 * 1024;

/// Visible save state shared by active and background tabs and the footer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::standalone) enum SavePhase {
    Dirty,
    Conflict,
    Unavailable,
    Failed,
}

impl SavePhase {
    pub(in crate::standalone) fn label(self) -> &'static str {
        match self {
            Self::Dirty => "Unsaved changes",
            Self::Conflict => "Changed on disk",
            Self::Unavailable => "File unavailable",
            Self::Failed => "Save failed",
        }
    }

    pub(in crate::standalone) fn color(self, p: Palette) -> u32 {
        match self {
            Self::Dirty | Self::Conflict => p.archive,
            Self::Unavailable | Self::Failed => p.error,
        }
    }
}

#[derive(Default)]
pub(super) struct Status {
    requested: Option<(EntityId, Revision, bool)>,
    counts: Option<Counts>,
    job: Option<Task<()>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Counts {
    words: usize,
    characters: usize,
    lines: usize,
}

fn body(text: &str) -> &str {
    let mut lines = text.split_inclusive('\n');
    let marker = |line: &str| line.trim_end_matches(['\n', '\t', ' ']) == "---";
    if let Some(first) = lines.next().filter(|s| marker(s)) {
        let mut start = first.len();
        for line in lines {
            start += line.len();
            if marker(line) {
                return &text[start..];
            }
        }
    }
    text
}

fn readable(text: &str) -> String {
    static LINKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"!?\[([^\]\n]*)\]\([^)]+\)").unwrap());
    static CHECKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*[-*+]\s+\[[ xX]\]\s+").unwrap());
    let mut fence = None;
    let mut out = String::new();
    for line in body(text).split('\n') {
        let rest = line.trim_start();
        if line[..line.len() - rest.len()].chars().take(4).count() <= 3
            && let Some(&symbol @ (b'`' | b'~')) = rest.as_bytes().first()
        {
            let n = rest
                .as_bytes()
                .iter()
                .take_while(|&&ch| ch == symbol)
                .count();
            if n >= 3 && fence.is_none_or(|(kind, length)| kind == symbol && n >= length) {
                fence = if fence.is_some() {
                    None
                } else {
                    Some((symbol, n))
                };
                continue;
            }
        }
        if fence.is_none() {
            out.push_str(&CHECKS.replace(line, ""));
            out.push('\n');
        }
    }
    match LINKS.replace_all(&out, " $1 ") {
        std::borrow::Cow::Owned(text) => text,
        std::borrow::Cow::Borrowed(_) => out,
    }
}

fn count(text: &str, markdown: bool) -> Counts {
    static WORDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+(?:['’][\p{L}\p{N}]+)?").unwrap());
    let characters = text.encode_utf16().count();
    let normalized;
    let source = if text.contains('\r') {
        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        &normalized
    } else {
        text
    };
    let lines = if source.is_empty() {
        0
    } else {
        source.split('\n').count()
    };
    let visible;
    let content = if markdown {
        visible = readable(source);
        &visible
    } else {
        source
    };
    Counts {
        words: WORDS.find_iter(content).count(),
        characters,
        lines,
    }
}

fn display(value: usize, label: &str) -> String {
    #[cfg(target_os = "macos")]
    static SEPARATOR: LazyLock<String> = LazyLock::new(|| {
        objc2_foundation::NSLocale::currentLocale()
            .groupingSeparator()
            .to_string()
    });
    #[cfg(not(target_os = "macos"))]
    const SEPARATOR: &str = ",";
    grouped(value, label, SEPARATOR.as_ref())
}

fn grouped(value: usize, label: &str, separator: &str) -> String {
    let mut n = value.to_string();
    let mut end = n.len();
    while end > 3 {
        end -= 3;
        n.insert_str(end, separator);
    }
    let noun = if value == 1 {
        label.strip_suffix('s').unwrap_or(label)
    } else {
        label
    };
    format!("{n} {noun}")
}

impl AppView {
    pub(in crate::standalone) fn status_format(&self, cx: &App) -> &'static str {
        if self.file.is_canvas() {
            return "Canvas";
        }
        let editor = self.editor.read(cx);
        if editor.is_json() {
            return "JSON";
        }
        if self.file.path.as_deref().is_some_and(knap::is_template) {
            return "Knap template";
        }
        match editor.mode() {
            EditorMode::PlainText => "Plain text",
            EditorMode::Source => "Markdown source",
            EditorMode::Markdown => "Markdown",
        }
    }

    pub(in crate::standalone) fn request_counts(&mut self, cx: &mut Context<Self>) {
        let e = self.editor.read(cx);
        let snapshot = e.input.session.snapshot();
        if self.tasks.shown
            || !self.file.is_text()
            || self.file.is_canvas()
            || snapshot.text().len_bytes() > MAX_BYTES
        {
            self.chrome.status = Status::default();
            return;
        }
        let markdown = e.mode() != EditorMode::PlainText;
        let key = (self.editor.entity_id(), snapshot.revision, markdown);
        let status = &mut self.chrome.status;
        if status.requested == Some(key) {
            return;
        }
        if !status
            .requested
            .is_some_and(|(id, _, md)| id == key.0 && md == markdown)
        {
            status.counts = None;
        }
        status.requested = Some(key);
        status.job = Some(cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let counts = cx
                .background_executor()
                .spawn(async move { count(&snapshot.text().to_string(), markdown) })
                .await;
            let _ = app.update(cx, |app, cx| {
                if app.chrome.status.requested == Some(key) {
                    app.chrome.status.counts = Some(counts);
                    cx.notify();
                }
            });
        }));
    }

    #[cfg(all(test, feature = "markdown-check"))]
    pub(in crate::standalone) fn read_status(&self, cx: &App) -> (&'static str, Option<usize>) {
        (
            self.save_status(cx).0,
            self.chrome.status.counts.map(|value| value.words),
        )
    }

    pub(in crate::standalone) fn tab_save_phase(
        &self,
        id: EntityId,
        cx: &App,
    ) -> Option<SavePhase> {
        let file = self.tab_file(id);
        // Share the document's error across split views, but keep PDF comments
        // and the cached dirty bit of a parked editor local to its own tab.
        let dirty = self.tabs.parked.get(&id).map_or(self.dirty, |d| d.dirty);
        match file.recovery {
            Some(Recovery::Conflict | Recovery::Changed) => Some(SavePhase::Conflict),
            Some(Recovery::Unavailable) => Some(SavePhase::Unavailable),
            _ if dirty && self.chrome.errors.contains_key(&file.id) => Some(SavePhase::Failed),
            _ if dirty || self.pdf.draft(id, cx).is_some() => Some(SavePhase::Dirty),
            _ => None,
        }
    }

    fn save_status(&self, cx: &App) -> (&'static str, bool) {
        match self.tab_save_phase(self.editor.entity_id(), cx) {
            Some(SavePhase::Conflict) => ("Save conflict", true),
            Some(SavePhase::Unavailable) => ("File unavailable", true),
            Some(SavePhase::Failed) => ("Save failed", true),
            Some(SavePhase::Dirty) => ("Unsaved", false),
            None if self.editor.read(cx).input.session.is_read_only() => ("Read only", false),
            None if self.file.existed => ("Saved", false),
            None => ("Untitled", false),
        }
    }

    pub(in crate::standalone) fn status_bar(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let width = zoom::base(w.viewport_size().width);
        let mut bar = row()
            .id("workspace-status")
            .role(Role::Group)
            .aria_label("Workspace status")
            .w_full()
            .h(px(STATUS_HEIGHT))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(if width > 1000. { 16. } else { 10. }))
            .font_family(metrics::FONT)
            .text_size(px(metrics::DETAIL))
            .text_color(rgb(p.muted))
            .overflow_hidden()
            .bg(rgb(p.outside));
        if let Some(target) = self.chrome.keyboard(w) {
            let label = match target {
                KeyTarget::Tabs if width < 580. => "← →  Tabs     Esc  Return",
                KeyTarget::Tabs => {
                    "← →  Switch tabs     Home / End  First or last     Tab  Next pane     Esc  Return"
                }
                _ if width < 580. => "← →  Resize     Tab  Next     Esc  Return",
                _ => {
                    "← →  Resize     Home / End  Minimum or maximum     Enter  Reset     Tab  Next divider     Esc  Return"
                }
            };
            return bar.child(div().truncate().child(label));
        }
        if let Some((detail, attention, icon)) = self.reminder_status(cx) {
            let color = if attention { p.error } else { p.muted };
            let button = Button::Ghost
                .control("status-reminders", "Open Apple Reminders settings", p)
                .h(px(metrics::COMPACT))
                .px_0()
                .text_color(rgb(color))
                .tooltip(tip(format!("{detail}\nOpen Apple Reminders settings."), p))
                .child(mask(icon, color).size(px(13.)))
                .when(width > 420., |el| el.child("Reminders"))
                .on_click(cx.listener(|app, _, w, cx| app.show_reminder_settings(w, cx)));
            bar = bar.child(obim_native_editor::ui::live_status(button, detail));
        }
        if !self.tasks.shown && self.file.is_text() {
            let (label, alert) = self.save_status(cx);
            let info = row()
                .id("workspace-save-state")
                .gap(px(4.))
                .truncate()
                .when(label == "Saved", |el| {
                    el.child(mask(icons::CHECK, p.muted).size(px(12.)))
                })
                .when(label == "Save failed", |el| {
                    el.role(Role::Alert)
                        .text_color(rgb(p.error))
                        .tooltip(tip(self.chrome.errors[&self.file.id].clone(), p))
                })
                .when(alert && label != "Save failed", |el| {
                    el.role(Role::Button)
                        .cursor_pointer()
                        .text_color(rgb(p.archive))
                        .on_click(cx.listener(|app, _, w, cx| {
                            if app.file.recovery == Some(Recovery::Unavailable) {
                                app.refresh_files(w, cx)
                            } else {
                                app.review_changes(w, cx)
                            }
                        }))
                })
                .child(label);
            bar = bar.child(info);
        } else if !self.tasks.shown && self.file.pdf.is_some() {
            bar = bar.child(div().truncate().child("PDF"));
        }
        if self.importing_article() {
            bar = bar.child(div().truncate().child("Importing article…"));
        }
        bar = bar.child(div().flex_1().min_w_0());
        if !self.tasks.shown && self.file.is_canvas() && width > 360. {
            if width > 700.
                && let Some((cards, edges)) = self.canvas_counts(cx)
            {
                bar = bar.child(div().truncate().child(format!(
                    "{}, {}",
                    display(cards, "cards"),
                    display(edges, "connections")
                )));
            } else {
                bar = bar.child(div().truncate().child("Canvas"));
            }
        }
        if self.chrome.focused() {
            bar = bar.child(
                Button::Ghost
                    .control("exit-focus", "Exit focus mode", p)
                    .h(px(metrics::COMPACT))
                    .px_0()
                    .tooltip(tip(
                        self.chrome
                            .bindings
                            .hint("Exit focus mode", &menus::ToggleFocus),
                        p,
                    ))
                    .child(mask(icons::FULLSCREEN, p.muted).size(px(13.)))
                    .child("Exit focus")
                    .on_click(cx.listener(|app, _, w, cx| app.toggle_focus(w, cx))),
            );
        }
        if width >= 580.
            && !self.tasks.shown
            && self
                .explorer
                .current
                .as_deref()
                .is_some_and(knap::is_template)
        {
            bar = bar.child(
                Button::Ghost
                    .action(
                        "preview-knap",
                        "Preview this template in a new note",
                        self.can_create_template_note(cx) && !self.chrome.sheet_open(),
                        p,
                        cx.listener(|app, _, w, cx| app.show_templates(true, w, cx)),
                    )
                    .h(px(metrics::COMPACT))
                    .px_0()
                    .tooltip(tip(
                        self.chrome
                            .bindings
                            .hint("New note from template", &menus::NewFromTemplate),
                        p,
                    ))
                    .child(mask(icons::EYE, p.muted).size(px(13.)))
                    .child("Preview template"),
            );
        }
        if width > 360.
            && let Some(counts) = self.chrome.status.counts
        {
            let more = format!(
                "{}\n{}",
                display(counts.characters, "characters"),
                display(counts.lines, "lines")
            );
            bar = bar.child(
                div()
                    .id("document-counts")
                    .role(Role::Label)
                    .aria_description(more.clone())
                    .tooltip(tip(more, p))
                    .flex_shrink_0()
                    .child(display(counts.words, "words")),
            );
        }
        // Identify the document immediately, even while counts settle.
        if width > 1000.
            && self
                .chrome
                .status
                .requested
                .is_some_and(|(id, _, _)| id == self.editor.entity_id())
        {
            bar = bar.child(self.status_format(cx));
        }
        let keys = &self.chrome.bindings;
        let command = keys.label(&menus::CommandMenu);
        let help = keys.label(&menus::ShortcutHelp);
        let commands = Button::Ghost
            .control("status-commands", "Commands", p)
            .h(px(metrics::COMPACT))
            .px_0()
            .tooltip(tip(keys.hint("Commands", &menus::CommandMenu), p))
            .child(mask(icons::TERMINAL, p.muted).size(px(13.)))
            .when(width > 460., |el| el.child("Commands"))
            .when(width > 720. && !command.is_empty(), |el| {
                el.child(keycap(command, p))
            })
            .on_click(cx.listener(|app, _, w, cx| app.show_commands(false, w, cx)));
        bar.child(commands).when(width > 1000., |bar| {
            bar.child(
                Button::Ghost
                    .control("status-shortcuts", "Keyboard shortcuts", p)
                    .h(px(metrics::COMPACT))
                    .px_0()
                    .tooltip(tip(
                        keys.hint("Keyboard shortcuts", &menus::ShortcutHelp),
                        p,
                    ))
                    .when(!help.is_empty(), |el| el.child(keycap(help, p)))
                    .child("Shortcuts")
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(cx.listener(|app, _, w, cx| app.toggle_shortcut_card(w, cx))),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Counts, count, grouped};
    #[test]
    fn word_counts_skip_closed_properties_fences_task_markers_and_link_destinations() {
        let text = "---\r\ntitle: Hidden\r\n---\r\n# 🌒 Field notes\r\n- [x] [Visit Māori’s hill](https://a.example)\r\n~~~rust\nlet a = 1;\n~~~\n![](photo.jpg)\n\n`two days`";
        let result = count(text, true);
        assert_eq!(result.words, 7);
        assert_eq!(result.characters, text.encode_utf16().count());
        assert_eq!(result.lines, 11);
        assert!(count(text, false).words > result.words);
        assert_eq!(
            count("A\r\nB\rC\n", true),
            Counts {
                words: 3,
                characters: 7,
                lines: 4
            }
        );
        assert_eq!(count("", true).lines, 0);
        assert_eq!(count("---\ntitle: Still text", true).words, 3);
        assert_eq!(
            count("Before\n````\n```\nstill code\n````\nAfter", true).words,
            2
        );
        assert_eq!(grouped(12345678, "lines", ","), "12,345,678 lines");
        assert_eq!(grouped(12345678, "words", "."), "12.345.678 words");
        assert_eq!(grouped(1234567, "characters", " "), "1 234 567 characters");
        assert_eq!(grouped(412, "words", "."), "412 words");
        assert_eq!(grouped(1, "words", ","), "1 word");
        assert_eq!(grouped(1, "characters", ","), "1 character");
        assert_eq!(grouped(1, "lines", ","), "1 line");
    }
}
