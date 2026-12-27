use super::*;
use crate::standalone::menus;

impl SortAction {
    fn label(self, prefs: &Preferences) -> String {
        use SortAction::*;
        let rules = prefs.sorting.rules();
        match self {
            Field(i) => rules[i].field.label(),
            Order(i) => rules[i].field.order(rules[i].direction),
            Select(field) => field.label(),
            Up(_) => "Move up",
            Down(_) => "Move down",
            Remove(_) => "Remove",
            Add => "Add sort",
            Clear => "Clear sorts",
            Back => "Back",
            Set(field, direction) => field.order(direction),
        }
        .to_owned()
    }

    fn description(self, label: &str) -> String {
        match self {
            Self::Field(i) => format!("Sort field {}, {label}", i + 1),
            Self::Order(i) => format!("Sort order {}, {label}", i + 1),
            Self::Remove(i) => format!("Remove sort rule {}", i + 1),
            Self::Up(i) => format!("Move sort rule {} up", i + 1),
            Self::Down(i) => format!("Move sort rule {} down", i + 1),
            _ => label.to_owned(),
        }
    }

    fn icon(self, prefs: &Preferences, compact: bool) -> Option<&'static [u8]> {
        use SortAction::*;
        let arrow = |d| {
            if d == Direction::Ascending {
                icons::SORT_UP
            } else {
                icons::SORT_DOWN
            }
        };
        Some(match self {
            Up(_) | Down(_) | Back => icons::CHEVRON,
            Remove(_) => CLOSE,
            Field(_) | Order(_) if compact => return None,
            Field(i) => return Select(prefs.sorting.rules()[i].field).icon(prefs, false),
            Order(i) => arrow(prefs.sorting.rules()[i].direction),
            Set(_, d) => arrow(d),
            Add => PLUS,
            Clear => icons::TRASH,
            Select(Sort::Due) => CALENDAR,
            Select(Sort::Title) => icons::TEXT,
            Select(Sort::Priority) => icons::FLAG_FILL,
            Select(Sort::Tag) => icons::TAG,
            Select(Sort::Created) => icons::FILE_TEXT,
            Select(Sort::Modified) => icons::PENCIL,
        })
    }

    fn checked(self, page: Page, prefs: &Preferences) -> Option<bool> {
        let rules = prefs.sorting.rules();
        match (self, page) {
            (Self::Select(field), Page::Fields(i)) => {
                Some(rules.get(i).is_some_and(|r| r.field == field))
            }
            (Self::Set(_, d), Page::Direction(i)) => Some(rules[i].direction == d),
            _ => None,
        }
    }
}

impl AppView {
    fn sort_button(
        &self,
        picker: &Picker,
        action: SortAction,
        focused: bool,
        compact: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        use SortAction::*;
        let prefs = &self.tasks.prefs;
        let label = action.label(prefs);
        let description = action.description(&label);
        let enabled = action.enabled(prefs.sorting.rules().len());
        let icon_only = matches!(action, Up(_) | Down(_) | Remove(_));
        let field = matches!(action, Field(_) | Order(_));
        let checked = action.checked(picker.page, prefs);
        let emphasis = if matches!(action, Clear) {
            Button::Danger
        } else {
            Button::Ghost
        };
        let mut button = rule_control(
            emphasis.action(
                SharedString::from(format!("task-sort-{action:?}")),
                description.clone(),
                enabled,
                p,
                cx.listener(move |app, _, w, cx| app.sort_action(action, w, cx)),
            ),
            field,
            focused,
            checked,
            p,
        )
        .tooltip(tip(description.clone(), p))
        .when(icon_only, |el| el.w(px(if compact { 22. } else { 25. })))
        .when(!icon_only, |el| el.px(px(6.)).flex_1())
        .when(field && compact, |el| {
            el.text_size(px(metrics::DETAIL)).px(px(4.)).gap(px(2.))
        });
        if let Some(icon) = action.icon(prefs, compact) {
            let side = px(14.);
            button = button.child(match action {
                Up(_) => icons::Direction::Up.chevron(p.muted, side),
                Down(_) => icons::Direction::Down.chevron(p.muted, side),
                Back => icons::Direction::Left.chevron(p.muted, side),
                _ => mask(
                    icon,
                    if matches!(action, Clear) {
                        p.error
                    } else {
                        p.muted
                    },
                )
                .size(side),
            });
        }
        if !icon_only {
            button = button.child(div().flex_1().min_w_0().truncate().child(label));
        }
        if field || matches!(action, Add) {
            button = button.child(
                (if field {
                    icons::Direction::Down
                } else {
                    icons::Direction::Right
                })
                .chevron(p.muted, px(11.)),
            );
        }
        if checked == Some(true) {
            button = button.child(mask(icons::CHECK, p.muted).size(px(14.)));
        }
        #[cfg(feature = "markdown-check")]
        {
            let bounds = picker.bounds.clone();
            button = button.child(
                canvas(
                    move |b, _, _| {
                        bounds.borrow_mut().insert(description.clone(), b);
                    },
                    |_, _, _, _| (),
                )
                .absolute()
                .inset_0(),
            );
        }
        button
    }

    pub(in crate::standalone::tasks::view::overlay) fn task_sort_panel(
        &self,
        picker: &Picker,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "markdown-check")]
        picker.bounds.borrow_mut().clear();
        let sorting = &self.tasks.prefs.sorting;
        let rows = picker.rows(sorting);
        let selected = picker.items(sorting).get(picker.cursor).map(|(_, a)| *a);
        let viewport = w.viewport_size();
        let anchor = self.tasks.anchors.sort.bottom_right();
        let inset = metrics::VIEWPORT_INSET;
        let width = (zoom::base(viewport.width) - 2. * inset).clamp(
            100.,
            if picker.page == Page::Rules {
                392.
            } else {
                246.
            },
        );
        let left = (zoom::base(anchor.x) - width).clamp(
            inset,
            (zoom::base(viewport.width) - width - inset).max(inset),
        );
        let top = zoom::base(anchor.y).min((zoom::base(viewport.height) - 142.).max(inset));
        let height = (zoom::base(viewport.height) - top - inset).max(74.);
        let stacked = width < 290.;
        let compact = width < 345.;
        let title = match picker.page {
            Page::Rules => "Sort rules".to_owned(),
            Page::Fields(i) if i == sorting.rules().len() => "Sort by".to_owned(),
            Page::Fields(i) => format!("Choose sort field {}", i + 1),
            Page::Direction(i) => format!("Sort by {}", sorting.rules()[i].field.label()),
        };
        let mut panel = rule_panel("task-sort-popover", "Sort selector", &self.tasks.focus, p)
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .max_h(px(height))
            .on_key_down(cx.listener(Self::sort_key))
            .on_action(cx.listener(|app, _: &menus::MoveLineUp, w, cx| {
                app.move_sort_rule(false, w, cx);
            }))
            .on_action(cx.listener(|app, _: &menus::MoveLineDown, w, cx| {
                app.move_sort_rule(true, w, cx);
            }))
            .on_mouse_down_out(cx.listener(|app, e: &MouseDownEvent, w, cx| {
                app.dismiss_sort(w, cx);
                if e.button == MouseButton::Left {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }));
        if let Some((field, _)) = &picker.search {
            panel = menus::text_field_keys(panel, field).child(
                row()
                    .h(px(32.))
                    .flex_shrink_0()
                    .gap(px(6.))
                    .px(px(6.))
                    .border_b_1()
                    .border_color(rgb(p.line))
                    .child(mask(icons::SEARCH, p.muted).size(px(15.)))
                    .child(field_content(field.clone()).h(px(25.))),
            );
        } else {
            panel = panel.child(
                muted(title.clone(), p)
                    .px(px(6.))
                    .h(px(32.))
                    .border_b_1()
                    .border_color(rgb(p.line))
                    .flex_shrink_0()
                    .font_weight(FontWeight::MEDIUM),
            );
        }
        let mut list = div()
            .id("task-sort-options")
            .role(Role::Group)
            .aria_label(title)
            .w_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&picker.scroll);
        if matches!(picker.page, Page::Fields(_))
            && !rows
                .iter()
                .flatten()
                .any(|a| matches!(a, SortAction::Select(_)))
        {
            list = list.child(
                div()
                    .p(px(8.))
                    .text_color(rgb(p.muted))
                    .child("No matching sort options"),
            );
        }
        for (i, row) in rows.into_iter().enumerate() {
            let multiple = row.len() > 1;
            let separator = matches!(row.first(), Some(SortAction::Clear | SortAction::Back));
            let mut line = div()
                .id(("task-sort-rule", i))
                .flex()
                .flex_shrink_0()
                .flex_col()
                .w_full()
                .gap(px(2.))
                .py(px(4.))
                .when(separator, |el| {
                    el.mt(px(3.))
                        .pt(px(5.))
                        .border_t_1()
                        .border_color(rgb(p.line))
                })
                .when(multiple, |el| {
                    el.role(Role::Group)
                        .aria_label(format!("Sort rule {}", i + 1))
                });
            let (fields, controls) = row.split_at(if stacked && multiple { 2 } else { row.len() });
            for group in [fields, controls]
                .into_iter()
                .filter(|group| !group.is_empty())
            {
                line = line.child(
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .gap(px(5.))
                        .justify_end()
                        .children(group.iter().map(|&action| {
                            self.sort_button(
                                picker,
                                action,
                                Some(action) == selected,
                                compact,
                                p,
                                cx,
                            )
                        })),
                );
            }
            list = list.child(line);
        }
        panel = panel.child(list);
        deferred(
            anchored().position(Point::default()).child(
                div()
                    .relative()
                    .w(viewport.width)
                    .h(viewport.height)
                    .child(panel),
            ),
        )
        .with_priority(2)
        .into_any_element()
    }
}
