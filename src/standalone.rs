//! Workspace adapter. Each note tab retains its own editor and history.
mod agent;
mod autosave;
mod calendar;
mod canvas;
mod chrome;
mod daily;
mod decisions;
mod disk;
mod explorer;
mod external;
mod filename;
mod inspector;
mod knap;
mod media;
mod menus;
mod pdf;
mod properties;
mod public_http;
mod reminders;
mod selection_actions;
mod tabs;
mod tasks;

use disk::Document;
use explorer::{Explorer, NewKind};
use filename::filename_lowercase;
use gpui::{prelude::*, *};
use obim_native_editor::{
    Session,
    markdown::{Alignment, Command, PdfReference},
    surface::{
        EditorMode, EnterDetails, ExtractRequested, LocalTarget, OpenResource, PdfHover,
        PlainTextEditor,
    },
    ui::{
        self,
        zoom::{self, px},
    },
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

enum AfterFolder {
    Today,
    Calendar,
    Create(NewKind),
    NewTask,
    NewBoardTask,
}

#[derive(Clone, Copy)]
enum ZoomChange {
    In,
    Out,
    Reset,
}

#[derive(Clone)]
enum OpenAt {
    History(tabs::Direction),
    NewTab(Option<Box<tabs::ClosedView>>),
    NewPane(usize),
    Section(String),
    PdfReference(PdfReference),
    NewPdfTab(PdfReference),
    ImportedPdf(pdf::Source),
    Task {
        floating: bool,
        target: Option<tasks::note::Check>,
    },
    Citation(explorer::Citation),
    Check(tasks::note::Check),
    Yaml {
        query: regex::Regex,
        new_tab: bool,
    },
}

impl OpenAt {
    fn opens_new_view(&self) -> bool {
        matches!(
            self,
            Self::NewTab(_)
                | Self::NewPane(_)
                | Self::NewPdfTab(_)
                | Self::ImportedPdf(_)
                | Self::Citation(_)
                | Self::Task { .. }
                | Self::Yaml { new_tab: true, .. }
        )
    }
}

#[derive(Clone)]
enum Next {
    Day(PathBuf),
    Passage(Box<explorer::Passage>),
    History(tabs::Direction),
    Blank,
    Create(explorer::Plan),
    Open(PathBuf),
    Browse {
        path: Arc<Path>,
        reveal: bool,
        inode: Option<u64>,
        target: Option<OpenAt>,
    },
    Link(OpenResource),
    CloseTab,
    CloseMany {
        keep: Option<EntityId>,
        accepted: Vec<tabs::Decision>,
        focus: tabs::Focus,
    },
}

struct AppView {
    editor: Entity<PlainTextEditor>,
    file: Document,
    explorer: Explorer,
    external: external::Observer,
    autosave: autosave::Autosave,
    calendar: calendar::State,
    canvases: canvas::Views,
    day_state: daily::State,
    decisions: decisions::Preferences,
    kev_setup: decisions::Setup,
    selection_actions: selection_actions::State,
    pdf: pdf::Host,
    media: media::Previews,
    inspector: inspector::Inspector,
    chrome: chrome::Chrome,
    tabs: tabs::Tabs,
    tasks: tasks::Tasks,
    agent: agent::Agent,
    reminders: reminders::Reminders,
    details: properties::Details,
    watcher: [Subscription; 5],
    _activity: Subscription,
    busy: bool,
    dirty: bool,
    dark: Option<bool>,
    zoom: f32,
}

impl AppView {
    fn editor(
        file: &Document,
        session: Session,
        w: &mut Window,
        cx: &mut App,
    ) -> Entity<PlainTextEditor> {
        cx.new(|cx| {
            let mut editor = PlainTextEditor::markdown(session, None, w, cx);
            editor.set_managed_frontmatter(true, cx);
            editor.set_note_path(file.path.as_deref(), cx);
            if file.preview.is_some() || file.path.as_deref().is_some_and(media::plain_text) {
                editor.set_mode(EditorMode::PlainText, cx);
            } else if file.path.as_deref().is_some_and(knap::is_template) {
                editor.set_mode(EditorMode::Source, cx);
            }
            editor
        })
    }

    fn new(
        (file, session): (Document, Session),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let _ = zoom::reset();
        let editor = Self::editor(&file, session, window, cx);
        let watcher = Self::watch(&editor, window, cx);
        let handle = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            handle
                .update(cx, |app, cx| {
                    if app.busy
                        || app.tasks.editing()
                        || app.calendar.modal()
                        || app.chrome.export_open()
                    {
                        return false;
                    }
                    if !app.any_dirty(cx) {
                        app.flush_workspace(&app.workspace_focus(), cx);
                        return true;
                    }
                    app.close_many(None, Vec::new(), w, cx);
                    false
                })
                .unwrap_or(true)
        });
        let mut app = Self {
            tabs: tabs::Tabs::new(editor.entity_id(), &file, cx),
            explorer: Explorer::new(cx),
            external: external::Observer::default(),
            autosave: Default::default(),
            calendar: calendar::State::new(cx),
            canvases: Default::default(),
            day_state: daily::State::default(),
            decisions: Default::default(),
            kev_setup: Default::default(),
            selection_actions: Default::default(),
            pdf: pdf::Host::default(),
            media: Default::default(),
            inspector: inspector::Inspector::new(cx),
            chrome: chrome::Chrome::default(),
            tasks: tasks::Tasks::new(cx),
            agent: agent::Agent::default(),
            reminders: reminders::Reminders::default(),
            details: Default::default(),
            editor,
            file,
            watcher,
            _activity: cx.observe_window_activation(window, Self::refresh_on_activation),
            busy: false,
            dirty: false,
            dark: None,
            zoom: zoom::factor(),
        };
        // Observe actual host changes. Paint-only invalidations such as the
        // blinking caret must not checkpoint every open document.
        cx.observe_self(Self::schedule_workspace).detach();
        app.show_document(window, cx);
        app
    }
    fn watch(
        editor: &Entity<PlainTextEditor>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 5] {
        let initial = editor.read(cx).input.session.snapshot();
        let current_selection = |editor: &PlainTextEditor| {
            let session = &editor.input.session;
            (!session.selection().is_empty() && !session.selections().is_multiple())
                .then(|| (session.selection(), editor.input.dragging))
        };
        let mut selection = current_selection(editor.read(cx));
        let mut observed = initial.revision;
        let mut empty = initial.len_bytes() == 0;
        let mut display = (editor.read(cx).mode(), editor.read(cx).frontmatter_source());
        let dirty = cx.observe_in(editor, w, move |app, owner, w, cx| {
            app.publish_views(owner.entity_id(), w, cx);
            let view = owner.read(cx);
            let snapshot = view.input.session.snapshot();
            let revision = snapshot.revision;
            let mode = (view.mode(), view.frontmatter_source());
            let next_selection = current_selection(view);
            let changed = selection != next_selection;
            selection = next_selection;
            if revision != observed
                || display != mode
                || (changed && owner == app.editor && app.decisions.selection)
            {
                display = mode;
                cx.notify();
            }
            if revision != observed {
                let started = empty && mode.0 != EditorMode::PlainText;
                empty = snapshot.len_bytes() == 0;
                if started && !empty && app.editor == owner && app.file.is_untitled_note() {
                    app.bind_draft_workspace(cx);
                }
                observed = revision;
                app.queue_autosave(owner.entity_id(), revision, w, cx);
            }
            app.schedule_workspace(cx);
            if owner != app.editor {
                if let Some(slot) = app.tabs.parked.get_mut(&owner.entity_id()) {
                    let dirty = slot.changed(cx);
                    if dirty != slot.dirty {
                        slot.dirty = dirty;
                        if !dirty {
                            slot.file.recovery = None;
                        }
                        w.set_window_edited(app.any_dirty(cx));
                        cx.notify();
                    }
                }
                return;
            }
            app.request_counts(cx);
            if app.inspector.needs_refresh(owner.read(cx)) {
                cx.notify();
            }
            app.update_task(cx);
            let dirty = app.changed(cx);
            if dirty != app.dirty {
                app.dirty = dirty;
                if !dirty {
                    app.file.recovery = None;
                    app.chrome.errors.remove(&app.file.id);
                }
                w.set_window_edited(app.any_dirty(cx));
                cx.notify();
            }
        });
        let links = cx.subscribe_in(editor, w, |app, owner, request: &OpenResource, w, cx| {
            if app.busy || *owner != app.editor || request.checked_path().is_none() {
                return;
            }
            match &request.target {
                LocalTarget::Document { fragment }
                    if app.file.path.as_ref() == Some(&request.path) =>
                {
                    app.goto(fragment.as_deref().unwrap_or_default(), w, cx);
                }
                LocalTarget::Document { .. } | LocalTarget::Pdf { .. } => {
                    app.transition(Next::Link(request.clone()), w, cx)
                }
            }
        });
        let hover = cx.subscribe(editor, |app, owner, event: &PdfHover, cx| {
            app.pdf_hover(owner.entity_id(), event.0.as_ref(), cx);
        });
        let details = cx.subscribe_in(editor, w, |app, owner, _: &EnterDetails, w, cx| {
            if *owner == app.editor
                && !app.busy
                && !app.chrome.focused()
                && owner.read(cx).has_focus(w)
            {
                app.enter_details(w, cx);
            }
        });
        let extract = cx.subscribe_in(editor, w, |app, owner, event: &ExtractRequested, w, cx| {
            let view = owner.read(cx);
            let session = &view.input.session;
            if *owner == app.editor
                && view.has_focus(w)
                && session.snapshot().revision == event.revision
                && session.selection() == event.selection
                && !app.chrome.sheet_open()
            {
                app.extract_selection(w, cx);
            }
        });
        [dirty, links, hover, details, extract]
    }
    fn goto(&self, fragment: &str, w: &mut Window, cx: &mut App) {
        if !self
            .editor
            .update(cx, |editor, cx| editor.go_to_fragment(fragment, cx))
        {
            Self::error(
                "Section not found",
                "The heading may have been renamed.",
                w,
                cx,
            );
        }
    }
    fn changed(&self, cx: &App) -> bool {
        let editor = self.editor.read(cx);
        editor.importing_files() || self.file.dirty(&editor.input.session.snapshot())
    }
    fn appearance(&mut self, dark: Option<bool>, cx: &mut Context<Self>) {
        self.dark = dark;
        self.tasks.appearance(dark, cx);
        self.details.appearance(dark, cx);
        self.pdf.appearance(dark, cx);
        self.update_sheet_theme(dark, cx);
        for draft in self.tabs.parked.values() {
            draft.details.appearance(dark, cx);
            draft.editor.update(cx, |e, cx| e.set_dark_mode(dark, cx));
        }
        for field in [self.explorer.name_field(), self.backlink_field()]
            .into_iter()
            .flatten()
        {
            field.update(cx, |e, cx| e.set_dark_mode(dark, cx));
        }
        cx.notify();
        self.editor
            .update(cx, |editor, cx| editor.set_dark_mode(dark, cx));
    }
    fn show_document(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.tabs.track_title(self.editor.entity_id(), &self.file);
        w.set_window_title(&self.current_name());
        w.set_document_path(self.file.resource());
        self.dirty = self.changed(cx);
        w.set_window_edited(self.any_dirty(cx));
        self.editor
            .update(cx, |editor, cx| editor.set_dark_mode(self.dark, cx));
        let focus = self
            .property_focus(cx)
            .unwrap_or_else(|| self.editor.focus_handle(cx));
        w.focus(&focus, cx);
    }
    fn error(message: &str, detail: &str, w: &mut Window, cx: &mut App) {
        let _response = w.prompt(PromptLevel::Warning, message, Some(detail), &["OK"], cx);
    }
    fn open(&mut self, folder: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_path(folder, None, w, cx);
    }
    fn pick_path(
        &mut self,
        folder: bool,
        after: Option<AfterFolder>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.editing() {
            return;
        }
        self.cancel_creation(w, cx);
        self.explorer.cancel_open();
        self.busy = true;
        cx.notify();
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: folder.then(|| "Open Folder".into()),
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            if folder {
                                app.choose_folder_then(path, after, w, cx);
                            } else {
                                app.transition(Next::Open(path), w, cx);
                            }
                        }
                    }
                    Ok(Err(error)) => {
                        Self::error("Couldn’t open the file picker", &error.to_string(), w, cx)
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }
    fn transition(&mut self, next: Next, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.tasks.editing() {
            return;
        }
        if !matches!(next, Next::Create(_)) {
            self.cancel_creation(w, cx);
        }
        self.explorer.cancel_open();
        self.tabs.navigating.remove(&self.editor.entity_id());
        // Opening an already retained note selects its live session. It does
        // not replace either tab or prompt for an unrelated dirty document.
        let reopening = matches!(&next, Next::Open(path)
            if self.file.path.as_ref().is_some_and(|p|path.canonicalize().is_ok_and(|after|p==&after)));
        let existing = match &next {
            // File → Open on the foreground path is also the explicit
            // reload route after an external edit. Keep its save prompt.
            Next::Open(path) if !reopening => path
                .canonicalize()
                .ok()
                .and_then(|path| self.tab_by_path(&path)),
            Next::Link(request) => request.checked_path().and_then(|p| self.tab_by_path(p)),
            _ => None,
        };
        if let Some(id) = existing {
            self.select_tab(id, true, w, cx);
            if let Next::Link(request) = next {
                match request.target {
                    LocalTarget::Document {
                        fragment: Some(anchor),
                    } => self.goto(&anchor, w, cx),
                    LocalTarget::Pdf {
                        reference: Some(reference),
                    } => {
                        self.pdf_reference(id, reference, cx);
                    }
                    _ => {}
                }
            }
            return;
        }
        // Opening a read-only reference should leave a draft exactly where
        // it was. A clean foreground tab follows ordinary Back/Forward rules.
        if self.changed(cx) && self.open_reference_beside_draft(&next, w, cx) {
            return;
        }
        if reopening && self.tab_importing(self.editor.entity_id(), cx) {
            Self::error(
                "A file is still being imported",
                "Wait for the attachment to appear before reloading.",
                w,
                cx,
            );
            return;
        }
        if matches!(next, Next::CloseTab)
            && let Some(draft) = self.pdf.draft(self.editor.entity_id(), cx)
        {
            self.confirm_comment_close(self.editor.entity_id(), draft, next, w, cx);
            return;
        }
        if !matches!(next, Next::CloseMany { .. }) {
            self.flush_autosave(self.file.id, w, cx);
        }
        let releasing_view = !reopening
            && !matches!(next, Next::CloseMany { .. })
            && self.shared_tab(self.editor.entity_id());
        if releasing_view && self.editor.read(cx).importing_files() {
            Self::error(
                "A file is still being imported",
                "Wait for the attachment to appear before replacing this view.",
                w,
                cx,
            );
            return;
        }
        if releasing_view || !self.changed(cx) {
            self.apply(next, w, cx);
            return;
        }
        self.busy = true;
        let revision = self.editor.read(cx).input.session.snapshot().revision;
        let can_keep = matches!(next, Next::CloseMany { keep: None, .. })
            && self.explorer.store.enabled()
            && !self.tab_importing(self.editor.entity_id(), cx)
            && self.editor.read(cx).input.marked().is_none();
        let mut choices = vec![
            PromptButton::ok("Save"),
            PromptButton::cancel("Cancel"),
            PromptButton::new("Discard"),
        ];
        if can_keep {
            choices.push(PromptButton::new("Keep Draft"));
        }
        let response = w.prompt(
            PromptLevel::Warning,
            &format!("Save changes to “{}”?", self.save_label()),
            Some(if can_keep {
                "Keep Draft stores your edits locally for recovery. Discard removes them."
            } else {
                "If you discard your changes, you will lose the edits since the last save."
            }),
            &choices,
            cx,
        );
        cx.spawn_in(w, async move |app, cx| {
            let choice = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                match choice {
                    Ok(0) => app.save(false, Some(next), w, cx),
                    Ok(3)
                        if can_keep
                            && revision
                                == app.editor.read(cx).input.session.snapshot().revision =>
                    {
                        if let Next::CloseMany {
                            keep: None,
                            mut accepted,
                            focus,
                        } = next
                        {
                            accepted.push(tabs::Decision::Note {
                                document: app.file.id,
                                revision,
                                recover: true,
                            });
                            app.resume_close(None, accepted, focus, w, cx);
                        }
                    }
                    Ok(2) if revision == app.editor.read(cx).input.session.snapshot().revision => {
                        app.apply(next, w, cx)
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }
    fn apply(&mut self, next: Next, w: &mut Window, cx: &mut Context<Self>) {
        let mut section = None;
        let result = match next {
            Next::CloseMany {
                keep,
                mut accepted,
                focus,
            } => {
                accepted.push(tabs::Decision::Note {
                    document: self.file.id,
                    revision: self.editor.read(cx).input.session.snapshot().revision,
                    recover: false,
                });
                self.resume_close(keep, accepted, focus, w, cx);
                return;
            }
            Next::Day(relative) => {
                self.read_date(relative, daily::Request::Navigate, w, cx);
                return;
            }
            Next::History(dir) => {
                self.follow_history(dir, w, cx);
                return;
            }
            Next::Passage(passage) => {
                self.read_passage(*passage, w, cx);
                return;
            }
            Next::CloseTab => {
                self.remove_current(w, cx);
                return;
            }
            Next::Blank => Ok(Document::blank()),
            Next::Create(plan) => {
                self.create_item(plan, w, cx);
                return;
            }
            Next::Browse {
                path,
                reveal,
                inode,
                target,
            } => {
                self.read_note(path, reveal, target, inode, w, cx);
                return;
            }
            Next::Open(path) => Document::load(&path, false),
            Next::Link(request) => {
                let Some(path) = request.checked_path() else {
                    Self::error(
                        "Couldn’t open the file",
                        "The linked file is no longer available.",
                        w,
                        cx,
                    );
                    return;
                };
                section = match &request.target {
                    LocalTarget::Document { fragment } => fragment.clone().map(OpenAt::Section),
                    LocalTarget::Pdf { reference } => reference.clone().map(OpenAt::PdfReference),
                };
                if let Some(relative) = self.explorer.linked_note(path) {
                    self.read_note(relative, true, section, Some(request.inode()), w, cx);
                    return;
                }
                Document::load(path, false)
            }
        };
        let document = match result {
            Ok(document) => document,
            Err(error) => {
                Self::error("Couldn’t open the file", &error.to_string(), w, cx);
                return;
            }
        };
        if document.0.path.is_some()
            && self.file.path == document.0.path
            && self.shared_tab(self.editor.entity_id())
        {
            self.reload_views(document.0, document.1, w, cx);
        } else {
            self.present(document, section, true, w, cx);
        }
    }

    fn present(
        &mut self,
        (file, session): (Document, Session),
        target: Option<OpenAt>,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.as_ref().is_some_and(OpenAt::opens_new_view) {
            if let Some(OpenAt::ImportedPdf(receipt)) = target {
                // Both the completed read and any already-open view must
                // still describe the file published by this notification.
                let matches =
                    |doc: &Document| doc.pdf.as_ref().is_some_and(|p| p.source == receipt);
                let live = self.tab_by_path(&receipt.path);
                if !matches(&file) || live.is_some_and(|id| !matches(self.tab_file(id))) {
                    Self::error(
                        "Couldn’t open PDF",
                        "The imported PDF changed. Check its current version in Files.",
                        w,
                        cx,
                    );
                    return;
                }
                if let Some(id) = live {
                    self.append_live_tab(id, w, cx);
                } else {
                    self.add_tab((file, session), reveal, w, cx);
                }
                self.pdf.expect_import(self.editor.entity_id(), receipt);
                return;
            }
            if let Some(OpenAt::NewTab(view)) = target {
                self.add_tab_with_view((file, session), view.map(|view| *view), reveal, w, cx);
                return;
            }
            if let Some(OpenAt::Citation(citation)) = target {
                self.present_citation((file, session), citation, w, cx);
                return;
            }
            if let Some(OpenAt::Task { floating, target }) = target {
                self.present_task((file, session), floating, target, w, cx);
                return;
            }
            self.add_tab((file, session), reveal, w, cx);
            if let Some(OpenAt::NewPdfTab(reference)) = target {
                self.pdf_reference(self.editor.entity_id(), reference, cx);
            } else if let Some(OpenAt::NewPane(at)) = target {
                self.place_tab(self.editor.entity_id(), tabs::Placement::Split(at), w, cx);
            } else if let Some(OpenAt::Yaml { query, .. }) = target {
                self.reveal_yaml(&query, w, cx);
            }
            return;
        }
        self.replace_tab(
            self.editor.entity_id(),
            (file, session),
            target,
            reveal,
            w,
            cx,
        );
    }

    fn replace_tab(
        &mut self,
        old: EntityId,
        (mut file, session): (Document, Session),
        target: Option<OpenAt>,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Recheck at completion: a comment can be typed during a slow open.
        if self.pdf.draft(old, cx).is_some() {
            Self::error(
                "Finish the PDF comment first",
                "Save with ⌘Enter or cancel the comment before replacing this tab.",
                w,
                cx,
            );
            return;
        }
        let shared = self.shared_tab(old);
        let replacing_dirty = !shared && self.tab_changed(old, cx);
        let editor = Self::editor(&file, session, w, cx);
        let details = self.remember_location(old, &mut file, &editor, &target, cx);
        if let Some(OpenAt::PdfReference(reference)) = &target
            && let Some(pdf) = &mut file.pdf
        {
            if !reference
                .focus
                .as_ref()
                .is_some_and(|focus| focus.is_quote())
            {
                pdf.position.jump(reference.page.saturating_sub(1) as usize);
            }
            self.pdf
                .queue_reference(editor.entity_id(), &pdf.source, reference.clone());
        }
        if !shared {
            self.forget_pending_edit(&self.tab_file(old).clone());
        }
        self.tabs.replace(old, editor.entity_id());
        let watcher = Self::watch(&editor, w, cx);
        if old != self.editor.entity_id() {
            // The navigation was requested before focus moved to another
            // pane or tab. Only update its originating editor slot.
            editor.update(cx, |e, cx| e.set_dark_mode(self.dark, cx));
            match target {
                Some(OpenAt::Section(fragment)) => {
                    editor.update(cx, |e, cx| e.go_to_fragment(&fragment, cx));
                }
                Some(OpenAt::Check(check)) => Self::jump_in_view(&editor, check, cx),
                Some(OpenAt::Yaml { query, .. }) => {
                    Self::reveal_yaml_in_view(&editor, &query, cx);
                }
                _ => {}
            }
            let dirty = file.dirty(&editor.read(cx).input.session.snapshot());
            self.tabs.parked.remove(&old);
            self.tabs.parked.insert(
                editor.entity_id(),
                tabs::Draft {
                    editor,
                    file,
                    details,
                    watcher,
                    dirty,
                },
            );
            self.bind_resources(cx);
            w.set_window_edited(self.any_dirty(cx));
            if replacing_dirty {
                self.flush_workspace(&self.workspace_focus(), cx);
            } else {
                self.schedule_workspace(cx);
            }
            cx.notify();
            return;
        }
        self.tabs.reveal(editor.entity_id());
        self.watcher = watcher;
        self.details = details;
        self.editor = editor;
        self.file = file;
        self.dirty = self.changed(cx);
        self.show_document(w, cx);
        self.sync_explorer(reveal, w, cx);
        self.task_document_opened();
        if replacing_dirty {
            self.flush_workspace(&self.workspace_focus(), cx);
        }
        match target {
            Some(OpenAt::Section(fragment)) => self.goto(&fragment, w, cx),
            Some(OpenAt::Check(check)) => self.jump_to_check(check, cx),
            Some(OpenAt::Yaml { query, .. }) => self.reveal_yaml(&query, w, cx),
            None
            | Some(
                OpenAt::History(_)
                | OpenAt::Citation(_)
                | OpenAt::PdfReference(_)
                | OpenAt::NewPdfTab(_)
                | OpenAt::ImportedPdf(_)
                | OpenAt::Task { .. }
                | OpenAt::NewTab(_)
                | OpenAt::NewPane(_),
            ) => {}
        }
        cx.notify();
    }
    fn save(&mut self, choose: bool, next: Option<Next>, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.tasks.editing() {
            self.submit_task(w, cx);
            return;
        }
        if next.is_none() && self.explorer.name_field().is_some() {
            return;
        }
        self.explorer.cancel_open();
        self.tabs.navigating.remove(&self.editor.entity_id());
        if !self.file.is_text() {
            return;
        }
        if !choose && self.file.path.is_some() {
            self.write(None, next, w, cx);
            return;
        }
        let base = self
            .file
            .base()
            .or_else(|| self.explorer.root().map(Path::to_owned))
            .or_else(std::env::home_dir)
            .unwrap_or_default();
        let response = cx.prompt_for_new_path(&base, Some(&self.current_name()));
        self.busy = true;
        cx.spawn_in(w, async move |app, cx| {
            let result = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                match result {
                    Ok(Ok(Some(path))) => app.write(Some(path), next, w, cx),
                    Ok(Err(error)) => {
                        Self::error("Couldn’t open the save dialog", &error.to_string(), w, cx)
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }
    fn write(
        &mut self,
        path: Option<PathBuf>,
        next: Option<Next>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.publish_views(self.editor.entity_id(), w, cx);
        if self.tab_importing(self.editor.entity_id(), cx) {
            Self::error(
                "Couldn’t save the note",
                "A file is still being imported. Save again when it appears.",
                w,
                cx,
            );
            return;
        }
        let input = &self.editor.read(cx).input;
        if input.marked().is_some() {
            Self::error(
                "Finish composing the text first",
                "Confirm the current input before saving.",
                w,
                cx,
            );
            return;
        }
        if let Some(dest) = path.as_ref()
            && let Ok(canonical) = disk::path_for_write(dest)
            && self
                .tabs
                .find(&canonical)
                .is_some_and(|id| self.tab_file(id).id != self.file.id)
        {
            Self::error(
                "That file is open in another tab",
                "Switch to that tab or choose a different name.",
                w,
                cx,
            );
            return;
        }
        let new_path = path.is_some() || !self.file.existed;
        let original = self.file.existed
            && path.as_deref().is_none_or(|dest| {
                disk::path_for_write(dest).is_ok_and(|p| self.file.path.as_ref() == Some(&p))
            });
        for attempt in 0..=1 {
            let note = self.editor.read(cx).input.session.snapshot();
            let result = self.file.save_with(&note, path.clone(), |target| {
                self.editor.read(cx).save_attachments(target)
            });
            let Err(error) = result else {
                self.did_save(new_path, next, w, cx);
                return;
            };
            // The watcher may be behind an explicit Save. Reconcile once,
            // then use the normal guarded write against the new baseline.
            if original && error.kind() == std::io::ErrorKind::AlreadyExists {
                if attempt == 0 && self.reconcile_on_save(w, cx) {
                    continue;
                }
                // An explicit Save doubles as the keyboard route to Review.
                // A failed Save during close or navigation cancels that action.
                if next.is_none() && !self.tasks.shown {
                    self.review_changes(w, cx);
                    if self.busy {
                        return;
                    }
                }
                let path = self.file.path.clone();
                self.check_documents(false, |p| Some(p) == path.as_deref(), w, cx);
            }
            self.chrome.errors.insert(self.file.id, error.to_string());
            cx.notify();
            Self::error("Couldn’t save the note", &error.to_string(), w, cx);
            return;
        }
    }

    fn did_save(
        &mut self,
        new_path: bool,
        next: Option<Next>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chrome.errors.remove(&self.file.id);
        self.dirty = false;
        self.publish_file(self.editor.entity_id(), w, cx);
        self.flush_workspace(&self.workspace_focus(), cx);
        self.autosave.cancel(self.file.id);
        self.finish_task_save(
            self.editor.entity_id(),
            self.explorer.current.clone(),
            new_path,
            w,
            cx,
        );
        self.editor.update(cx, |e, cx| {
            e.input.session.close_history_group();
            e.set_note_path(self.file.path.as_deref(), cx)
        });
        self.show_document(w, cx);
        if let Some(path) = &self.file.path {
            self.explorer.saved_identity(path);
        }
        if new_path {
            self.sync_explorer(true, w, cx);
        } else if self.explorer.root().is_some() {
            // An atomic save replaces the file identity used by explorer actions.
            self.rescan(false, w, cx);
        }
        if self.tasks.shown {
            self.focus_tasks(w, cx);
        }
        if new_path {
            self.refresh_tasks(w, cx);
        }
        if let Some(next) = next {
            self.apply(next, w, cx)
        }
    }
}

impl Render for AppView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_task_window(w, cx);
        if self.tasks.shown {
            self.tabs.board = true;
        }
        self.prepare_chrome(w, cx);
        let focused = self.chrome.focused();
        let task_window = self.tasks.floating();
        self.editor.update(cx, |editor, _| {
            editor.set_host_handles_escape(focused || task_window || self.chrome.shortcut_card);
            editor.set_details_visible(!focused);
        });
        self.request_counts(cx);
        self.prepare_inspector(w, cx);
        self.prepare_calendar(w, cx);
        self.prepare_keyboard(w, cx);
        self.prepare_selection_actions(w, cx);
        self.workspace(w, cx)
    }
}

impl AppView {
    fn open_from_finder(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.modal() || self.chrome.export_open() {
            return;
        }
        if path.is_dir() {
            self.choose_folder(path, w, cx);
        } else {
            self.transition(Next::Open(path), w, cx);
        }
    }
}

fn help() -> &'static str {
    "obim-editor [--empty | --demo | path.md | path.txt | path.pdf | folder | --folder <directory>]
Browse a folder or start with a document. With no arguments, restore the last workspace, its tabs and local drafts or show an editable sample.

Cmd-, opens Settings. Shortcuts below use the default bindings.
Cmd-Option-O switches workspaces. Cmd-Shift-O opens a folder with the current tabs.
Cmd-O opens a file. Cmd-Option-E toggles Files. Cmd-P searches paths and note contents.
Cmd-Shift-P opens Commands. Cmd-/ or Cmd-Shift-/ shows keyboard shortcuts.
Cmd-= or Cmd-+ zooms in, Cmd-- zooms out and Cmd-0 resets the workspace zoom.
When a PDF is focused those keys adjust its content zoom instead.
Cmd-Shift-F toggles focus mode. Press Escape twice in the editor to exit.
F7 focuses the tab bar. F8 focuses the dividers. Tab cycles, arrows adjust, Escape returns.
Cmd-T opens a tab, Ctrl-Tab switches tabs, Cmd-W closes one. Cmd-Shift-T reopens a closed file.
Cmd-Option-Left and Cmd-Option-Right go back and forward in the current tab.
Click a note title below its tabs or use F2 to rename. Click the parent folder to reveal it.
Cmd-\\ or Option-drag a tab for another view. Each pane keeps its selection and scroll position.
Drag a tab to the side of the editor to split or into another pane to merge. Drag the divider to resize.

Cmd-Option-K inserts a Knap template. Ctrl-Cmd-N creates a note from a template.
Cmd-N creates a Markdown note, Cmd-Shift-N a folder, Cmd-Option-N an untitled draft.
File > Daily Notes > Open Today’s Note opens a day. Choose Create daily note to create a missing file.
Option-Return in Files or Quick Open opens a note or PDF in another tab.
PDFs support highlights and comments. Cmd-F searches. Page Up and Page Down step through pages.
Click a PDF’s Notes button to expand its notes. Hover a companion tab to preview the PDF.
In Files, F2 renames, Cmd-D duplicates and Cmd-Backspace asks to use Trash.
Cmd-Option-I toggles the inspector. Ctrl-Cmd-I focuses its tabs.
View > Calendar or C on the Task Board shows the Calendar widget. Arrows select dates.
Drag widgets between headers or to an edge to split. Ctrl-Shift-Arrows move focused widgets.
Cmd-Option-T toggles Task Board. Ctrl-Cmd-T creates a task. Ctrl-Cmd-/ toggles Markdown source.
Ctrl-Cmd-Shift-T inserts a Markdown table.
Cmd-R checks open files. Cmd-S saves or opens Review if edits conflict.
Choose Keep Draft on quit. File > Recover Drafts finds drafts from earlier launches."
}

pub fn run() {
    let mut args = std::env::args_os()
        .skip(1)
        .filter(|s| !s.to_string_lossy().starts_with("-psn_"));
    let arg = args.next();
    if arg.as_deref().is_some_and(|s| s == "--render-knap") {
        // A renderer never starts the application, restores a workspace or opens a window.
        return knap::worker();
    }
    #[cfg(feature = "markdown-check")]
    if arg
        .as_deref()
        .is_some_and(|s| s == "--explorer-watch-check")
    {
        explorer::check::watch();
        return;
    }
    #[cfg(feature = "markdown-check")]
    if arg.as_deref().is_some_and(|s| s == "--canvas-check") {
        canvas::check::run(args.next().map(PathBuf::from));
        return;
    }
    #[cfg(feature = "markdown-check")]
    if arg.as_deref().is_some_and(|s| s == "--pdf-check") {
        pdf::check::run(args.next().map(PathBuf::from));
        return;
    }
    #[cfg(feature = "markdown-check")]
    if arg.as_deref().is_some_and(|s| s == "--editor-check") {
        let output = args.next().map(PathBuf::from);
        explorer::check::editor::run(output.clone());
        obim_native_editor::surface::markdown_check::run_into(
            output.map(|dir| dir.join("editor.png")),
        );
        return;
    }
    #[cfg(feature = "markdown-check")]
    if arg.as_deref().is_some_and(|s| s == "--details-check") {
        properties::check::run(args.next().map(PathBuf::from));
        return;
    }
    #[cfg(feature = "markdown-check")]
    if arg.as_deref().is_some_and(|s| s == "--inspector-check") {
        inspector::check::run(args.next().map(PathBuf::from));
        return;
    }
    #[cfg(feature = "markdown-check")]
    if arg.as_deref().is_some_and(|s| s == "--tasks-check") {
        let output = args.next().map(PathBuf::from);
        explorer::check::tasks::run(output.clone());
        calendar::check::run(output);
        return;
    }
    #[cfg(feature = "markdown-check")]
    if arg.as_deref().is_some_and(|s| s == "--explorer-check") {
        explorer::check::run(args.next().map(PathBuf::from));
        return;
    }
    if arg.as_deref().is_some_and(|s| s == "--help" || s == "-h") {
        println!("{}", help());
        return;
    }
    let store = explorer::Store::native();
    let layout = store.layout();
    let folder = match arg.as_deref() {
        None => layout.folder.clone(),
        Some(s) if s == "--folder" => match args.next() {
            Some(path) if Path::new(&path).is_dir() => Some(PathBuf::from(path)),
            _ => {
                eprintln!("Use --folder with an existing directory.");
                std::process::exit(2)
            }
        },
        Some(s) if !s.to_string_lossy().starts_with("--") && Path::new(s).is_dir() => {
            Some(PathBuf::from(s))
        }
        _ => None,
    };
    let collapsed = arg.is_none() && !layout.shown;
    let show_explorer = !collapsed && (folder.is_some() || arg.is_none());
    let initial = match arg.as_deref() {
        _ if folder.is_some() => Document::blank(),
        None => Document::sample(),
        Some(s) if s == "--empty" => Document::blank(),
        Some(s) if s == "--demo" => Document::sample(),
        Some(s) if s.to_string_lossy().starts_with("--") => {
            eprintln!(
                "Unknown option {}. Use --help for usage.",
                s.to_string_lossy()
            );
            std::process::exit(2)
        }
        Some(path) => match Document::load(std::path::Path::new(path), true) {
            Ok(note) => note,
            Err(error) => {
                eprintln!("Couldn’t open file. {error}");
                std::process::exit(1)
            }
        },
    };
    let app = gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed);
    let incoming = std::rc::Rc::new(std::cell::RefCell::new(
        None::<(WindowHandle<AppView>, AsyncApp)>,
    ));
    let pending = std::rc::Rc::new(std::cell::RefCell::new(None::<PathBuf>));
    let (active, queued) = (incoming.clone(), pending.clone());
    app.on_open_urls(move |urls| {
        let Some(raw) = urls
            .iter()
            .find_map(|s| s.strip_prefix("file://").filter(|p| p.starts_with('/')))
        else {
            return;
        };
        let Ok(path) = percent_encoding::percent_decode_str(raw).decode_utf8() else {
            return;
        };
        let path = PathBuf::from(path.as_ref());
        if let Some((handle, cx)) = active.borrow().as_ref() {
            let handle = *handle;
            cx.spawn(async move |cx| {
                let _ = handle.update(cx, |app, w, cx| app.open_from_finder(path, w, cx));
            })
            .detach();
        } else {
            queued.replace(Some(path));
        }
    });
    app.run(move |cx| {
        cx.set_reduce_motion(chrome::system_reduce_motion());
        PlainTextEditor::enable_native_paste(cx);
        menus::install(cx);
        let viewport = Bounds::centered(
            None,
            size(px(if show_explorer { 1180. } else { 920. }), px(790.)),
            cx,
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(viewport)),
            window_min_size: Some(size(px(330.), px(220.))),
            ..Default::default()
        };
        let handle = cx
            .open_window(options, |w, cx| {
                cx.new(|cx| {
                    let mut app = AppView::new(initial, w, cx);
                    app.inspector.settings = store.inspector();
                    app.load_preferences(&store, w, cx);
                    app.start_decisions(cx);
                    app.calendar.load(&store);
                    app.explorer.configure(store, &layout);
                    app.monitor_other_files(w, cx);
                    app.explorer.shown = show_explorer;
                    if let Some(folder) = folder {
                        app.choose_folder(folder, w, cx);
                        if collapsed {
                            app.explorer.shown = false;
                            app.return_to_editor(w, cx);
                        }
                    } else if arg.is_none() {
                        app.tabs.persistence.standalone = true;
                        if let Some(launch) = app.launch_token(cx) {
                            app.restore_workspace(launch, w, cx);
                        }
                    }
                    app
                })
            })
            .expect("open editor");
        incoming.replace(Some((handle, cx.to_async())));
        if let Some(path) = pending.take() {
            let _ = handle.update(cx, |app, w, cx| app.open_from_finder(path, w, cx));
        }
        cx.activate(true);
    });
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests {
    use super::{AppView, Document, menus};
    use gpui::{TestAppContext, TestDispatcher, px, size};
    use std::{fs, sync::Arc};

    #[test]
    fn a_local_link_respects_current_edits_and_rechecks_after_the_save_prompt() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("notes");
        fs::create_dir(&base).unwrap();
        let source = base.join("Draft.md");
        let chapter = base.join("Chapter.md");
        let note = "Start\n\n[[Chapter#tasks-1|See tasks]]\n\n[Here](Draft.md#local)\n\n# Local";
        let target = "# Tasks\n\nNone\n\n# Tasks\n\nRead";
        fs::write(&source, note).unwrap();
        fs::write(&chapter, target).unwrap();
        let mut cx = TestAppContext::build_with_text_system(
            TestDispatcher::new(1),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        cx.update(menus::install);
        let win = cx.open_window(size(px(680.), px(480.)), |w, cx| {
            AppView::new(Document::load(&source, false).unwrap(), w, cx)
        });
        let frame = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            gpui::AnyWindowHandle::from(win)
                .update(cx, |_, w, cx| w.draw(cx).clear(cx))
                .unwrap();
            cx.run_until_parked();
        };
        let keys = |cx: &mut TestAppContext, text: &str| {
            cx.simulate_keystrokes(win.into(), text);
            frame(cx);
        };
        let current = |cx: &mut TestAppContext| {
            win.update(cx, |app, _, cx| {
                let input = &app.editor.read(cx).input;
                (
                    input.text(),
                    input.session.selection().head.offset.0,
                    app.changed(cx),
                )
            })
            .unwrap()
        };
        frame(&mut cx);
        keys(&mut cx, "x");
        let edited = format!("x{note}");
        keys(&mut cx, "f6 tab enter");
        assert!(!cx.has_pending_prompt());
        assert_eq!(
            current(&mut cx),
            (edited.clone(), edited.rfind("Local").unwrap(), true)
        );
        keys(&mut cx, "f6 enter");
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        frame(&mut cx);
        assert_eq!(current(&mut cx).0, edited);
        assert_eq!(fs::read_to_string(&source).unwrap(), note);
        #[cfg(unix)]
        {
            keys(&mut cx, "f6 enter");
            assert!(cx.has_pending_prompt());
            let outside = temp.path().join("Outside.md");
            fs::write(&outside, "Never show this file").unwrap();
            let backup = base.join("backup.md");
            fs::rename(&chapter, &backup).unwrap();
            std::os::unix::fs::symlink(outside, &chapter).unwrap();
            cx.simulate_prompt_answer("Discard");
            frame(&mut cx);
            assert!(cx.has_pending_prompt());
            cx.simulate_prompt_answer("OK");
            frame(&mut cx);
            assert_eq!(current(&mut cx).0, edited);
            fs::rename(backup, &chapter).unwrap();
        }
        keys(&mut cx, "f6 enter");
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Save");
        frame(&mut cx);
        assert_eq!(fs::read_to_string(&source).unwrap(), edited);
        assert_eq!(
            current(&mut cx),
            (target.into(), target.rfind("Tasks").unwrap(), false)
        );
        keys(&mut cx, "cmd-z");
        assert_eq!(current(&mut cx).0, target);
        cx.quit();
    }

    #[test]
    fn one_note_menu_shortcuts_and_dirty_transitions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draft.md");
        let other = dir.path().join("other.md");
        fs::write(&other, "# Café\r\n").unwrap();
        let mut cx = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        cx.update(menus::install);
        let win = cx.open_window(size(px(810.), px(640.)), |w, cx| {
            AppView::new(Document::sample(), w, cx)
        });
        let frame = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            gpui::AnyWindowHandle::from(win)
                .update(cx, |_, w, cx| w.draw(cx).clear(cx))
                .unwrap();
            cx.run_until_parked();
        };
        let text = |cx: &mut TestAppContext| {
            win.update(cx, |app, _, cx| app.editor.read(cx).input.text())
                .unwrap()
        };
        let key = |cx: &mut TestAppContext, k: &str| {
            cx.simulate_keystrokes(win.into(), k);
            frame(cx);
        };
        frame(&mut cx);
        key(&mut cx, "cmd-n");
        assert_eq!(text(&mut cx), "");
        key(&mut cx, "a b c cmd-a cmd-b");
        assert_eq!(text(&mut cx), "**abc**");
        key(&mut cx, "cmd-z");
        assert_eq!(text(&mut cx), "abc");
        key(&mut cx, "right enter a b c cmd-d cmd-d cmd-b");
        assert_eq!(text(&mut cx), "**abc**\n**abc**");
        key(&mut cx, "cmd-z x");
        assert_eq!(text(&mut cx), "x\nx");
        key(&mut cx, "cmd-z escape right ctrl-alt-up y");
        assert_eq!(text(&mut cx), "abcy\nabcy");
        key(&mut cx, "cmd-a a b c");
        assert_eq!(text(&mut cx), "abc");
        key(&mut cx, "cmd-s");
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        frame(&mut cx);
        assert_eq!(fs::read_to_string(&path).unwrap(), "abc");
        key(&mut cx, "cmd-a x cmd-n");
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        frame(&mut cx);
        assert_eq!(text(&mut cx), "x");
        key(&mut cx, "cmd-o");
        cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
        frame(&mut cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Save");
        frame(&mut cx);
        assert_eq!(fs::read_to_string(&path).unwrap(), "x");
        assert_eq!(text(&mut cx), "# Café\r\n");
        key(&mut cx, "cmd-a y");
        fs::write(&other, "replaced").unwrap();
        key(&mut cx, "cmd-s");
        win.update(&mut cx, |app, _, _| assert!(app.external.reviewing()))
            .unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), "replaced");
        assert_eq!(text(&mut cx), "y");
        key(&mut cx, "escape");
        key(&mut cx, "cmd-q");
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        frame(&mut cx);
        assert_eq!(text(&mut cx), "y");
        let txt = dir.path().join("plain.TXT");
        fs::write(&txt, "- one").unwrap();
        key(&mut cx, "cmd-o");
        cx.simulate_path_prompt_response(|_| Some(vec![txt.clone()]));
        frame(&mut cx);
        cx.simulate_prompt_answer("Discard");
        frame(&mut cx);
        assert_eq!(text(&mut cx), "- one");
        key(&mut cx, "cmd-down enter x");
        assert_eq!(text(&mut cx), "- one\nx");
        key(&mut cx, "cmd-s");
        assert_eq!(fs::read_to_string(&txt).unwrap(), "- one\nx");
        cx.quit();
    }
}
