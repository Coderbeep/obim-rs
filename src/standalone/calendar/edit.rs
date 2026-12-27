//! An editor is independent of the agenda rows. It retains the workspace,
//! authoritative occurrence and revision that were opened, across refreshes.
use super::*;
use history::History;
use obim_native_editor::Edit;
use obim_native_editor::ui::date_input;
use protocol::{Input, Patch, stamp};
use std::borrow::Cow;
use time::{Draft, END, END_TIME, FIELDS, START, START_TIME, TITLE};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Delete,
    Discard,
    Reload,
}

pub(super) struct Confirmation {
    pub kind: Decision,
    pub question: String,
    pub keep: FocusHandle,
    pub accept: FocusHandle,
    previous: Option<FocusHandle>,
    generation: u64,
    draft: Draft,
    offset: Point<Pixels>,
}

pub(super) struct Form {
    pub confirm: Option<Confirmation>,
    folder: Arc<explorer::Folder>,
    pub draft: Draft,
    initial: Draft,
    pub detail: Option<Box<Detail>>,
    pub fields: [Entity<PlainTextEditor>; FIELDS],
    pub actions_open: bool,
    pub picker: Option<(usize, NaiveDate)>,
    pub clock: Option<view::Clock>,
    // Keep an unavailable ID while the chooser is open. Only explicit
    // navigation may select a replacement after a catalog refresh.
    pub destination_focus: Option<String>,
    pub destination_scroll: ScrollHandle,
    pub chooser_bounds: ui::HitBox,
    pub scroll: ScrollHandle,
    pub revealed: std::cell::Cell<Option<(usize, bool)>>,
    _changes: Vec<Subscription>,
    attempt: Uuid,
    pub uncertain: bool,
}

// Keep validated civil dates in ISO form for the bridge. Incomplete edits
// remain exactly as typed until they form a real date.
fn display_value(field: usize, value: &str) -> Cow<'_, str> {
    if matches!(field, START | END)
        && let Some(day) = date_input::input_date(value)
    {
        return Cow::Owned(date_input::display_date(day));
    }
    Cow::Borrowed(value)
}

impl Form {
    pub fn close_choosers(&mut self) {
        self.actions_open = false;
        self.picker = None;
        self.clock = None;
        self.destination_focus = None;
    }

    pub fn choosing(&self) -> bool {
        self.actions_open
            || self.picker.is_some()
            || self.clock.is_some()
            || self.destination_focus.is_some()
    }

    pub fn fields(&self) -> impl Iterator<Item = usize> + '_ {
        (0..FIELDS).filter(|i| !self.draft.all_day || !matches!(*i, START_TIME | END_TIME))
    }

    pub fn held(&self, cx: &App) -> bool {
        self.fields.iter().any(|field| {
            let editor = field.read(cx);
            editor.input.held() || editor.context_menu_open(cx)
        })
    }

    pub fn source(&self) -> Option<&str> {
        self.detail.as_ref().map(|d| d.reference.source_id.as_str())
    }

    pub fn changed(&self) -> bool {
        self.draft.fields != self.initial.fields
            || self.draft.all_day != self.initial.all_day
            || self.draft.calendar_id != self.initial.calendar_id
            || self.draft.chosen != self.initial.chosen
    }

    pub(super) fn sync(&self, cx: &mut Context<AppView>) {
        for (index, field) in self.fields.iter().enumerate() {
            let text = display_value(index, &self.draft.fields[index]);
            if field.read(cx).input.text() == text {
                continue;
            }
            field.update(cx, |editor, cx| {
                let snapshot = editor.input.session.snapshot();
                let edit = Edit::new(0..snapshot.text().len_bytes(), text.as_ref());
                let _ = editor.apply_host_edit(snapshot.revision, edit, cx);
            });
        }
    }

    fn request(&self, delete: bool) -> Result<(Request, Option<Input>), &'static str> {
        let Some(detail) = &self.detail else {
            if delete {
                return Err("There is no event to delete.");
            }
            return Ok((
                Request::Create {
                    input: self.draft.input()?,
                },
                None,
            ));
        };
        let reference = detail.reference.clone();
        let expected_revision = detail.revision.clone().ok_or("This event is view only.")?;
        if !detail.can_edit || detail.event.read_only {
            return Err("This event is view only.");
        }
        if delete {
            return Ok((
                Request::Delete {
                    reference,
                    expected_revision,
                },
                None,
            ));
        }
        let mut input = self.draft.input()?;
        if self.draft.fields[TITLE] == self.initial.fields[TITLE] {
            input.title.clone_from(&detail.event.title);
        }
        let patch = Patch {
            title: (input.title != detail.event.title).then(|| input.title.clone()),
            calendar_id: (input.calendar_id != detail.event.calendar_id)
                .then(|| input.calendar_id.clone()),
            interval: (Some(&input.interval) != detail.interval.as_ref())
                .then(|| input.interval.clone()),
        };
        if patch.title.is_none() && patch.calendar_id.is_none() && patch.interval.is_none() {
            return Err("There are no changes to save.");
        }
        Ok((
            Request::Update {
                reference,
                expected_revision,
                patch,
            },
            Some(input),
        ))
    }
}

impl State {
    pub(super) fn confirming(&self) -> bool {
        self.form().is_some_and(|form| form.confirm.is_some())
    }

    pub(super) fn editable_form(&self) -> bool {
        !self.confirming() && self.editor_authorized()
    }

    pub(super) fn editor_authorized(&self) -> bool {
        !self.saving
            && self.status == Access::Authorized
            && self.prefs.enabled
            && self.prefs.allow_editing
            && self.form().is_some_and(|form| !form.uncertain)
    }

    pub(super) fn form(&self) -> Option<&Form> {
        if let Some(Panel::Editor(form)) = &self.panel {
            Some(form)
        } else {
            None
        }
    }

    pub(super) fn form_mut(&mut self) -> Option<&mut Form> {
        if let Some(Panel::Editor(form)) = &mut self.panel {
            Some(form)
        } else {
            None
        }
    }
}

struct Write {
    provider: Arc<dyn Provider>,
    store: explorer::Store,
    root: Arc<explorer::Folder>,
    request: Request,
    draft: Draft,
    attempt: Uuid,
}

impl Write {
    fn commit(self) -> Result<Reply, Failure> {
        let provider = self.provider.as_ref();
        let interval = match &self.request {
            Request::Create { input } => Some(&input.interval),
            Request::Update { patch, .. } => patch.interval.as_ref(),
            _ => None,
        };
        // Reconfirm the selected wall times against the same Foundation time
        // zone database used by EventKit before dispatch. Preserve subminute
        // precision on unchanged boundaries when editing an existing event.
        if let Some(interval) = interval.filter(|interval| !interval.all_day) {
            for (field, instant) in [(START, &interval.start), (END, &interval.end)] {
                let Some(instant) = instant else {
                    return Err(Failure::before("Missing event time."));
                };
                let result = provider
                    .perform(&Request::ResolveWallTime {
                        day: self.draft.fields[field].clone(),
                        time: self.draft.fields[field + 1].clone(),
                        time_zone: self.draft.zone.clone(),
                    })
                    .map_err(|error| Failure::before(error.message))?;
                if !result.times.is_some_and(|times| {
                    times.iter().any(|time| time.get(..16) == instant.get(..16))
                }) {
                    return Err(Failure::before(
                        "This time is unavailable in the event’s time zone. Review the start and end.",
                    ));
                }
            }
        }
        self.root
            .directory_identity(Path::new(""))
            .map_err(Failure::before)?;
        if let Request::Create { input } = self.request {
            let dir = self
                .store
                .calendar_receipts()
                .ok_or_else(|| Failure::before("A local store is needed to verify new events."))?;
            receipts::create(&dir, &self.root.path, self.attempt, input, provider)
        } else {
            provider.perform(&self.request)
        }
    }
}

impl AppView {
    pub(super) fn reconcile_calendar_access(
        &mut self,
        previous: Access,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.saving {
            return;
        }
        if self.calendar.status != previous
            && let Some(form) = self.calendar.form_mut()
        {
            form.confirm = None;
        }
        if self.calendar.status == Access::Authorized {
            self.calendar.reveal_setting();
            if let Some(form) = self.calendar.form()
                && let Some(id) = &form.destination_focus
                && let Some(index) = self
                    .calendar
                    .writable(form.source())
                    .position(|c| &c.id == id)
            {
                form.destination_scroll.scroll_to_item(index);
            }
            if previous != Access::Authorized
                && let Some(form) = self.calendar.form()
                && !form.uncertain
            {
                w.focus(&form.fields[TITLE].focus_handle(cx), cx);
            }
            return;
        }
        match self.calendar.panel.as_mut() {
            None | Some(Panel::Settings(_)) => {}
            Some(Panel::Editor(form)) if form.changed() || form.uncertain || form.held(cx) => {
                // Preserve local edits and the revision needed to save them.
                // Stop exposing details that aren't part of the user's draft.
                form.close_choosers();
                if let Some(detail) = &mut form.detail {
                    detail.event.location.clear();
                    detail.event.calendar_name.clear();
                }
                if form.uncertain {
                    w.focus(&self.calendar.focus, cx);
                } else {
                    w.focus(&self.calendar.controls.retry, cx);
                }
            }
            _ => self.restore_calendar_focus(w, cx),
        }
    }

    pub(super) fn begin_event(&mut self, cx: &App) -> Option<Arc<explorer::Folder>> {
        if !self.can_change_tab(cx)
            || self.explorer.opening.is_some()
            || !self.calendar_visible()
            || !self.calendar.prefs.enabled
            || self.calendar.status != Access::Authorized
            || self.external.reviewing()
            || self.chrome.sheet_open()
            || self.explorer.picker_open()
        {
            return None;
        }
        let folder = self.explorer.folder.clone()?;
        self.explorer.cancel_open();
        // The focused inspector represents its selected day. A pointer
        // opening an event can arrive while a different pane has focus.
        self.calendar.return_focus = Some(self.inspector.focus.clone());
        self.calendar.edit_error = None;
        self.calendar.edit_generation += 1;
        Some(folder)
    }

    pub(in crate::standalone) fn new_calendar_event(
        &mut self,
        day: NaiveDate,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.calendar.can_add_event() {
            return;
        }
        let calendar = self.calendar.destination().unwrap_or_default();
        if self.calendar_day() == day
            && let Some(folder) = self.begin_event(cx)
        {
            self.calendar.popover.open(view::event_key(day, None));
            self.event_form(folder, Draft::new(day, calendar, Local::now()), None, w, cx);
        }
    }

    pub(super) fn open_event(&mut self, event: Arc<Event>, w: &mut Window, cx: &mut Context<Self>) {
        self.open_event_action(event, false, w, cx);
    }

    pub(super) fn open_event_action(
        &mut self,
        event: Arc<Event>,
        delete: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(event) = self
            .calendar
            .events(self.calendar_day())
            .iter()
            .find(|e| e.same_occurrence(&event) && self.calendar.prefs.visible(&e.calendar_id))
            .cloned()
        else {
            return;
        };
        if delete && !self.calendar.can_delete(&event) {
            return;
        }
        let Some(folder) = self.begin_event(cx) else {
            return;
        };
        let origin = view::event_key(self.calendar_day(), Some(&event));
        self.calendar.popover.open(origin);
        self.load_event_detail(folder, event, delete, w, cx);
    }

    pub(super) fn retry_event_detail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel::Unavailable(event, _)) = &self.calendar.panel else {
            return;
        };
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        if self.calendar.status != Access::Authorized
            || !self.calendar.prefs.enabled
            || !self.calendar.prefs.visible(&event.calendar_id)
            || self.explorer.opening.is_some()
        {
            return;
        }
        let event = event.clone();
        self.calendar.edit_generation += 1;
        self.load_event_detail(folder, event, false, w, cx);
    }

    fn load_event_detail(
        &mut self,
        folder: Arc<explorer::Folder>,
        event: Arc<Event>,
        delete: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.calendar.controls.scroll = ScrollHandle::new();
        self.calendar.panel = Some(Panel::Loading(event.clone()));
        let provider = self.calendar.provider.clone();
        let generation = self.calendar.edit_generation;
        let request = Request::Detail {
            id: event.id.clone(),
            start: stamp(event.start),
        };
        let job = cx
            .background_executor()
            .spawn(async move { provider.perform(&request) });
        w.focus(&self.calendar.focus, cx);
        cx.notify();
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if app.calendar.edit_generation != generation {
                    return;
                }
                if !app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|f| Arc::ptr_eq(f, &folder))
                    || !app.calendar.prefs.enabled
                    || app.calendar.status != Access::Authorized
                    || !app.calendar.prefs.visible(&event.calendar_id)
                {
                    app.restore_calendar_focus(w, cx);
                    return;
                }
                let detail = match result {
                    Ok(reply) => reply.detail,
                    Err(error) => {
                        app.calendar.panel = Some(Panel::Unavailable(event, error.message));
                        w.focus(&app.calendar.controls.retry, cx);
                        // Detail failures can be the first signal of revocation.
                        app.refresh_calendar(cx);
                        return;
                    }
                };
                let Some(detail) = detail.filter(|d| {
                    d.event.id == event.id
                        && d.event.calendar_id == event.calendar_id
                        && (!delete || d.event.start == event.start)
                }) else {
                    app.restore_calendar_focus(w, cx);
                    app.refresh_calendar(cx);
                    return;
                };
                let reason = if !app.calendar.prefs.allow_editing {
                    Some("Editing is off in Settings → Integrations.".to_owned())
                } else if detail.event.read_only
                    || !detail.can_edit
                    || detail.revision.is_none()
                    || !app
                        .calendar
                        .writable(Some(&detail.reference.source_id))
                        .any(|c| c.id == detail.event.calendar_id)
                {
                    Some(
                        detail
                            .read_only_reason
                            .clone()
                            .unwrap_or_else(|| "This event is view only.".into()),
                    )
                } else {
                    None
                };
                let remembered = history::previous(&app.explorer.store, &detail);
                let draft = Draft::for_event(&detail, remembered.as_ref());
                if let (None, Some(draft)) = (&reason, draft) {
                    app.event_form(folder, draft, Some(detail), w, cx);
                    if delete {
                        app.confirm_event_delete(w, cx);
                    }
                } else {
                    let zone = detail
                        .interval
                        .and_then(|interval| interval.time_zone)
                        .unwrap_or(detail.reference.display_time_zone);
                    app.calendar.panel = Some(Panel::ReadOnly(
                        Arc::new(detail.event),
                        reason.unwrap_or_else(|| "Edit the event time in Apple Calendar.".into()),
                        zone,
                    ));
                    w.focus(&app.calendar.controls.close, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn event_form(
        &mut self,
        folder: Arc<explorer::Folder>,
        draft: Draft,
        detail: Option<Box<Detail>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let labels = [
            "Event title",
            "Start date",
            "Start time",
            "End date",
            "End time",
        ];
        let mut changes = vec![];
        let fields: [Entity<PlainTextEditor>; FIELDS] = std::array::from_fn(|i| {
            let field = cx.new(|cx| {
                let hint = match i {
                    START | END => "DD-MM-YYYY",
                    START_TIME | END_TIME => "HH:MM",
                    _ => labels[i],
                };
                let editor = PlainTextEditor::single_line(
                    &display_value(i, &draft.fields[i]),
                    labels[i],
                    hint,
                    self.dark,
                    w,
                    cx,
                );
                match i {
                    START | END => editor.with_field_assist(date_input::assistant()),
                    START_TIME | END_TIME => editor.with_field_assist(time::assist_time),
                    _ => editor,
                }
            });
            changes.push(cx.observe(&field, move |app, field, cx| {
                if field.read(cx).input.marked().is_some() || !app.calendar.editable_form() {
                    return;
                }
                let Some(form) = app.calendar.form_mut() else {
                    return;
                };
                let mut value = field.read(cx).input.text();
                if matches!(i, START | END)
                    && let Some(day) = date_input::input_date(&value)
                {
                    value = day.to_string();
                }
                if field != form.fields[i] || form.draft.fields[i] == value {
                    return;
                }
                form.draft.change(i, value);
                form.sync(cx);
                app.calendar.edit_error = None;
                cx.notify();
            }));
            field
        });
        fields[TITLE].update(cx, |e, cx| e.focus(w, cx));
        self.calendar.panel = Some(Panel::Editor(Box::new(Form {
            confirm: None,
            folder,
            initial: draft.clone(),
            draft,
            detail,
            fields,
            actions_open: false,
            picker: None,
            clock: None,
            destination_focus: None,
            destination_scroll: ScrollHandle::new(),
            chooser_bounds: Default::default(),
            scroll: ScrollHandle::new(),
            revealed: Default::default(),
            _changes: changes,
            attempt: Uuid::new_v4(),
            uncertain: false,
        })));
        cx.notify();
    }

    pub(super) fn close_calendar_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.leave_calendar_panel(false, w, cx);
    }

    pub(super) fn review_uncertain_create(
        &mut self,
        generation: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only a dispatched creation has a durable attempt to review.
        // The confirmation may have been lost even if the event exists.
        if self.calendar.saving
            || self.calendar.edit_generation != generation
            || !self.calendar.enabled()
            || !self.calendar_visible()
            || self.explorer.opening.is_some()
            || self.explorer.switching()
            || self.calendar.form().is_none_or(|form| {
                !form.uncertain
                    || form.detail.is_some()
                    || self
                        .explorer
                        .folder
                        .as_ref()
                        .is_none_or(|root| !Arc::ptr_eq(root, &form.folder))
            })
        {
            return;
        }
        self.restore_calendar_focus(w, cx);
        self.review_event_saves(w, cx);
    }

    pub(super) fn reload_current_event(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.can_reload_event(cx) {
            self.leave_calendar_panel(true, w, cx);
        }
    }

    pub(super) fn can_reload_event(&self, cx: &App) -> bool {
        !self.busy
            && self.calendar.editable_form()
            && self.calendar.edit_error.is_some()
            && self.explorer.opening.is_none()
            && self.calendar.form().is_some_and(|form| {
                !form.held(cx)
                    && !form.choosing()
                    && self
                        .explorer
                        .folder
                        .as_ref()
                        .is_some_and(|root| Arc::ptr_eq(root, &form.folder))
                    && form
                        .detail
                        .as_ref()
                        .is_some_and(|d| self.calendar.prefs.visible(&d.event.calendar_id))
            })
    }

    fn leave_calendar_panel(&mut self, reload: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.saving || self.calendar.confirming() {
            return;
        }
        if let Some(form) = self.calendar.form()
            && form.changed()
            && !form.uncertain
        {
            self.request_event_confirmation(
                if reload {
                    Decision::Reload
                } else {
                    Decision::Discard
                },
                w,
                cx,
            );
            return;
        }
        self.finish_calendar_exit(reload, w, cx);
    }

    fn finish_calendar_exit(&mut self, reload: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !reload {
            self.restore_calendar_focus(w, cx);
            return;
        }
        // Recheck identity and permission after the confirmation. The new
        // read must never repeat an earlier edit or delete request.
        if self.can_reload_event(cx)
            && let Some(form) = self.calendar.form()
            && let Some(detail) = &form.detail
        {
            let event = Arc::new(detail.event.clone());
            let folder = form.folder.clone();
            self.calendar.edit_generation += 1;
            self.calendar.edit_error = None;
            self.load_event_detail(folder, event, false, w, cx);
        }
    }

    pub(super) fn confirm_event_delete(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.calendar.editable_form()
            || self
                .calendar
                .form()
                .is_none_or(|f| f.held(cx) || f.choosing())
        {
            return;
        }
        self.request_event_confirmation(Decision::Delete, w, cx);
    }

    fn request_event_confirmation(
        &mut self,
        kind: Decision,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let generation = self.calendar.edit_generation;
        let more = self.calendar.controls.more.clone();
        let Some(form) = self.calendar.form_mut() else {
            return;
        };
        if form.confirm.is_some() || form.uncertain || form.held(cx) {
            return;
        }
        let (question, previous) = match kind {
            Decision::Delete => {
                let Some(detail) = &form.detail else {
                    return;
                };
                (
                    format!(
                        "Delete “{}” from {} on {}? This removes the event on all synced devices.",
                        detail.event.name(),
                        detail.event.calendar_name,
                        display_value(START, &form.initial.fields[START])
                    ),
                    Some(more),
                )
            }
            Decision::Reload => (
                "Discard your changes and reload the current event from Apple Calendar?".into(),
                w.focused(cx),
            ),
            Decision::Discard => ("Discard your unsaved changes?".into(), w.focused(cx)),
        };
        form.close_choosers();
        let keep = cx.focus_handle();
        w.focus(&keep, cx);
        form.confirm = Some(Confirmation {
            keep,
            accept: cx.focus_handle(),
            kind,
            question,
            previous,
            draft: form.draft.clone(),
            generation,
            offset: form.scroll.offset(),
        });
        form.scroll.scroll_to_bottom();
        cx.notify();
    }

    pub(super) fn answer_event_confirmation(
        &mut self,
        owner: &FocusHandle,
        accept: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let generation = self.calendar.edit_generation;
        let Some(form) = self.calendar.form_mut() else {
            return;
        };
        // A delayed press must never confirm another event or a later request
        // on the same form. Each question owns a fresh pair of focus handles.
        let Some(pending) = form.confirm.take_if(|asked| &asked.keep == owner) else {
            return;
        };
        let current = generation == pending.generation
            && form.draft == pending.draft
            && !form.uncertain
            && !form.held(cx);
        form.scroll.set_offset(pending.offset);
        form.revealed.set(None);
        let target = pending
            .previous
            .unwrap_or_else(|| form.fields[TITLE].focus_handle(cx));
        w.focus(&target, cx);
        cx.notify();
        if !accept || !current || self.calendar.saving || self.busy {
            return;
        }
        match pending.kind {
            Decision::Delete => self.save_event(true, w, cx),
            Decision::Reload => self.finish_calendar_exit(true, w, cx),
            Decision::Discard => self.finish_calendar_exit(false, w, cx),
        }
    }

    fn plan_event(&self, delete: bool) -> Result<(Write, Option<History>), String> {
        let form = self.calendar.form().ok_or("No event selected.")?;
        let root = self
            .explorer
            .folder
            .as_ref()
            .filter(|f| self.explorer.opening.is_none() && Arc::ptr_eq(&form.folder, f))
            .ok_or("The workspace has changed. Reopen this event.")?;
        let writable = |id: &str| self.calendar.writable(form.source()).any(|c| c.id == id);
        if form.draft.calendar_id.is_empty() {
            return Err("Choose a visible, writable calendar for this event.".into());
        }
        if form.uncertain
            || form.detail.is_some() && !writable(&form.initial.calendar_id)
            || !writable(&form.draft.calendar_id)
        {
            return Err(
                "Calendar editing is unavailable. Reopen the event or check its calendar.".into(),
            );
        }
        let (request, changed) = form.request(delete)?;
        let store = self.explorer.store.clone();
        let history = if let Some(detail) = &form.detail {
            History::prepare(&store, detail, changed.as_ref())
                .map_err(|e| format!("Couldn’t remember the event times. {e}"))?
        } else {
            None
        };
        Ok((
            Write {
                provider: self.calendar.provider.clone(),
                store,
                root: root.clone(),
                request,
                draft: form.draft.clone(),
                attempt: form.attempt,
            },
            history,
        ))
    }

    pub(super) fn save_event(&mut self, delete: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || !self.calendar.editable_form()
            || self
                .calendar
                .form()
                .is_none_or(|f| f.held(cx) || f.choosing())
        {
            return;
        }
        let (plan, history) = match self.plan_event(delete) {
            Ok(plan) => plan,
            Err(error) => {
                self.calendar.edit_error = Some(error);
                cx.notify();
                return;
            }
        };
        self.calendar.edit_error = None;
        self.calendar.saving = true;
        self.busy = true;
        w.focus(&self.calendar.focus, cx);
        cx.notify();
        let job = cx.background_executor().spawn(async move { plan.commit() });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                app.calendar.saving = false;
                if let Some(history) = history
                    && !result.as_ref().is_err_and(|e| e.uncertain)
                    && let Err(error) = history.finish(&app.explorer.store, result.is_ok())
                {
                    Self::error(
                        "Couldn’t update Calendar time history",
                        &error.to_string(),
                        w,
                        cx,
                    );
                }
                match result {
                    Ok(_) => app.restore_calendar_focus(w, cx),
                    Err(error) => {
                        if let Some(form) = app.calendar.form_mut() {
                            form.uncertain = error.uncertain;
                            if !form.uncertain {
                                w.focus(&form.fields[TITLE].focus_handle(cx), cx);
                            }
                        }
                        app.calendar.edit_error = Some(error.message);
                        app.reconcile_calendar_access(app.calendar.status, w, cx);
                    }
                }
                app.refresh_calendar(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
