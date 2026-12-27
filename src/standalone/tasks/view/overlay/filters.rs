//! Each rule has one field and a set of alternatives. Replacing a rule
//! leaves the old one active until the user actually chooses a value.
use super::*;
use board::FilterPart as Part;
mod view;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Rules,
    Properties(Option<Part>),
    Values {
        part: Part,
        origin: Option<Part>,
        has: bool,
    },
}

#[derive(Clone, PartialEq, Eq)]
enum EditRule {
    Property(Option<Part>),
    Choose(Part),
    Operator(Part),
    Values(Part),
    Remove(Part),
    Priority(Option<Priority>),
    Due(Due),
    Range,
    Tag(String),
    Key(String),
    Apply(usize),
    Delete(usize),
    Save,
    Clear,
    Back,
    Quick,
}

struct Control {
    action: EditRule,
    label: String,
    title: String,
    checked: Option<bool>,
}

impl Control {
    fn new(action: EditRule, text: impl Into<String>) -> Self {
        let label = text.into();
        Self {
            action,
            title: label.clone(),
            label,
            checked: None,
        }
    }

    fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    fn checked(mut self, selected: bool) -> Self {
        self.checked = Some(selected);
        self
    }
}

impl Part {
    const FIELDS: [Self; 4] = [Self::Priority, Self::Due, Self::Tags, Self::Property];

    fn field_name(self) -> &'static str {
        match self {
            Self::Priority => "Priority",
            Self::Due => "Due date",
            Self::Tags => "Tags",
            Self::Property => "YAML property",
            Self::Search => "Search",
        }
    }

    fn operator(self, filters: &Filters) -> &'static str {
        match self {
            Self::Tags if filters.tags.len() == 1 && filters.has_tag("") => "is empty",
            Self::Due if filters.due == Due::None => "is empty",
            Self::Property if filters.property.as_ref().is_some_and(|(_, has)| !has) => "without",
            Self::Property | Self::Tags => "has",
            _ => "is",
        }
    }

    fn value(self, filters: &Filters, label: String) -> String {
        match self {
            Self::Priority => filters
                .priority
                .iter()
                .map(|p| p.map_or("None", Priority::label))
                .collect::<Vec<_>>()
                .join(", "),
            Self::Tags => filters
                .tags
                .iter()
                .map(|t| if t.is_empty() { "No tags" } else { t })
                .collect::<Vec<_>>()
                .join(", "),
            Self::Property => filters
                .property
                .as_ref()
                .map(|(key, _)| key.clone())
                .unwrap_or_default(),
            _ => label,
        }
    }
}

fn saved_summary(filters: &Filters) -> String {
    let mut chips = filters.chips();
    chips.sort_by_key(|(part, _)| *part == Part::Search);
    chips
        .into_iter()
        .map(|(part, label)| {
            let value = part.value(filters, label);
            match part {
                Part::Priority => value.to_lowercase(),
                Part::Property => {
                    let operator = if filters.property.as_ref().is_some_and(|(_, has)| *has) {
                        "has"
                    } else {
                        "does not have"
                    };
                    format!("YAML {operator} {value}")
                }
                Part::Search => format!("Search {value}"),
                _ => value,
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) struct Picker {
    page: Page,
    rows: Vec<Vec<Control>>,
    visible: Vec<usize>,
    cursor: (usize, usize),
    search: Option<(Entity<PlainTextEditor>, Subscription)>,
    query: String,
    scroll: UniformListScrollHandle,
    #[cfg(feature = "markdown-check")]
    bounds: std::rc::Rc<std::cell::RefCell<HashMap<String, Bounds<Pixels>>>>,
}

impl Picker {
    fn refresh(&mut self, query: String) {
        self.query = query;
        self.cursor = (0, 0);
        let matching = self.query.to_lowercase();
        let yaml = matches!(
            self.page,
            Page::Values {
                part: Part::Property,
                ..
            }
        );
        if yaml {
            let key = self.query.clone();
            self.rows[0][0] = Control::new(EditRule::Key(key.clone()), format!("Use “{key}”"));
        }
        let custom = yaml
            && !matching.is_empty()
            && self.query.chars().count() <= 256
            && !self
                .rows
                .iter()
                .skip(1)
                .any(|row| row[0].label == self.query);
        self.visible = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                if yaml && i == 0 {
                    return custom.then_some(i);
                }
                (matching.is_empty() || row[0].label.to_lowercase().contains(&matching))
                    .then_some(i)
            })
            .collect();
        if !self.visible.is_empty() {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    fn row(&self, index: usize) -> Option<&[Control]> {
        self.rows.get(*self.visible.get(index)?).map(Vec::as_slice)
    }

    fn select(&mut self, target: &EditRule) {
        for (i, &row) in self.visible.iter().enumerate() {
            if let Some(j) = self.rows[row].iter().position(|c| &c.action == target) {
                self.cursor = (i, j);
                self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
                break;
            }
        }
    }

    fn step(&mut self, key: &str, shift: bool) {
        let n = self.visible.len();
        if n == 0 {
            return;
        }
        let (row, column) = self.cursor;
        let previous = (row + n - 1) % n;
        let next = (row + 1) % n;
        self.cursor = match key {
            "home" => (0, 0),
            "end" => (n - 1, 0),
            "up" => (previous, 0),
            "down" => (next, 0),
            "left" | "tab" if key == "left" || shift => {
                if column == 0 {
                    (previous, self.row(previous).unwrap().len() - 1)
                } else {
                    (row, column - 1)
                }
            }
            _ if column + 1 == self.row(row).unwrap().len() => (next, 0),
            _ => (row, column + 1),
        };
        self.scroll
            .scroll_to_item(self.cursor.0, ScrollStrategy::Nearest);
    }

    #[cfg(feature = "markdown-check")]
    pub(super) fn item_bounds(&self, label: &str) -> Option<Bounds<Pixels>> {
        self.bounds.borrow().get(label).copied()
    }
}

impl Tasks {
    pub(in crate::standalone::tasks) fn filter_search_field(
        &self,
    ) -> Option<&Entity<PlainTextEditor>> {
        let Panel::Rules(picker) = &self.popup.as_ref()?.panel else {
            return None;
        };
        Some(&picker.search.as_ref()?.0)
    }

    fn rule_options(
        &self,
        page: Page,
        workspace_tags: impl FnOnce() -> Vec<String>,
    ) -> Vec<Vec<Control>> {
        let filters = &self.prefs.filters;
        let chips = filters.chips();
        let available =
            |part, origin| origin == Some(part) || !chips.iter().any(|(p, _)| *p == part);
        let mut rows = vec![];
        match page {
            Page::Rules => {
                for (part, label) in &chips {
                    let part = *part;
                    let name = part.field_name();
                    let value = part.value(filters, label.clone());
                    let mut row = vec![];
                    if part != Part::Search {
                        row.push(
                            Control::new(EditRule::Property(Some(part)), name)
                                .title(format!("Change filter property, {name}")),
                        );
                        if part != Part::Priority {
                            let operator = part.operator(filters);
                            row.push(
                                Control::new(EditRule::Operator(part), operator)
                                    .title(format!("Change {name} operator, {operator}")),
                            );
                        }
                    }
                    row.push(
                        Control::new(EditRule::Values(part), value.clone())
                            .title(format!("{name} filter, {value}")),
                    );
                    row.push(Control::new(EditRule::Remove(part), part.remove_label()));
                    rows.push(row);
                }
                if Part::FIELDS.into_iter().any(|p| available(p, None)) {
                    rows.push(vec![Control::new(EditRule::Property(None), "Add filter")]);
                }
                if filters.active() {
                    rows.push(vec![Control::new(EditRule::Save, "Save filter…")]);
                }
                for (i, saved) in self.prefs.saved.iter().enumerate() {
                    let active = self.prefs.active_filter.as_ref() == Some(&saved.name);
                    let summaries = saved_summary(&saved.filters);
                    let title = format!(
                        "{} {}, {summaries}",
                        if active { "Clear" } else { "Apply" },
                        saved.name
                    );
                    rows.push(vec![
                        Control::new(EditRule::Apply(i), format!("{}   {summaries}", saved.name))
                            .title(title)
                            .checked(active),
                        Control::new(
                            EditRule::Delete(i),
                            format!("Delete saved filter {}", saved.name),
                        ),
                    ]);
                }
                rows.push(vec![Control::new(EditRule::Quick, "Quick filters")]);
                if filters.active() {
                    rows.push(vec![Control::new(EditRule::Clear, "Clear filters")]);
                }
            }
            Page::Properties(origin) => {
                for part in Part::FIELDS.into_iter().filter(|p| available(*p, origin)) {
                    rows.push(vec![
                        Control::new(EditRule::Choose(part), part.field_name())
                            .checked(origin == Some(part)),
                    ]);
                }
            }
            Page::Values { part, .. } => match part {
                Part::Priority => {
                    for p in [
                        Some(Priority::High),
                        Some(Priority::Medium),
                        Some(Priority::Low),
                        None,
                    ] {
                        rows.push(vec![
                            Control::new(
                                EditRule::Priority(p),
                                p.map_or("No priority", Priority::label),
                            )
                            .checked(filters.priority.contains(&p)),
                        ]);
                    }
                }
                Part::Due => {
                    for due in [Due::Overdue, Due::Today, Due::Week, Due::None] {
                        rows.push(vec![
                            Control::new(EditRule::Due(due), due.label())
                                .checked(filters.due == due),
                        ]);
                    }
                    rows.push(vec![
                        Control::new(EditRule::Range, "Date range…")
                            .checked(matches!(filters.due, Due::Range(..))),
                    ]);
                }
                Part::Tags => {
                    let suggestions = workspace_tags();
                    let tags = self.tag_options(&filters.tags, &suggestions);
                    rows.push(vec![
                        Control::new(EditRule::Tag(String::new()), "No tags")
                            .checked(filters.has_tag("")),
                    ]);
                    rows.extend(tags.into_iter().map(|tag| {
                        vec![
                            Control::new(EditRule::Tag(tag.clone()), &tag)
                                .checked(filters.has_tag(&tag)),
                        ]
                    }));
                }
                Part::Property => {
                    let keys = self
                        .view
                        .ordered
                        .iter()
                        .flat_map(|t| &t.keys)
                        .chain(filters.property.iter().map(|(key, _)| key))
                        .filter(|key| {
                            key.as_str() != "type"
                                && !crate::standalone::properties::task_managed(key)
                        })
                        .collect::<BTreeSet<_>>();
                    // The first row is a custom key, visible only when entered.
                    rows.push(vec![Control::new(EditRule::Key(String::new()), "")]);
                    rows.extend(keys.into_iter().map(|key| {
                        let checked = filters.property.as_ref().is_some_and(|(k, _)| k == key);
                        vec![Control::new(EditRule::Key(key.clone()), key).checked(checked)]
                    }));
                }
                Part::Search => {}
            },
        }
        rows
    }
}

impl AppView {
    pub(super) fn edit_task_filters(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tasks.loaded {
            self.filter_page(Page::Rules, None, w, cx);
        }
    }

    fn filter_page(
        &mut self,
        page: Page,
        target: Option<EditRule>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = match page {
            Page::Properties(_) => Some("Search properties…"),
            Page::Values {
                part: Part::Tags, ..
            } => Some("Search tags…"),
            Page::Values {
                part: Part::Property,
                ..
            } => Some("Search or enter a YAML key…"),
            _ => None,
        };
        let search = if let Some(prompt) = prompt {
            let field = cx.new(|cx| PlainTextEditor::search_field(prompt, self.dark, w, cx));
            let subscription = cx.observe(&field, |app, owner, cx| {
                let Some(Popup {
                    panel: Panel::Rules(picker),
                    ..
                }) = &mut app.tasks.popup
                else {
                    return;
                };
                if picker
                    .search
                    .as_ref()
                    .is_none_or(|(field, _)| *field != owner)
                {
                    return;
                }
                let query = owner.read(cx).input.text().trim().to_owned();
                if picker.query != query {
                    picker.refresh(query);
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
            rows: self.tasks.rule_options(page, || {
                self.explorer
                    .property_values("tags", &self.property_buffers(cx))
            }),
            visible: vec![],
            cursor: (0, 0),
            search,
            query: String::new(),
            scroll: UniformListScrollHandle::new(),
            #[cfg(feature = "markdown-check")]
            bounds: Default::default(),
        };
        picker.refresh(String::new());
        if let Some(action) = target {
            picker.select(&action);
        }
        self.tasks.popup = Some(Popup {
            source: Menu::Rules,
            panel: Panel::Rules(picker),
        });
        cx.notify();
    }

    fn filter_edit(&mut self, action: EditRule, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup {
            panel: Panel::Rules(picker),
            ..
        }) = &self.tasks.popup
        else {
            return;
        };
        let page = picker.page;
        let prefs = &mut self.tasks.prefs;
        let mut focus = None;
        let mut close = false;
        match action {
            EditRule::Back => {
                if page == Page::Rules {
                    self.tasks.close_popup();
                    self.focus_tasks(w, cx);
                } else {
                    self.edit_task_filters(w, cx);
                }
                return;
            }
            EditRule::Quick => return self.task_menu(Menu::Filter, None, w, cx),
            EditRule::Property(origin) => {
                return self.filter_page(
                    Page::Properties(origin),
                    origin.map(EditRule::Choose),
                    w,
                    cx,
                );
            }
            EditRule::Values(Part::Search) => {
                self.tasks.close_popup();
                return self.search_tasks(w, cx);
            }
            EditRule::Choose(part) | EditRule::Values(part) => {
                let origin = if let Page::Properties(origin) = page {
                    origin
                } else {
                    Some(part)
                };
                let has = prefs.filters.property.as_ref().is_none_or(|(_, has)| *has);
                return self.filter_page(Page::Values { part, origin, has }, None, w, cx);
            }
            EditRule::Operator(part) => {
                if let Page::Values {
                    part: Part::Property,
                    ..
                } = page
                {
                    if let Some(Popup {
                        panel: Panel::Rules(picker),
                        ..
                    }) = &mut self.tasks.popup
                        && let Page::Values { has, .. } = &mut picker.page
                    {
                        *has = !*has;
                        cx.notify();
                    }
                    return;
                }
                if part.operator(&prefs.filters) == "is empty" {
                    return self.filter_page(
                        Page::Values {
                            part,
                            origin: Some(part),
                            has: true,
                        },
                        None,
                        w,
                        cx,
                    );
                }
                match part {
                    Part::Property => {
                        if let Some((_, has)) = &mut prefs.filters.property {
                            *has = !*has;
                        }
                    }
                    Part::Due => prefs.filters.due = Due::None,
                    Part::Tags => prefs.filters.tags = vec![String::new()],
                    _ => return,
                }
                prefs.active_filter = None;
                focus = Some(EditRule::Operator(part));
            }
            EditRule::Remove(part) => {
                if part == Part::Search {
                    self.tasks.search = None;
                }
                prefs.filters.remove(part);
                prefs.active_filter = None;
            }
            EditRule::Save => return self.settings_form(Field::Filter, None, w, cx),
            EditRule::Apply(i) => {
                prefs.apply_saved(i, false);
                self.tasks.search = None;
                close = true;
            }
            EditRule::Delete(i) => prefs.apply_saved(i, true),
            EditRule::Clear => {
                prefs.filters = Filters::default();
                prefs.active_filter = None;
                self.tasks.search = None;
            }
            choice => {
                let Page::Values { part, origin, has } = page else {
                    return;
                };
                if choice == EditRule::Range {
                    self.settings_form(Field::From, None, w, cx);
                    if let Some(form) = &mut self.tasks.form {
                        form.replace_filter = origin;
                    }
                    return;
                }
                if let Some(origin) = origin.filter(|p| *p != part) {
                    prefs.filters.remove(origin);
                }
                match choice {
                    EditRule::Priority(value) => toggle(&mut prefs.filters.priority, value),
                    EditRule::Due(value) => prefs.filters.due = value,
                    EditRule::Tag(tag) => prefs.filters.toggle_tag(tag),
                    EditRule::Key(key) => prefs.filters.property = Some((key, has)),
                    _ => return,
                }
                prefs.active_filter = None;
                focus = Some(EditRule::Values(part));
            }
        }
        self.update_view(cx);
        if close {
            self.focus_tasks(w, cx);
        } else {
            self.filter_page(Page::Rules, focus, w, cx);
        }
    }

    fn filter_rule_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup {
            panel: Panel::Rules(picker),
            ..
        }) = &mut self.tasks.popup
        else {
            return;
        };
        if let Some((field, _)) = &picker.search
            && field.read(cx).input.marked().is_some()
        {
            return;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        match key {
            "escape" => self.filter_edit(EditRule::Back, w, cx),
            "enter" | "space" if !event.is_held && (key == "enter" || picker.search.is_none()) => {
                let (i, j) = picker.cursor;
                if let Some(action) = picker
                    .row(i)
                    .and_then(|row| row.get(j))
                    .map(|button| button.action.clone())
                {
                    self.filter_edit(action, w, cx);
                }
            }
            "tab"
                if matches!(
                    picker.page,
                    Page::Values {
                        part: Part::Property,
                        ..
                    }
                ) =>
            {
                self.filter_edit(EditRule::Operator(Part::Property), w, cx);
            }
            "up" | "down" | "left" | "right" | "tab" | "home" | "end" => {
                picker.step(key, m.shift);
                cx.notify();
            }
            _ if picker.search.is_some() => return,
            _ => {}
        }
        cx.stop_propagation();
    }
}
