//! Calendar groups, workflow columns, saved filters and manual order.
mod agenda;
pub use agenda::{AgendaBucket, AgendaGroup, Review};
mod dependencies;
mod layout;
mod pending;
pub use dependencies::Dependencies;
pub use layout::{
    Assignment, COLORS, Layout, LayoutChange, OrderEdit, Project, ProjectEdit, RemovedPin,
};
pub use pending::PendingLayout;

use super::note::{Date, Key, Priority, Stage, Status, TaskNote, normalize};
use chrono::{Datelike, Days};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::HashMap};
use std::{io, path::Path, sync::Arc};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Due {
    #[default]
    All,
    Overdue,
    Today,
    Week,
    Range(Date, Date),
    None,
}

impl Due {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Any due date",
            Self::Overdue => "Overdue",
            Self::Today => "Today",
            Self::Week => "Today + next 7 days",
            Self::Range(_, _) => "Date range",
            Self::None => "No due date",
        }
    }
}

/// Agenda uses disjoint calendar days. The saved Week filter is the union
/// of Today and the seven following days, including the same weekday next week.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum DueBucket {
    Overdue,
    Today,
    Week,
    Later,
}

impl DueBucket {
    pub fn for_day(due: Date, today: Date) -> Self {
        match (due - today).num_days() {
            ..0 => Self::Overdue,
            0 => Self::Today,
            1..=7 => Self::Week,
            _ => Self::Later,
        }
    }
}

mod sort;
pub use sort::{Direction, Sort, Sorting};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    pub due: Due,
    pub priority: Vec<Option<Priority>>,
    pub tags: Vec<String>,
    pub property: Option<(String, bool)>,
    pub search: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterPart {
    Search,
    Priority,
    Due,
    Tags,
    Property,
}

impl FilterPart {
    pub fn remove_label(self) -> &'static str {
        match self {
            Self::Search => "Clear search",
            Self::Priority => "Remove priority filters",
            Self::Due => "Remove due date filter",
            Self::Tags => "Remove tag filters",
            Self::Property => "Remove YAML property filter",
        }
    }
}

impl Filters {
    pub fn has_tag(&self, tag: &str) -> bool {
        let key = normalize(tag).to_lowercase();
        self.tags.iter().any(|t| normalize(t).to_lowercase() == key)
    }

    pub fn toggle_tag(&mut self, tag: String) {
        let key = normalize(&tag).to_lowercase();
        let count = self.tags.len();
        self.tags.retain(|t| normalize(t).to_lowercase() != key);
        if self.tags.len() == count {
            self.tags.push(tag);
        }
    }

    pub fn remove(&mut self, part: FilterPart) {
        match part {
            FilterPart::Search => self.search.clear(),
            FilterPart::Priority => self.priority.clear(),
            FilterPart::Due => self.due = Due::All,
            FilterPart::Tags => self.tags.clear(),
            FilterPart::Property => self.property = None,
        }
    }

    pub fn chips(&self) -> Vec<(FilterPart, String)> {
        let mut chips = vec![];
        if !self.search.trim().is_empty() {
            chips.push((FilterPart::Search, format!("“{}”", self.search.trim())));
        }
        if !self.priority.is_empty() {
            let label = match self.priority.as_slice() {
                [value] => value.map_or("No priority".to_owned(), |p| {
                    format!("{} priority", p.label())
                }),
                values => format!("{} priorities", values.len()),
            };
            chips.push((FilterPart::Priority, label));
        }
        if self.due != Due::All {
            chips.push((
                FilterPart::Due,
                match self.due {
                    Due::Range(a, b) if a == b => format!("Due {a}"),
                    Due::Range(a, b) => format!("Due {a} to {b}"),
                    Due::Today => "Due today".to_string(),
                    due => due.label().to_string(),
                },
            ));
        }
        if !self.tags.is_empty() {
            chips.push((
                FilterPart::Tags,
                match self.tags.as_slice() {
                    [tag] if tag.is_empty() => "No tags".to_owned(),
                    [tag] => format!("#{tag}"),
                    tags => format!("{} tag filters", tags.len()),
                },
            ));
        }
        if let Some((key, has)) = &self.property {
            chips.push((
                FilterPart::Property,
                format!("{} {key}", if *has { "Has" } else { "Without" }),
            ));
        }
        chips
    }

    pub fn active(&self) -> bool {
        self.has_rules() || !self.search.trim().is_empty()
    }

    pub fn has_rules(&self) -> bool {
        self.due != Due::All
            || !self.priority.is_empty()
            || !self.tags.is_empty()
            || self.property.is_some()
    }

    pub fn matches(&self, task: &TaskNote, today: Date) -> bool {
        let f = &task.fields;
        let bucket = || f.due.map(|date| DueBucket::for_day(date, today));
        let due = match self.due {
            Due::All => true,
            Due::Overdue => bucket() == Some(DueBucket::Overdue),
            Due::Today => bucket() == Some(DueBucket::Today),
            Due::Week => matches!(bucket(), Some(DueBucket::Today | DueBucket::Week)),
            Due::Range(start, end) => f.due.is_some_and(|date| date >= start && date <= end),
            Due::None => f.due.is_none(),
        };
        due && (self.priority.is_empty() || self.priority.contains(&f.priority))
            && (self.tags.is_empty()
                || (f.tags.is_empty() && self.has_tag(""))
                || f.tags.iter().any(|tag| self.has_tag(tag)))
            && self
                .property
                .as_ref()
                .is_none_or(|(key, has)| task.keys.contains(key) == *has)
            && task.matches(&self.search.trim().to_lowercase())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedFilter {
    pub name: String,
    pub filters: Filters,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TaskPanel {
    #[default]
    Day,
    Agenda,
    Pinned,
}

/// Recheck the civil day after travel or a wall-clock change without
/// rescanning or notifying the view every minute. Wake at midnight itself
/// when possible. A missing midnight falls back to the bounded recheck.
pub fn day_check<Tz: chrono::TimeZone>(now: chrono::DateTime<Tz>) -> (Date, std::time::Duration) {
    let day = now.date_naive();
    let limit = std::time::Duration::from_secs(60);
    let delay = day
        .succ_opt()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .and_then(|t| t.and_local_timezone(now.timezone()).earliest())
        .and_then(|t| (t - now).to_std().ok())
        .filter(|delay| !delay.is_zero())
        .unwrap_or(limit)
        .min(limit);
    (day, delay)
}

pub fn calendar_date(day: Date) -> bool {
    (100..=9999).contains(&day.year())
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub project: String,
    pub calendar_day: Option<Date>,
    pub task_panel: TaskPanel,
    // Revealing an inspector item must not unhide its project in the manifest.
    #[serde(skip)]
    pub revealed_project: Option<String>,
    pub filters: Filters,
    pub saved: Vec<SavedFilter>,
    #[serde(flatten)]
    pub sorting: Sorting,
    pub active_filter: Option<String>,
    pub hide_days: u64,
    pub hover: bool,
    pub collapsed: std::collections::HashSet<Stage>,
    pub expanded: std::collections::HashSet<Key>,
}

impl Preferences {
    pub fn save_filter(&mut self, name: &str) -> io::Result<()> {
        let name = normalize(name);
        if name.is_empty() {
            return Err(io::Error::other("Enter a filter name."));
        }
        if self
            .saved
            .iter()
            .any(|s| s.name.to_lowercase() == name.to_lowercase())
        {
            return Err(io::Error::other("A filter with that name already exists."));
        }
        self.active_filter = Some(name.clone());
        self.saved.push(SavedFilter {
            name,
            filters: self.filters.clone(),
        });
        if self.saved.len() > 50 {
            self.saved.drain(..self.saved.len() - 50);
        }
        Ok(())
    }

    pub fn project_visible(&self, project: &Project) -> bool {
        !project.hidden || self.revealed_project.as_ref() == Some(&project.name)
    }

    pub fn status_visible(&self, task: &TaskNote, today: Date) -> bool {
        match task.status {
            Status::Cancelled => false,
            Status::Done if self.hide_days > 0 => !task
                .closed
                .zip(today.checked_sub_days(Days::new(self.hide_days)))
                .is_some_and(|(date, cutoff)| date <= cutoff),
            Status::Open | Status::Done => true,
        }
    }

    pub fn manual(&self) -> bool {
        !self.filters.active() && self.sorting.rules().is_empty()
    }

    pub fn apply_saved(&mut self, i: usize, remove: bool) {
        let Some(filter) = self.saved.get(i) else {
            return;
        };
        if remove {
            if self.active_filter.as_ref() == Some(&filter.name) {
                self.active_filter = None;
            }
            self.saved.remove(i);
        } else if self.active_filter.as_ref() == Some(&filter.name) {
            self.filters = Filters::default();
            self.active_filter = None;
        } else {
            self.filters = filter.filters.clone();
            self.active_filter = Some(filter.name.clone());
        }
    }
}

pub struct Group {
    pub stage: Stage,
    pub tasks: Vec<Arc<TaskNote>>,
}

#[derive(Default)]
pub struct Projection {
    pub projects: Vec<Project>,
    pub ordered: Vec<Arc<TaskNote>>,
    pub dependencies: Dependencies,
    pub groups: Vec<Group>,
    pub calendar_counts: HashMap<Date, usize>,
}

/// Menus place a task at the top. Drops can also target an existing row
/// or the end of the lane.
#[derive(Clone, Copy)]
pub enum Insertion<'a> {
    First,
    Before(&'a Path),
    Last,
}

impl Projection {
    /// Project membership in Markdown is case-insensitive. Use the spelling
    /// from the layout for tabs and temporary visibility.
    pub fn project(&self, name: &str) -> Option<&Project> {
        let key = name.to_lowercase();
        self.projects.iter().find(|p| p.name.to_lowercase() == key)
    }

    /// The inspector needs the same live notes and order as the board, but
    /// browsing the calendar must not select a project or apply board filters.
    pub fn workspace(mut notes: Vec<Arc<TaskNote>>, layout: &Layout) -> Self {
        let positions: HashMap<_, _> = layout
            .order
            .iter()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        // Keep unlisted files before the ordered ones, as in Obim.
        notes.sort_by_key(|t| positions.get(&t.path).copied());
        let mut calendar_counts = HashMap::new();
        for note in &notes {
            if note.status == Status::Open
                && let Some(due) = note.fields.due
            {
                *calendar_counts.entry(due).or_default() += 1;
            }
        }
        Self {
            dependencies: Dependencies::new(&notes),
            ordered: notes,
            calendar_counts,
            ..Default::default()
        }
    }

    pub fn build(
        notes: Vec<Arc<TaskNote>>,
        layout: &Layout,
        prefs: &mut Preferences,
        today: Date,
    ) -> Self {
        let projects = layout.with_discovered(&notes);
        if prefs
            .revealed_project
            .as_ref()
            .is_some_and(|name| name != &prefs.project)
        {
            prefs.revealed_project = None;
        }
        let visible = |p: &&Project| prefs.project_visible(p);
        if !projects
            .iter()
            .filter(visible)
            .any(|p| p.name.to_lowercase() == prefs.project.to_lowercase())
        {
            prefs.project = projects
                .iter()
                .find(visible)
                .map(|p| p.name.clone())
                .unwrap_or_default();
        }
        let workspace = Self::workspace(notes, layout);
        let pinned = |t: &TaskNote| layout.pins.contains(&t.path) && t.status == Status::Open;
        let mut groups: Vec<_> = Stage::COLUMNS
            .into_iter()
            .map(|stage| Group {
                stage,
                tasks: vec![],
            })
            .collect();
        let project = prefs.project.to_lowercase();
        for note in &workspace.ordered {
            if note.fields.project.to_lowercase() != project
                || !prefs.status_visible(note, today)
                || !prefs.filters.matches(note, today)
            {
                continue;
            }
            groups[note.column() as usize].tasks.push(note.clone());
        }
        for group in &mut groups {
            group.tasks.sort_by(|a, b| {
                if group.stage == Stage::Done {
                    b.closed
                        .cmp(&a.closed)
                        .then_with(|| b.modified.cmp(&a.modified))
                } else {
                    pinned(b)
                        .cmp(&pinned(a))
                        .then_with(|| prefs.sorting.compare(a, b))
                }
            });
        }
        Self {
            projects,
            groups,
            ..workspace
        }
    }

    /// Resolve the destination against the complete sequence, then fill only
    /// active slots. Cancelled notes retain their position for reopening.
    pub fn order_after(
        &self,
        task: &TaskNote,
        project: &str,
        stage: Stage,
        insertion: Insertion<'_>,
    ) -> Vec<Key> {
        let remaining: Vec<_> = self
            .ordered
            .iter()
            .filter(|t| t.path != task.path && t.status != Status::Cancelled)
            .collect();
        let project = project.to_lowercase();
        let belongs = |n: &&Arc<TaskNote>| {
            n.fields.project.to_lowercase() == project
                && n.status != Status::Cancelled
                && n.column() == stage
        };
        let anchor = match insertion {
            Insertion::First => Some(0),
            Insertion::Before(path) => self.ordered.iter().position(|n| n.path.as_ref() == path),
            Insertion::Last => None,
        }
        .and_then(|i| {
            self.ordered[i..]
                .iter()
                .find(|t| t.path != task.path && belongs(t))
        });
        let index = anchor
            .and_then(|a| remaining.iter().position(|t| t.path == a.path))
            .or_else(|| remaining.iter().rposition(belongs).map(|i| i + 1))
            .unwrap_or_default();
        let mut paths: Vec<_> = remaining.iter().map(|t| t.path.clone()).collect();
        paths.insert(index, task.path.clone());
        let mut result = Vec::with_capacity(paths.len());
        let mut next = paths.into_iter();
        if !self.ordered.iter().any(|t| t.path == task.path) {
            // A newly created file adds one active slot before the saved
            // sequence. Only active paths move through the remaining slots.
            result.push(next.next().unwrap());
        }
        result.extend(self.ordered.iter().map(|t| {
            if t.status == Status::Cancelled {
                t.path.clone()
            } else {
                next.next().unwrap()
            }
        }));
        result
    }
}
#[cfg(test)]
mod tests;
