//! Agenda actions capture an occurrence, not a row number. Revalidate it
//! after a refresh, then fetch the current revision before asking to delete.
use super::*;
use obim_native_editor::ui::context_menu::{ContextMenu, MenuHost, MenuItem};

#[derive(Clone)]
struct Action {
    event: Arc<Event>,
    delete: bool,
}

pub(in crate::standalone::calendar) struct EventMenu {
    panel: ContextMenu<Action>,
    day: NaiveDate,
    folder: Arc<explorer::Folder>,
}

impl EventMenu {
    pub(super) fn render(
        &self,
        p: Palette,
        focus: &FocusHandle,
        w: &Window,
        cx: &Context<AppView>,
    ) -> AnyElement {
        self.panel.render_with_palette(p, focus, w, cx)
    }
}

impl State {
    pub(in crate::standalone) fn day_event_items<A>(
        &self,
        day: NaiveDate,
        select: impl Fn(DayEvent) -> A,
    ) -> Vec<MenuItem<A>> {
        self.events(day)
            .iter()
            .map(|event| {
                MenuItem::action(event.name().to_owned(), select(DayEvent(event.clone())))
                    .detail(event.menu_detail(day))
            })
            .collect()
    }

    pub(in crate::standalone::calendar) fn can_delete(&self, event: &Event) -> bool {
        self.data.capabilities.delete
            && self.data.capabilities.details
            && event.provider_id == self.data.provider_id
            && !event.read_only
            && self.writable(None).any(|c| c.id == event.calendar_id)
    }

    fn event_choices(&self, event: &Arc<Event>) -> Vec<MenuItem<Action>> {
        let action = |delete| Action {
            event: event.clone(),
            delete,
        };
        vec![
            MenuItem::action("Open event", action(false)).icon(ui::icons::CALENDAR),
            MenuItem::separator(),
            MenuItem::action("Delete event…", action(true))
                .icon(ui::icons::TRASH)
                .danger()
                .disabled(!self.can_delete(event)),
        ]
    }
}

impl AppView {
    pub(in crate::standalone) fn event_keyboard_menu(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let day = self.calendar_day();
        let events = self.calendar.events(day);
        let items = match events {
            [] => return,
            [event] => self.calendar.event_choices(event),
            _ => events
                .iter()
                .map(|event| {
                    MenuItem::submenu(event.name().to_owned(), self.calendar.event_choices(event))
                        .detail(event.menu_detail(day))
                        .color(color(&event.color))
                })
                .collect(),
        };
        let panel = ContextMenu::new(
            "Event options",
            self.calendar.events_anchor.bottom_right(),
            items,
        )
        .align_end();
        self.show_event_options(day, panel, w, cx);
    }

    pub(in crate::standalone::calendar) fn event_row_menu(
        &mut self,
        day: NaiveDate,
        event: Arc<Event>,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self
            .calendar
            .events(day)
            .iter()
            .find(|row| row.same_occurrence(&event))
        else {
            return;
        };
        let panel = ContextMenu::new("Event options", at, self.calendar.event_choices(current));
        self.show_event_options(day, panel, w, cx);
    }

    fn show_event_options(
        &mut self,
        day: NaiveDate,
        panel: ContextMenu<Action>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if day != self.calendar_day() {
            return;
        }
        let Some(folder) = self.begin_event(cx) else {
            return;
        };
        self.calendar.panel = Some(Panel::Options(Box::new(EventMenu { panel, day, folder })));
        w.focus(&self.calendar.focus, cx);
        cx.notify();
    }
}

impl MenuHost<Action> for AppView {
    fn active_menu(&mut self) -> Option<&mut ContextMenu<Action>> {
        match self.calendar.panel.as_mut()? {
            Panel::Options(options) => Some(&mut options.panel),
            _ => None,
        }
    }

    fn finish_menu(&mut self, choice: Option<Action>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel::Options(options)) = self.calendar.panel.as_ref() else {
            return;
        };
        let current = options.day == self.calendar_day()
            && self
                .explorer
                .folder
                .as_ref()
                .is_some_and(|f| Arc::ptr_eq(f, &options.folder));
        self.restore_calendar_focus(w, cx);
        if current && let Some(action) = choice {
            self.open_event_action(action.event, action.delete, w, cx);
        }
    }
}
