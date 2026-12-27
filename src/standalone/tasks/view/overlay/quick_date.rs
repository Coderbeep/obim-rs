//! Card date edits keep a provisional highlighted day. Only an explicit
//! selection or Clear changes the original task, through the guarded note edit.
use super::*;
use date_picker::DateAction;
use note::Date;

pub(super) struct QuickDate {
    pub(super) day: Date,
    pub(super) at: Point<Pixels>,
}

impl AppView {
    fn close_quick_date(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.tasks.close_popup();
        self.focus_tasks(w, cx);
    }

    fn set_quick_date(&mut self, date: Option<Date>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup {
            source: Menu::Due(task),
            panel: Panel::Due(_),
        }) = self.tasks.popup.take()
        else {
            return;
        };
        self.focus_tasks(w, cx);
        if task.fields.due != date {
            self.change_task(task, Change::Due(date), w, cx);
        }
    }

    fn quick_date_action(&mut self, action: DateAction, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup {
            panel: Panel::Due(picker),
            ..
        }) = &mut self.tasks.popup
        else {
            return;
        };
        match action {
            DateAction::Choose(day) => self.set_quick_date(Some(day), w, cx),
            DateAction::Browse(day) => {
                picker.day = day;
                cx.notify();
            }
        }
    }

    fn show_quick_date(&mut self, day: Date, w: &mut Window, cx: &mut Context<Self>) {
        self.close_quick_date(w, cx);
        self.select_calendar_day(day, w, cx);
    }

    fn quick_date_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup {
            panel: Panel::Due(picker),
            ..
        }) = &self.tasks.popup
        else {
            return;
        };
        let day = picker.day;
        let m = e.keystroke.modifiers;
        if !m.modified() {
            match e.keystroke.key.as_str() {
                "escape" | "tab" => self.close_quick_date(w, cx),
                "enter" | "space" if !e.is_held => self.set_quick_date(Some(day), w, cx),
                "backspace" | "delete" => self.set_quick_date(None, w, cx),
                "c" => self.show_quick_date(day, w, cx),
                "t" => self.set_quick_date(Some(note::today()), w, cx),
                key => {
                    if let Some(next) = date_picker::moved_day(day, key) {
                        self.quick_date_action(DateAction::Browse(next), w, cx);
                    }
                }
            }
        }
        cx.stop_propagation();
    }

    pub(super) fn quick_date_panel(
        &self,
        picker: &QuickDate,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let day = picker.day;
        let grid = date_picker::month_grid(day, p, |action| {
            cx.listener(move |app, _, w, cx| app.quick_date_action(action, w, cx))
        });
        let panel = task_picker(250., p, w)
            .id("quick-task-date")
            .track_focus(&self.tasks.focus)
            .role(Role::Group)
            .aria_label("Change due date")
            .p(px(5.))
            .overflow_y_scroll()
            .on_key_down(cx.listener(Self::quick_date_key))
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|app, _: &MouseDownEvent, w, cx| {
                app.close_quick_date(w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }))
            .child(grid)
            .child(
                div()
                    .mt(px(4.))
                    .pt(px(5.))
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        Button::Ghost
                            .text("quick-today", "Today", p)
                            .tooltip(tip("Today  T", p))
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.set_quick_date(Some(note::today()), w, cx)
                            })),
                    )
                    .child(
                        Button::Ghost
                            .control("quick-clear", "Clear due date", p)
                            .tooltip(tip("Clear due date  ⌫", p))
                            .child("Clear")
                            .on_click(cx.listener(|app, _, w, cx| app.set_quick_date(None, w, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::Ghost
                            .control("quick-calendar", "Show in Calendar", p)
                            .tooltip(tip("Show in Calendar  C", p))
                            .child(mask(CALENDAR, p.muted).size(px(14.)))
                            .child("Calendar")
                            .on_click(
                                cx.listener(move |app, _, w, cx| app.show_quick_date(day, w, cx)),
                            ),
                    ),
            );
        deferred(
            anchored()
                .position(picker.at)
                .offset(point(px(0.), px(metrics::POPOVER_GAP)))
                .snap_to_window_with_margin(px(metrics::VIEWPORT_INSET))
                .child(panel),
        )
        .with_priority(2)
        .into_any_element()
    }
}
