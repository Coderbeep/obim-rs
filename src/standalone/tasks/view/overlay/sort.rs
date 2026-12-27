//! Sorting has several independently actionable controls per rule. Keep one
//! anchored panel and a single keyboard cursor across the three pickers.
use super::*;
use board::Direction;

mod view;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Rules,
    Fields(usize),
    Direction(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SortAction {
    Field(usize),
    Order(usize),
    Up(usize),
    Down(usize),
    Remove(usize),
    Select(Sort),
    Set(Sort, Direction),
    Add,
    Clear,
    Back,
}

pub(super) struct Picker {
    page: Page,
    cursor: usize,
    search: Option<(Entity<PlainTextEditor>, Subscription)>,
    query: String,
    scroll: ScrollHandle,
    #[cfg(feature = "markdown-check")]
    bounds: std::rc::Rc<std::cell::RefCell<HashMap<String, Bounds<Pixels>>>>,
}

impl Picker {
    fn rows(&self, sorting: &board::Sorting) -> Vec<Vec<SortAction>> {
        use SortAction::*;
        let rules = sorting.rules();
        let mut rows = vec![];
        match self.page {
            Page::Rules => {
                for i in 0..rules.len() {
                    let mut row = vec![Field(i), Order(i)];
                    if rules.len() > 1 {
                        row.extend([Up(i), Down(i)]);
                    }
                    row.push(Remove(i));
                    rows.push(row);
                }
                if rules.len() < Sort::ALL.len() {
                    rows.push(vec![Add]);
                }
                rows.push(vec![Clear]);
            }
            Page::Fields(index) => {
                for field in Sort::ALL {
                    if sorting.available(index, field)
                        && field.label().to_lowercase().contains(&self.query)
                    {
                        rows.push(vec![Select(field)]);
                    }
                }
                if !rules.is_empty() {
                    rows.push(vec![Back]);
                }
            }
            Page::Direction(i) => {
                rows.push(vec![Set(rules[i].field, Direction::Ascending)]);
                rows.push(vec![Set(rules[i].field, Direction::Descending)]);
                rows.push(vec![Back]);
            }
        }
        rows
    }

    fn items(&self, sorting: &board::Sorting) -> Vec<(usize, SortAction)> {
        self.rows(sorting)
            .into_iter()
            .enumerate()
            .flat_map(|(i, row)| row.into_iter().map(move |action| (i, action)))
            .filter(|(_, action)| action.enabled(sorting.rules().len()))
            .collect()
    }

    fn select(&mut self, sorting: &board::Sorting, target: SortAction) {
        let items = self.items(sorting);
        if let Some(i) = items.iter().position(|(_, a)| *a == target) {
            self.cursor = i;
            self.scroll.scroll_to_item(items[i].0);
        }
    }

    #[cfg(feature = "markdown-check")]
    pub(super) fn item_bounds(&self, label: &str) -> Option<Bounds<Pixels>> {
        self.bounds.borrow().get(label).copied()
    }
}

impl SortAction {
    fn enabled(self, count: usize) -> bool {
        !matches!(self, Self::Up(0)) && !matches!(self, Self::Down(i) if i+1 == count)
    }
}

impl Tasks {
    fn sort_picker_mut(&mut self) -> Option<&mut Picker> {
        match &mut self.popup.as_mut()?.panel {
            Panel::Sort(picker) => Some(picker),
            _ => None,
        }
    }

    pub(in crate::standalone::tasks) fn sort_search(&self) -> Option<&Entity<PlainTextEditor>> {
        let Panel::Sort(picker) = &self.popup.as_ref()?.panel else {
            return None;
        };
        Some(&picker.search.as_ref()?.0)
    }
}

impl AppView {
    pub(super) fn open_task_sort(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tasks.loaded {
            self.explorer.cancel_open();
            self.sort_rules(0, w, cx);
        }
    }

    fn sort_rules(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let count = self.tasks.prefs.sorting.rules().len();
        if count == 0 {
            self.sort_page(Page::Fields(0), None, w, cx);
        } else {
            self.sort_page(
                Page::Rules,
                Some(SortAction::Field(index.min(count - 1))),
                w,
                cx,
            );
        }
    }

    fn sort_page(
        &mut self,
        page: Page,
        target: Option<SortAction>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = if matches!(page, Page::Fields(_)) {
            let field = cx.new(|cx| PlainTextEditor::search_field("Sort by…", self.dark, w, cx));
            let subscription = cx.observe(&field, |app, owner, cx| {
                let Some(picker) = app.tasks.sort_picker_mut() else {
                    return;
                };
                if picker
                    .search
                    .as_ref()
                    .is_none_or(|(field, _)| *field != owner)
                {
                    return;
                }
                let query = owner.read(cx).input.text().trim().to_lowercase();
                if picker.query != query {
                    picker.query = query;
                    picker.cursor = 0;
                    picker.scroll.set_offset(Point::default());
                    cx.notify();
                }
            });
            field.update(cx, |editor, cx| editor.focus(w, cx));
            Some((field, subscription))
        } else {
            self.focus_tasks(w, cx);
            None
        };
        let mut picker = Picker {
            page,
            search,
            cursor: 0,
            query: String::new(),
            scroll: ScrollHandle::new(),
            #[cfg(feature = "markdown-check")]
            bounds: Default::default(),
        };
        if let Some(target) = target {
            picker.select(&self.tasks.prefs.sorting, target);
        }
        self.tasks.popup = Some(Popup {
            source: Menu::Sort,
            panel: Panel::Sort(picker),
        });
        cx.notify();
    }

    fn dismiss_sort(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.tasks.close_popup();
        self.focus_tasks(w, cx);
    }

    fn sort_action(&mut self, action: SortAction, w: &mut Window, cx: &mut Context<Self>) {
        use SortAction::*;
        let Some(Popup {
            panel: Panel::Sort(picker),
            ..
        }) = &self.tasks.popup
        else {
            return;
        };
        let page = picker.page;
        let sort = &mut self.tasks.prefs.sorting;
        if !picker.items(sort).iter().any(|(_, a)| *a == action) {
            return;
        }
        let rules = sort.rules();
        let index = match action {
            Add => {
                let n = rules.len();
                return self.sort_page(Page::Fields(n), None, w, cx);
            }
            Field(i) => {
                let current = rules[i].field;
                return self.sort_page(Page::Fields(i), Some(Select(current)), w, cx);
            }
            Order(i) => {
                let rule = rules[i];
                return self.sort_page(
                    Page::Direction(i),
                    Some(Set(rule.field, rule.direction)),
                    w,
                    cx,
                );
            }
            Select(field) => {
                let Page::Fields(i) = page else { return };
                sort.select(i, field);
                i
            }
            Set(_, direction) => {
                let Page::Direction(i) = page else { return };
                sort.set_order(i, direction);
                i
            }
            Remove(i) => {
                sort.remove(i);
                i
            }
            Up(i) => {
                sort.swap(i, i - 1);
                i - 1
            }
            Down(i) => {
                sort.swap(i, i + 1);
                i + 1
            }
            Clear => {
                *sort = board::Sorting::default();
                self.update_view(cx);
                self.focus_tasks(w, cx);
                return;
            }
            Back => {
                let index = match page {
                    Page::Direction(i) | Page::Fields(i) => i,
                    _ => 0,
                };
                return self.sort_rules(index, w, cx);
            }
        };
        self.update_view(cx);
        self.sort_rules(index, w, cx);
    }

    fn move_sort_rule(&mut self, down: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup {
            panel: Panel::Sort(picker),
            ..
        }) = &self.tasks.popup
        else {
            return;
        };
        if picker.page == Page::Rules
            && let Some(&(row, _)) = picker.items(&self.tasks.prefs.sorting).get(picker.cursor)
        {
            self.sort_action(
                if down {
                    SortAction::Down(row)
                } else {
                    SortAction::Up(row)
                },
                w,
                cx,
            );
        }
    }

    fn sort_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup {
            panel: Panel::Sort(picker),
            ..
        }) = self.tasks.popup.as_mut()
        else {
            return;
        };
        let key = e.keystroke.key.as_str();
        let modifiers = e.keystroke.modifiers;
        if let Some((field, _)) = &picker.search
            && field.read(cx).input.marked().is_some()
        {
            return;
        }
        let items = picker.items(&self.tasks.prefs.sorting);
        if key == "escape" {
            if items.iter().any(|(_, action)| *action == SortAction::Back) {
                self.sort_action(SortAction::Back, w, cx);
            } else {
                self.dismiss_sort(w, cx);
            }
        } else if !items.is_empty() {
            let pos = picker.cursor.min(items.len() - 1);
            let (row, current) = items[pos];
            let next = match key {
                "enter" | "space" | " "
                    if !e.is_held && (key == "enter" || picker.search.is_none()) =>
                {
                    self.sort_action(current, w, cx);
                    cx.stop_propagation();
                    return;
                }
                "up" | "down" if modifiers.alt && picker.page == Page::Rules => {
                    self.move_sort_rule(key == "down", w, cx);
                    cx.stop_propagation();
                    return;
                }
                "home" => 0,
                "end" => items.len() - 1,
                "up" => items
                    .iter()
                    .position(|(r, _)| *r == row.saturating_sub(1))
                    .filter(|_| row != 0)
                    .unwrap_or(items.len() - 1),
                "down" => items.iter().position(|(r, _)| *r > row).unwrap_or(0),
                "left" | "tab" if key == "left" || modifiers.shift => {
                    (pos + items.len() - 1) % items.len()
                }
                "right" | "tab" => (pos + 1) % items.len(),
                _ if picker.search.is_some() => return,
                _ => pos,
            };
            picker.cursor = next;
            picker.scroll.scroll_to_item(items[next].0);
            cx.notify();
        } else if picker.search.is_some() {
            return;
        }
        cx.stop_propagation();
    }
}
