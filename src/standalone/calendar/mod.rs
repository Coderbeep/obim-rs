//! Calendar inspector, workspace ownership and background jobs. The selected
//! connection supplies events independently of the Markdown task store.
mod apple;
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
use apple::Apple;
use bridge::Native;
use chrono::{Local, NaiveDate};
use edit::Form;
use integrations::OptionAction;
pub(super) use integrations::{CalendarSetting, Picker};
use obim_calendar::{
    Access, Calendar, Detail, Event, Failure, Preferences, Provider, Range, Read, Snapshot, Zone,
};
use protocol::AccessHint;
use time::{EventDisplay, MacZone};

pub(in crate::standalone) const AGENDA_PAGE: usize = 6;

// Preserve the original Apple files byte-for-byte. Future account IDs are
// opaque, possibly sensitive and never usable as paths.
fn storage_key(provider_id: &str) -> String {
    use sha2::{Digest, Sha256};
    if provider_id == apple::ID {
        return apple::ID.to_owned();
    }
    format!("calendar-{:x}", Sha256::digest(provider_id.as_bytes()))
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    provider_id: String,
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
    data: Arc<Snapshot>,
    key: Option<Key>,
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
            provider: Arc::new(Apple(Arc::new(Native))),
            data: Arc::default(),
            key: None,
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

    fn settings_name(&self) -> String {
        format!("{}.json", storage_key(self.provider.id()))
    }

    fn receipts_dir(&self, store: &explorer::Store) -> Option<PathBuf> {
        receipts::directory(store, self.provider.id())
    }

    pub fn load(&mut self, store: &explorer::Store) {
        // An unreadable preference file must not turn a restricted calendar
        // selection into the default “all” on the next toggle.
        match store.load_checked(&self.settings_name()) {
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
            || (self.data.status == Access::Authorized
                && !self.loading
                && self.error.is_none()
                && self.watch_error.is_none()
                && self.prefs.visible_calendar_ids.is_some()
                && !self
                    .data
                    .calendars
                    .iter()
                    .any(|calendar| self.prefs.visible(&calendar.id)))
    }

    // Keep this slot reserved for events while macOS checks access. Do not
    // swap a task button under the pointer when the calendar is unavailable.
    pub(in crate::standalone) fn event_primary(&self) -> bool {
        self.enabled()
            && self.provider.capabilities().create
            && self.prefs.allow_editing
            && !self.no_calendars()
    }

    pub fn modal(&self) -> bool {
        self.panel.is_some()
    }

    fn writable<'a>(&'a self, source: Option<&'a str>) -> impl Iterator<Item = &'a Calendar> {
        self.data
            .writable(&self.prefs, source)
            .filter(|_| self.data.provider_id == self.provider.id())
    }

    fn preferred_id(&self) -> Option<&str> {
        self.data.preferred_id(&self.prefs)
    }

    fn destination(&self) -> Option<String> {
        self.data.destination(&self.prefs)
    }

    fn clear(&mut self) {
        self.watch = None;
        self.watch_error = None;
        self.data = Arc::default();
        self.key = None;
        self.generation += 1;
        self.read_owner = None;
        self.loading = false;
        self.error = None;
        self.refresh = false;
    }

    fn events(&self, date: NaiveDate) -> &[Arc<Event>] {
        self.data.rows.get(&date).map_or(&[], Vec::as_slice)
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
        if !self.enabled() || !self.prefs.show_month_dots || self.data.status != Access::Authorized
        {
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
        self.data.capabilities.create && self.writable(None).next().is_some() && !self.modal()
    }
}

fn read(
    provider: &dyn Provider,
    key: &Key,
    connect: bool,
    active: impl Fn() -> bool,
) -> Result<Snapshot, Failure> {
    if provider.id() != key.provider_id {
        return Err(Failure::before("The calendar connection changed."));
    }
    let zone = MacZone::named(&key.zone)
        .ok_or_else(|| Failure::before("This time zone is unavailable."))?;
    obim_calendar::read(
        provider,
        Read {
            connect,
            range: key.range,
            calendars: key.calendars.as_deref(),
        },
        &zone,
        active,
    )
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
            provider_id: self.calendar.provider.id().to_owned(),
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
            if self.calendar.data.provider_id != key.provider_id {
                self.calendar.data = Arc::default();
            } else {
                Arc::make_mut(&mut self.calendar.data).rows.clear();
            }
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
                    Ok(mut snapshot) => {
                        let previous = state.data.status;
                        state.error = snapshot.error.take();
                        state.data = Arc::new(snapshot);
                        if state.data.status != Access::Authorized {
                            state.watch = None;
                            state.watch_error = None;
                        }
                        app.reconcile_calendar_access(previous, w, cx);
                    }
                    Err(error) => {
                        // Preserve the explicit Connect action on failure.
                        // A failed passive access check cannot grant access
                        // to cached events or allow a write.
                        if !connect {
                            let previous = state.data.status;
                            state.data = Arc::default();
                            state.watch = None;
                            app.reconcile_calendar_access(previous, w, cx);
                        }
                        app.calendar.error = Some(error.message);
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
        if !state.data.capabilities.watch
            || state.watch.is_some()
            || state.watch_error.is_some()
            || state.data.status != Access::Authorized
            || !state.key.as_ref().is_some_and(|k| k.range.is_some())
            || state.no_calendars()
        {
            return;
        }
        let provider = state.provider.clone();
        let (tx, rx) = async_channel::bounded(1);
        let job = cx.background_executor().spawn(async move {
            provider.watch(Arc::new(move |message| {
                // Coalesce bursts. A terminal error takes priority over
                // a pending refresh, even during synchronous startup.
                if message.is_err() {
                    let _ = tx.force_send(message);
                } else {
                    let _ = tx.try_send(message);
                }
            }))
        });
        state.watch = Some(cx.spawn_in(w, async move |app, cx| {
            let error = match job.await {
                Err(error) => error.message,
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
        if let Some(dir) = self.calendar.receipts_dir(&self.explorer.store) {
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
