//! Widget identity is the tab itself. Every layout contains each widget once.
//! Placements are insertion boundaries in the layout before removal.
use super::{Deserialize, Serialize, Settings, Tab};

pub(super) const GAP: f32 = 8.;
pub(super) const HEADER: f32 = 40.;
pub(super) const MIN_PANE: f32 = 96.;

pub(super) fn minimum_height(groups: usize) -> f32 {
    groups as f32 * MIN_PANE + (groups - 1) as f32 * GAP
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Group {
    pub tabs: Vec<Tab>,
    pub active: Tab,
    share: f32,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            tabs: Tab::ALL.to_vec(),
            active: Tab::Outline,
            share: 1.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Placement {
    Insert(usize, usize),
    Split(usize),
}

impl Settings {
    pub(super) fn restore_groups(&mut self) {
        let mut used = [false; Tab::ALL.len()];
        self.groups.retain_mut(|group| {
            group
                .tabs
                .retain(|&t| !std::mem::replace(&mut used[t as usize], true));
            let Some(&first) = group.tabs.first() else {
                return false;
            };
            if !group.tabs.contains(&group.active) {
                group.active = first;
            }
            if !group.share.is_finite() || group.share <= 0. {
                group.share = 1.;
            }
            group.share = group.share.clamp(0.001, 1000.);
            true
        });
        if self.groups.is_empty() {
            self.groups.push(Group::default());
        } else {
            self.groups[0]
                .tabs
                .extend(Tab::ALL.into_iter().filter(|&t| !used[t as usize]));
        }
        // Build 14 stored only the focused widget. Prefer it on migration.
        self.activate(self.tab);
        self.normalize();
    }

    fn normalize(&mut self) {
        let sum: f32 = self.groups.iter().map(|g| g.share).sum();
        let scale = self.groups.len() as f32 / sum;
        for g in &mut self.groups {
            g.share *= scale;
        }
    }

    pub(super) fn position(&self, tab: Tab) -> (usize, usize) {
        self.groups
            .iter()
            .enumerate()
            .find_map(|(i, g)| g.tabs.iter().position(|&t| t == tab).map(|j| (i, j)))
            .expect("validated widget layout")
    }

    pub(super) fn shows(&self, tab: Tab) -> bool {
        self.groups.iter().any(|g| g.active == tab)
    }

    pub(super) fn activate(&mut self, tab: Tab) {
        self.tab = tab;
        let (group, _) = self.position(tab);
        self.groups[group].active = tab;
    }

    pub(super) fn adjacent(&self, backwards: bool, all_groups: bool) -> Tab {
        let (i, j) = self.position(self.tab);
        let tabs = &self.groups[i].tabs;
        if backwards {
            if j != 0 {
                tabs[j - 1]
            } else if all_groups {
                *self.groups[(i + self.groups.len() - 1) % self.groups.len()]
                    .tabs
                    .last()
                    .unwrap()
            } else {
                *tabs.last().unwrap()
            }
        } else if j + 1 < tabs.len() {
            tabs[j + 1]
        } else if all_groups {
            self.groups[(i + 1) % self.groups.len()].tabs[0]
        } else {
            tabs[0]
        }
    }

    pub(super) fn valid(&self, tab: Tab, placement: Placement) -> bool {
        let (i, j) = self.position(tab);
        match placement {
            Placement::Insert(group, at) => self
                .groups
                .get(group)
                .is_some_and(|g| at <= g.tabs.len() && (i != group || (at != j && at != j + 1))),
            Placement::Split(at) => {
                at <= self.groups.len()
                    && (self.groups[i].tabs.len() > 1 || (at != i && at != i + 1))
            }
        }
    }

    pub(super) fn place(&mut self, tab: Tab, placement: Placement) -> bool {
        if !self.valid(tab, placement) {
            return false;
        }
        let (i, j) = self.position(tab);
        if let Placement::Split(at) = placement
            && self.groups[i].tabs.len() == 1
        {
            // Moving a single-widget pane carries its height with it.
            let group = self.groups.remove(i);
            self.groups.insert(at - usize::from(i < at), group);
        } else {
            let from = &mut self.groups[i];
            from.tabs.remove(j);
            if from.active == tab && !from.tabs.is_empty() {
                from.active = from.tabs[j.min(from.tabs.len() - 1)];
            }
            match placement {
                Placement::Insert(group, at) => {
                    let at = at - usize::from(i == group && j < at);
                    self.groups[group].tabs.insert(at, tab);
                    if self.groups[i].tabs.is_empty() {
                        self.groups.remove(i);
                        self.normalize();
                    }
                }
                Placement::Split(at) => {
                    self.groups.insert(
                        at,
                        Group {
                            tabs: vec![tab],
                            active: tab,
                            share: 1.,
                        },
                    );
                }
            }
        }
        self.activate(tab);
        true
    }

    // Constrain the display only. Shrinking a window must not change the
    // preferred proportions or permanently flatten a user's custom split.
    pub(super) fn heights(&self, available: f32) -> Vec<f32> {
        let n = self.groups.len();
        let space = (available - GAP * (n - 1) as f32).max(0.);
        let min = MIN_PANE.min(space / n as f32);
        let mut heights = vec![0.; n];
        let mut remaining = space;
        let mut weight: f32 = self.groups.iter().map(|g| g.share).sum();
        let mut indices: Vec<_> = (0..n).collect();
        indices.sort_by(|&a, &b| self.groups[a].share.total_cmp(&self.groups[b].share));
        for (k, i) in indices.into_iter().enumerate() {
            let share = self.groups[i].share;
            let h = if k + 1 == n {
                remaining
            } else {
                (remaining * share / weight).max(min)
            };
            heights[i] = h;
            remaining -= h;
            weight -= share;
        }
        heights
    }

    pub(super) fn resize_pair(&mut self, upper: usize, heights: &[f32], delta: f32) {
        let pair = heights[upper] + heights[upper + 1];
        if pair < MIN_PANE * 2. {
            return;
        }
        let top = (heights[upper] + delta).clamp(MIN_PANE, pair - MIN_PANE);
        for (group, h) in self.groups.iter_mut().zip(heights) {
            group.share = *h;
        }
        self.groups[upper].share = top;
        self.groups[upper + 1].share = pair - top;
        self.normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GAP,
        Placement::*,
        Settings,
        Tab::{self, *},
    };
    fn widgets(s: &Settings) -> Vec<Vec<Tab>> {
        s.groups.iter().map(|g| g.tabs.clone()).collect()
    }
    fn check(s: &Settings) {
        let mut tabs: Vec<_> = s
            .groups
            .iter()
            .flat_map(|g| g.tabs.iter().copied())
            .collect();
        tabs.sort_by_key(|t| *t as usize);
        assert_eq!(tabs, Tab::ALL);
        assert!(s.shows(s.tab));
        assert!(
            s.groups
                .iter()
                .all(|g| g.tabs.contains(&g.active) && g.share > 0.)
        );
        for h in [192., 360., 512., 1120.] {
            let hs = s.heights(h);
            assert!((hs.iter().sum::<f32>() + (hs.len() - 1) as f32 * GAP - h).abs() < 0.01);
            assert!(
                hs.iter()
                    .all(|v| *v > 0. && (*v >= 95.98 || h < super::minimum_height(hs.len())))
            );
        }
    }

    #[test]
    fn drag_splits_merges_reorders_without_adjacent_swaps_or_lost_widgets() {
        let mut s = Settings::default();
        assert!(s.place(Checklist, Insert(0, 0)));
        assert_eq!(
            widgets(&s),
            [vec![Checklist, Outline, Links, Properties, Calendar]]
        );
        assert!(s.place(Links, Split(1)));
        assert!(s.place(Checklist, Split(1)));
        assert_eq!(
            widgets(&s),
            [
                vec![Outline, Properties, Calendar],
                vec![Checklist],
                vec![Links]
            ]
        );
        s.resize_pair(0, &s.heights(800.), 61.);
        let mid = s.heights(800.)[1];
        for i in [1, 2] {
            let old = s.clone();
            assert!(!s.place(Checklist, Split(i)));
            assert_eq!(s, old);
        }
        assert!(s.place(Checklist, Split(3)));
        assert_eq!(s.heights(800.)[2], mid);
        assert!(s.place(Links, Insert(0, 0)));
        assert_eq!(
            widgets(&s),
            [vec![Links, Outline, Properties, Calendar], vec![Checklist]]
        );
        assert_eq!(s.groups[0].active, Links);
        assert!(s.place(Links, Insert(1, 1)));
        assert_eq!(s.groups[0].active, Outline);
        assert_eq!(s.groups[1].active, Links);
        check(&s);
    }

    #[test]
    fn moving_and_resizing_any_widget_always_preserves_the_layout_invariants() {
        let mut s = Settings::default();
        let mut seed = 42u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed as usize >> 16) % n
        };
        for _ in 0..5000 {
            let t = Tab::ALL[next(Tab::ALL.len())];
            let n = s.groups.len();
            match next(3) {
                0 => {
                    s.place(t, Split(next(n + 2)));
                }
                1 if n > 1 => {
                    s.resize_pair(next(n - 1), &s.heights(760.), next(1200) as f32 - 600.)
                }
                _ => {
                    s.place(t, Insert(next(n), next(Tab::ALL.len() + 1)));
                }
            }
            check(&s);
        }
    }

    #[test]
    fn migrate_one_tab_and_repair_empty_duplicate_and_missing_widgets() {
        let legacy =
            serde_json::from_str::<Settings>(r#"{"shown":true,"width":365,"tab":"links"}"#)
                .unwrap()
                .validated();
        assert!(legacy.shown && legacy.shows(Links));
        assert_eq!(legacy.groups.len(), 1);
        assert_eq!(legacy.width, 365.);
        let saved = r#"{"tab":"properties","groups":[
            {"active":"outline","tabs":["links","links"],"share":0},
            {"active":"links","tabs":["links"],"share":2},
            {"active":"checklist","tabs":["checklist","properties"],"share":-1}]}"#;
        let s = serde_json::from_str::<Settings>(saved).unwrap().validated();
        assert_eq!(
            widgets(&s),
            [vec![Links, Outline, Calendar], vec![Checklist, Properties]]
        );
        assert!(s.shows(Links) && s.shows(Properties));
        check(&s);
    }
}
