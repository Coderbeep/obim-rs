//! Optional EventKit integration for the existing Calendar inspector. All
//! provider calls go through a background adapter, never through Markdown.
mod bridge;
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod edit;
mod history;
mod integrations;
mod protocol;
mod receipts;
#[cfg(all(test, feature = "markdown-check"))]
mod tests;
mod time;
mod view;

use super::*;
use bridge::{Native, Provider};
use chrono::{Local, NaiveDate};
use edit::Form;
use integrations::OptionAction;
pub(super) use integrations::{CalendarSetting, Picker};
use protocol::{Access, Calendar, Detail, Event, Failure, Reply, Request};
use serde::{Deserialize, Serialize};
use time::{Range, Rows};

pub(in crate::standalone) const AGENDA_PAGE: usize = 6;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Preferences {
    enabled: bool,
    allow_editing: bool,
    visible_calendar_ids: Option<Vec<String>>,
    default_calendar_id: Option<String>,
    show_month_dots: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_editing: false,
            visible_calendar_ids: None,
            default_calendar_id: None,
            show_month_dots: true,
        }
    }
}

impl Preferences {
    fn visible(&self, id: &str) -> bool {
        self.visible_calendar_ids
            .as_ref()
            .is_none_or(|ids| ids.iter().any(|key| key == id))
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    workspace: Option<PathBuf>,
    range: Option<Range>,
    calendars: Option<Vec<String>>,
    zone: String,
}

enum Panel {
    Settings(Picker),
    Options(Box<view::EventMenu>),
    Loading(Arc<Event>),
    Unavailable(Arc<Event>, String),
    ReadOnly(Arc<Event>, String, String),
    Editor(Box<Form>),
}

// Keep the occurrence captured when the day menu opened. A provider refresh
// may reuse an ID on a different calendar or at a different start time.
#[derive(Clone)]
pub(super) struct DayEvent(Arc<Event>);

pub(super) struct State {
    prefs: Preferences,
    prefs_error: Option<String>,
    receipts_error: Option<String>,
    provider: Arc<dyn Provider>,
    status: Access,
    calendars: Vec<Calendar>,
    system_default: Option<String>,
    key: Option<Key>,
    rows: Rows,
    error: Option<String>,
    watch_error: Option<String>,
    generation: u64,
    read_owner: Option<Arc<()>>,
    loading: bool,
    connecting: bool,
    watch: Option<Task<()>>,
    refresh: bool,
    panel: Option<Panel>,
    popover: view::Popover,
    events_anchor: obim_native_editor::ui::context_menu::MenuTrigger,
    return_focus: Option<FocusHandle>,
    focus: FocusHandle,
    controls: view::EventControls,
    selection: OptionAction,
    settings_scroll: ScrollHandle,
    pending: Vec<receipts::Receipt>,
    saving: bool,
    edit_generation: u64,
    edit_error: Option<String>,
    page: Option<(NaiveDate, usize)>,
}

impl State {
    pub fn new(cx: &App) -> Self {
        Self {
            prefs: Preferences::default(),
            prefs_error: None,
            receipts_error: None,
            provider: Arc::new(Native),
            status: Access::Unchecked,
            calendars: vec![],
            system_default: None,
            key: None,
            rows: Rows::new(),
            error: None,
            watch_error: None,
            generation: 0,
            read_owner: None,
            loading: false,
            connecting: false,
            watch: None,
            refresh: false,
            panel: None,
            popover: Default::default(),
            events_anchor: Default::default(),
            return_focus: None,
            focus: cx.focus_handle(),
            controls: view::EventControls::new(cx),
            selection: OptionAction::Enabled,
            settings_scroll: ScrollHandle::new(),
            pending: vec![],
            saving: false,
            edit_generation: 0,
            edit_error: None,
            page: None,
        }
    }

    pub fn load(&mut self, store: &explorer::Store) {
        // An unreadable preference file must not turn a restricted calendar
        // selection into the default “all” on the next toggle.
        match store.load_checked("apple-calendar.json") {
            Ok(prefs) => {
                self.prefs = prefs;
                self.prefs_error = None;
            }
            Err(error) => {
                self.prefs = Preferences::default();
                self.prefs_error =
                    Some(format!("Calendar preferences could not be loaded. {error}"));
            }
        }
    }

    pub fn enabled(&self) -> bool {
        self.prefs.enabled
    }

    fn no_calendars(&self) -> bool {
        self.prefs
            .visible_calendar_ids
            .as_ref()
            .is_some_and(Vec::is_empty)
    }

    // An account may disappear after its identifiers have been saved.
    // Keep refreshing the catalog so a returning account remains visible.
    fn needs_calendar_choice(&self) -> bool {
        self.no_calendars()
            || (self.status == Access::Authorized
                && !self.loading
                && self.error.is_none()
                && self.watch_error.is_none()
                && self.prefs.visible_calendar_ids.is_some()
                && !self
                    .calendars
                    .iter()
                    .any(|calendar| self.prefs.visible(&calendar.id)))
    }

    // Keep this slot reserved for events while macOS checks access. Do not
    // swap a task button under the pointer when the calendar is unavailable.
    pub(in crate::standalone) fn event_primary(&self) -> bool {
        self.enabled() && self.prefs.allow_editing && !self.no_calendars()
    }

    pub fn modal(&self) -> bool {
        self.panel.is_some()
    }

    fn writable(&self, source: Option<&str>) -> impl Iterator<Item = &Calendar> {
        self.calendars.iter().filter(move |calendar| {
            self.prefs.enabled
                && self.prefs.allow_editing
                && self.status == Access::Authorized
                && self.prefs.visible(&calendar.id)
                && !calendar.read_only
                && source.is_none_or(|id| id == calendar.source_id)
        })
    }

    fn preferred_id(&self) -> Option<&str> {
        self.prefs
            .default_calendar_id
            .as_deref()
            .or(self.system_default.as_deref())
    }

    fn destination(&self) -> Option<String> {
        // A hidden or unavailable default is not permission to write to a
        // different account. The user must choose the destination explicitly.
        let preferred = self.preferred_id()?;
        self.writable(None)
            .find(|item| item.id == preferred)
            .map(|item| item.id.clone())
    }

    fn clear(&mut self) {
        self.watch = None;
        self.watch_error = None;
        self.rows.clear();
        self.calendars.clear();
        self.system_default = None;
        self.key = None;
        self.generation += 1;
        self.read_owner = None;
        self.loading = false;
        self.error = None;
        self.refresh = false;
    }

    fn events(&self, date: NaiveDate) -> &[Arc<Event>] {
        self.rows.get(&date).map_or(&[], Vec::as_slice)
    }

    pub(in crate::standalone) fn event_dots(
        &self,
        date: NaiveDate,
    ) -> impl Iterator<Item = u32> + '_ {
        let rows = if self.prefs.show_month_dots {
            self.events(date)
        } else {
            &[]
        };
        view::month_colors(rows)
    }

    pub(in crate::standalone) fn event_count(&self, date: NaiveDate) -> usize {
        self.events(date).len()
    }

    pub(in crate::standalone) fn month_event_summary(&self, date: NaiveDate) -> Option<String> {
        if !self.enabled() || !self.prefs.show_month_dots || self.status != Access::Authorized {
            return None;
        }
        let events = self.events(date);
        if events.is_empty() {
            return None;
        }
        let mut ids = std::collections::HashSet::new();
        let names = events
            .iter()
            .map(|e| (e.calendar_id.as_str(), e.calendar_name.as_str()))
            .filter(|(id, _)| ids.insert(*id))
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
            .join(", ");
        let noun = if events.len() == 1 { "event" } else { "events" };
        Some(format!("{} {noun}, {names}", events.len()))
    }

    pub(in crate::standalone) fn can_add_event(&self) -> bool {
        self.writable(None).next().is_some() && !self.modal()
    }
}

struct Snapshot {
    status: Access,
    calendars: Vec<Calendar>,
    system_default: Option<String>,
    rows: Rows,
    error: Option<String>,
}

fn read(
    provider: &dyn Provider,
    key: &Key,
    connect: bool,
    active: impl Fn() -> bool,
) -> Result<Snapshot, Failure> {
    // Disabling or hiding the integration during a permission/catalog read
    // must not start another helper process to fetch events.
    let perform = |request: &Request| {
        if active() {
            provider.perform(request)
        } else {
            Err(Failure::before("Calendar request cancelled."))
        }
    };
    let empty = |status| Snapshot {
        status,
        calendars: vec![],
        system_default: None,
        rows: Rows::new(),
        error: None,
    };
    if connect {
        let permission = perform(&Request::Connect)?.status.unwrap_or_default();
        if permission != Access::Authorized {
            let mut denied = empty(permission);
            if permission.can_connect() {
                denied.error = Some("Full access was not granted. Check Calendars in System Settings, then reconnect.".into());
            }
            return Ok(denied);
        }
    }
    let catalog = perform(&Request::Calendars)?;
    let status = catalog.status.unwrap_or_default();
    if status != Access::Authorized {
        return Ok(empty(status));
    }
    let mut snapshot = empty(status);
    snapshot.calendars = catalog.calendars.unwrap_or_default();
    snapshot.calendars.sort_by(|a, b| {
        (&a.source_title, &a.title, &a.id).cmp(&(&b.source_title, &b.title, &b.id))
    });
    snapshot.system_default = catalog.default_calendar_id;
    if let Some(range) = &key.range
        && !key.calendars.as_ref().is_some_and(Vec::is_empty)
    {
        let request = range.query(key.calendars.clone()).ok_or_else(|| {
            Failure::before("This month is outside Apple Calendar’s supported range.")
        })?;
        let mut reply = match perform(&request) {
            Ok(reply) => reply,
            Err(error) => {
                snapshot.error = Some(error.message);
                return Ok(snapshot);
            }
        };
        if reply.status != Some(Access::Authorized) {
            return Ok(empty(reply.status.unwrap_or_default()));
        }
        let mut events = reply.events.take().unwrap_or_default();
        if let Some(ids) = &key.calendars {
            events.retain(|event| ids.contains(&event.calendar_id));
        }
        snapshot.rows = range.rows(events);
    }
    Ok(snapshot)
}

impl AppView {
    pub(in crate::standalone) fn open_day_event(
        &mut self,
        event: DayEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_event(event.0, w, cx);
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn open_calendar_event(
        &mut self,
        date: NaiveDate,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(event) = self.calendar.events(date).iter().find(|e| e.id == id) {
            self.open_day_event(DayEvent(event.clone()), w, cx);
        }
    }

    fn event_range_key(&self) -> Option<Key> {
        let settings = (self.calendar.modal() && !self.calendar.picker_open(Picker::Review))
            || self.integrations_open();
        let active = self.calendar_visible()
            && self.explorer.folder.is_some()
            && self.explorer.opening.is_none()
            && !self.calendar.no_calendars();
        if !self.calendar.prefs.enabled || !(active || settings) {
            return None;
        }
        Some(Key {
            workspace: self.explorer.root().map(Path::to_owned),
            range: active.then(|| Range::month(self.calendar_day())),
            // A visibility change has no effect on a catalog-only read.
            calendars: if active {
                self.calendar.prefs.visible_calendar_ids.clone()
            } else {
                None
            },
            zone: time::system_zone(),
        })
    }

    pub(super) fn prepare_calendar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.calendar.popover.begin_frame();
        let Some(key) = self.event_range_key() else {
            if self.calendar.key.is_some() {
                self.calendar.connecting = false;
                self.calendar.clear();
                self.calendar.status = Access::Unchecked;
                self.refresh_provider_settings(cx);
            }
            return;
        };
        // A passive refresh (including a focus change from the permission
        // prompt) may not supersede an explicit Connect.
        if self.calendar.connecting {
            return;
        }
        if self.calendar.key.as_ref() != Some(&key) {
            self.calendar.rows.clear();
            self.calendar.watch = None;
            self.calendar.watch_error = None;
            self.calendar.page = None;
            // Coalesce rapid month and calendar changes. The worker's
            // completion rechecks the requested range before publishing.
            if self.calendar.loading {
                self.calendar.read_owner = None;
                self.calendar.refresh = true;
            } else {
                self.load_calendar(key, false, w, cx);
            }
        } else if self.calendar.refresh && !self.calendar.loading {
            self.load_calendar(key, false, w, cx);
        }
    }

    pub(super) fn refresh_calendar(&mut self, cx: &mut Context<Self>) {
        if !self.calendar.connecting && self.calendar.prefs.enabled {
            self.calendar.refresh = true;
            self.calendar.watch_error = None;
            cx.notify();
        }
    }

    fn load_calendar(&mut self, key: Key, connect: bool, w: &mut Window, cx: &mut Context<Self>) {
        let calendar = &mut self.calendar;
        calendar.connecting = connect;
        calendar.loading = true;
        calendar.refresh = false;
        calendar.key = Some(key.clone());
        calendar.generation += 1;
        let generation = calendar.generation;
        let owner = Arc::new(());
        let active = Arc::downgrade(&owner);
        calendar.read_owner = Some(owner);
        let provider = calendar.provider.clone();
        let job = cx.background_executor().spawn(async move {
            read(provider.as_ref(), &key, connect, || {
                active.upgrade().is_some()
            })
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let current_key = app.event_range_key();
                let state = &mut app.calendar;
                if state.generation != generation {
                    return;
                }
                state.loading = false;
                state.connecting = false;
                if !state.prefs.enabled {
                    return;
                }
                if state.read_owner.take().is_none() || current_key != state.key {
                    state.refresh = true;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(snapshot) => {
                        let previous = state.status;
                        state.status = snapshot.status;
                        state.calendars = snapshot.calendars;
                        state.system_default = snapshot.system_default;
                        if snapshot.error.is_none() || snapshot.status != Access::Authorized {
                            state.rows = snapshot.rows;
                        }
                        state.error = snapshot.error;
                        if state.status != Access::Authorized {
                            state.watch = None;
                            state.watch_error = None;
                        }
                        app.reconcile_calendar_access(previous, w, cx);
                    }
                    Err(error) => {
                        // Keep a known Connect action if its explicit request
                        // failed. A failed passive access check cannot grant
                        // permission to prompt or select a cached account.
                        // An existing agenda may still show its stale rows.
                        if !connect
                            && (state.status != Access::Authorized
                                || state.key.as_ref().is_none_or(|key| key.range.is_none()))
                        {
                            state.status = Access::Unchecked;
                            state.calendars.clear();
                            state.system_default = None;
                        }
                        state.error = Some(error.message);
                    }
                }
                app.watch_calendar(w, cx);
                app.refresh_provider_settings(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn watch_calendar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.calendar;
        if state.watch.is_some()
            || state.watch_error.is_some()
            || state.status != Access::Authorized
            || !state.key.as_ref().is_some_and(|k| k.range.is_some())
            || state.no_calendars()
        {
            return;
        }
        let provider = state.provider.clone();
        let (tx, rx) = async_channel::bounded(1);
        let job = cx
            .background_executor()
            .spawn(async move { provider.watch(tx) });
        state.watch = Some(cx.spawn_in(w, async move |app, cx| {
            let error = match job.await {
                Err(error) => error,
                Ok(_subscription) => loop {
                    match rx.recv().await {
                        Ok(Ok(())) => {
                            if app.update(cx, |app, cx| app.refresh_calendar(cx)).is_err() {
                                return;
                            }
                        }
                        Ok(Err(message)) => break message,
                        Err(_) => break "Live Calendar updates are unavailable.".into(),
                    }
                },
            };
            let _ = app.update(cx, |app, cx| {
                app.calendar.watch_error = Some(error);
                app.calendar.watch = None;
                app.refresh_provider_settings(cx);
                cx.notify();
            });
        }));
    }

    fn restore_calendar_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let settings = matches!(self.calendar.panel, Some(Panel::Settings(_)));
        self.calendar.panel = None;
        self.calendar.popover.close();
        self.calendar.selection = OptionAction::Enabled;
        self.calendar.edit_error = None;
        self.calendar.edit_generation += 1;
        if settings {
            self.refresh_provider_settings(cx);
        }
        if let Some(handle) = self.calendar.return_focus.take()
            && (settings || self.calendar_visible())
        {
            w.focus(&handle, cx);
        } else {
            self.return_to_editor(w, cx);
        }
        cx.notify();
    }

    pub(super) fn show_calendar_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) || self.external.reviewing() || self.explorer.picker_open() {
            return;
        }
        let setting = if self.calendar.prefs_error.is_some() {
            CalendarSetting::ReloadPreferences
        } else {
            CalendarSetting::Enabled
        };
        self.show_provider_settings("Integrations", setting.label(), w, cx);
    }

    pub(in crate::standalone) fn review_event_saves(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.calendar.enabled()
            || self.calendar.modal()
            || !self.calendar_visible()
            || !self.can_change_tab(cx)
            || self.explorer.folder.is_none()
            || self.explorer.opening.is_some()
            || self.explorer.switching()
            || self.external.reviewing()
            || self.chrome.sheet_open()
        {
            return;
        }
        self.reload_receipts();
        self.open_calendar_options(Picker::Review, w, cx);
    }

    fn open_calendar_options(&mut self, picker: Picker, w: &mut Window, cx: &mut Context<Self>) {
        self.calendar.return_focus = w.focused(cx);
        self.calendar.panel = Some(Panel::Settings(picker));
        if picker != Picker::Review {
            self.calendar
                .popover
                .open(CalendarSetting::Pick(picker).label().into());
        }
        self.calendar.selection = match picker {
            Picker::Visible => OptionAction::All,
            Picker::Destination => {
                OptionAction::Default(self.calendar.prefs.default_calendar_id.clone())
            }
            Picker::Review if self.calendar.receipts_error.is_some() => {
                OptionAction::ReloadReceipts
            }
            Picker::Review => OptionAction::Open,
        };
        self.calendar.settings_scroll = ScrollHandle::new();
        self.calendar.reveal_setting();
        self.calendar.edit_error = None;
        w.focus(&self.calendar.focus, cx);
        cx.notify();
    }

    pub(super) fn prepare_integration_settings(&mut self, cx: &mut Context<Self>) {
        if self.calendar.prefs.enabled {
            self.reload_receipts();
            self.refresh_provider_settings(cx);
        }
    }

    fn reload_receipts(&mut self) {
        self.calendar.pending.clear();
        self.calendar.receipts_error = None;
        if let Some(dir) = self.explorer.store.calendar_receipts() {
            match receipts::unresolved(&dir) {
                Ok(list) => self.calendar.pending = list,
                Err(error) => {
                    self.calendar.receipts_error =
                        Some(format!("Couldn’t load unconfirmed events. {error}"))
                }
            }
        }
    }
}
