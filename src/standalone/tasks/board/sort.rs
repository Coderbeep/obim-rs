//! Board order is a per-folder display preference. Never rewrite a task or
//! the manual sequence when changing these rules.
use super::{Ordering, TaskNote};
use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{CollatorOptions, Strength},
};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    Title,
    Priority,
    Due,
    Created,
    Modified,
    Tag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Ascending,
    Descending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub field: Sort,
    pub direction: Direction,
}

impl Sort {
    pub const ALL: [Self; 6] = [
        Self::Title,
        Self::Priority,
        Self::Due,
        Self::Created,
        Self::Modified,
        Self::Tag,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Due => "Due date",
            Self::Priority => "Priority",
            Self::Title => "Title",
            Self::Created => "Created",
            Self::Modified => "Modified",
            Self::Tag => "First Tag",
        }
    }

    pub fn rule(self) -> Rule {
        Rule {
            field: self,
            direction: if matches!(self, Self::Created | Self::Modified) {
                Direction::Descending
            } else {
                Direction::Ascending
            },
        }
    }

    pub fn order(self, direction: Direction) -> &'static str {
        let labels = match self {
            Self::Title | Self::Tag => ["A to Z", "Z to A"],
            Self::Priority => ["High first", "Low first"],
            Self::Due => ["Earliest first", "Latest first"],
            Self::Created | Self::Modified => ["Oldest first", "Newest first"],
        };
        labels[usize::from(direction == Direction::Descending)]
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Stored")]
pub struct Sorting {
    #[serde(rename = "sortRules")]
    rules: Vec<Rule>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Stored {
    #[serde(alias = "sort_rules")]
    sort_rules: Option<Vec<Rule>>,
    sort: Option<String>,
    reverse: bool,
    sort_direction: Option<Direction>,
}

impl TryFrom<Stored> for Sorting {
    type Error = &'static str;
    fn try_from(saved: Stored) -> Result<Self, Self::Error> {
        let rules = if let Some(rules) = saved.sort_rules {
            if rules.len() > Sort::ALL.len()
                || rules
                    .iter()
                    .enumerate()
                    .any(|(i, r)| rules[..i].iter().any(|x| x.field == r.field))
            {
                return Err("Each sort field may appear only once.");
            }
            rules
        } else if let Some(field) = saved.sort
            && !matches!(field.as_str(), "Manual" | "custom")
        {
            // Migrate the native Sort enum and reverse flag, including the
            // original ascending default for Created and Modified.
            let field = serde_json::from_value(field.to_ascii_lowercase().into())
                .map_err(|_| "Unknown task sort field.")?;
            let direction = saved.sort_direction.unwrap_or(if saved.reverse {
                Direction::Descending
            } else {
                Direction::Ascending
            });
            vec![Rule { field, direction }]
        } else {
            vec![]
        };
        Ok(Self { rules })
    }
}

impl Sorting {
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn available(&self, index: usize, field: Sort) -> bool {
        index <= self.rules.len()
            && !self
                .rules
                .iter()
                .enumerate()
                .any(|(i, r)| r.field == field && index != i)
    }

    pub fn select(&mut self, index: usize, field: Sort) {
        if self.available(index, field) {
            if let Some(rule) = self.rules.get_mut(index) {
                *rule = field.rule();
            } else {
                self.rules.push(field.rule());
            }
        }
    }

    pub fn set_order(&mut self, index: usize, direction: Direction) {
        if let Some(rule) = self.rules.get_mut(index) {
            rule.direction = direction;
        }
    }

    pub fn swap(&mut self, a: usize, b: usize) {
        if a.max(b) < self.rules.len() {
            self.rules.swap(a, b);
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.rules.len() {
            self.rules.remove(index);
        }
    }

    pub fn summary(&self) -> String {
        if self.rules.is_empty() {
            return "Sort by".to_owned();
        }
        let fields = self
            .rules
            .iter()
            .map(|r| r.field.label())
            .collect::<Vec<_>>()
            .join(", ");
        format!("Sort by {fields}")
    }

    pub(super) fn compare(&self, a: &TaskNote, b: &TaskNote) -> Ordering {
        let (x, y) = (&a.fields, &b.fields);
        for &Rule { field, direction } in &self.rules {
            let order = match field {
                Sort::Due => compare(x.due, y.due, direction, Ord::cmp),
                Sort::Priority => compare(x.priority, y.priority, direction, Ord::cmp),
                Sort::Created => compare(a.created, b.created, direction, Ord::cmp),
                Sort::Modified => compare(Some(a.modified), Some(b.modified), direction, Ord::cmp),
                Sort::Title => {
                    compare(Some(&x.title), Some(&y.title), direction, |a, b| text(a, b))
                }
                Sort::Tag => compare(x.tags.first(), y.tags.first(), direction, |a, b| text(a, b)),
            };
            if order != Ordering::Equal {
                return order;
            }
        }
        // Stable sort leaves exact ties in manifest / discovery order.
        Ordering::Equal
    }
}

fn compare<T>(
    a: Option<T>,
    b: Option<T>,
    direction: Direction,
    cmp: impl FnOnce(&T, &T) -> Ordering,
) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if direction == Direction::Descending => cmp(&b, &a),
        (Some(a), Some(b)) => cmp(&a, &b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

fn text(a: &str, b: &str) -> Ordering {
    static COLLATION: LazyLock<Option<[CollatorBorrowed<'static>; 2]>> = LazyLock::new(|| {
        let collator = |strength| {
            let locale = "en".parse::<icu_locale_core::Locale>().ok()?;
            let mut options = CollatorOptions::default();
            options.strength = Some(strength);
            Collator::try_new(CollatorPreferences::from(locale), options).ok()
        };
        Some([collator(Strength::Primary)?, collator(Strength::Tertiary)?])
    });
    if let Some([base, variant]) = &*COLLATION {
        base.compare(a, b).then_with(|| variant.compare(a, b))
    } else {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    }
}

pub(in crate::standalone::tasks) fn agenda(a: &TaskNote, b: &TaskNote) -> Ordering {
    compare(a.fields.due, b.fields.due, Direction::Ascending, Ord::cmp)
        .then_with(|| text(&a.fields.title, &b.fields.title))
        .then_with(|| text(&a.path.to_string_lossy(), &b.path.to_string_lossy()))
}
