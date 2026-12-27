//! A pane owns presentation order and a single visible editor. Exactly one
//! pane's selection is the foreground document held by AppView.
use super::*;
use obim_native_editor::ui::{HitBox, metrics};
use std::cell::Cell;

pub(in crate::standalone) struct Pane {
    /// Runtime identity survives tab replacements and pane reordering.
    pub id: uuid::Uuid,
    pub tabs: Vec<EntityId>,
    pub active: EntityId,
    pub share: f32,
    pub scroll: ScrollHandle,
    pub width: Cell<(Pixels, bool)>,
    /// Expected remaining tab count and width while the pointer is closing a row.
    pub frozen_width: Cell<Option<(usize, f32)>>,
    pub anchor: MenuTrigger,
    pub options: MenuTrigger,
    pub bounds: HitBox,
    pub body: HitBox,
    pub(super) toolbar: HitBox,
    /// Horizontal offset before opening a temporary split preview.
    pub(super) start: Cell<f32>,
}

impl Pane {
    pub fn new(id: EntityId) -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            tabs: vec![id],
            active: id,
            share: 1.,
            scroll: ScrollHandle::new(),
            width: Default::default(),
            frozen_width: Cell::new(None),
            anchor: MenuTrigger::default(),
            options: MenuTrigger::default(),
            bounds: Default::default(),
            body: Default::default(),
            toolbar: Default::default(),
            start: Default::default(),
        }
    }

    pub fn reveal(&self) {
        if let Some(i) = self.tabs.iter().position(|t| *t == self.active) {
            self.scroll.scroll_to_item(i);
        }
    }

    fn remove(&mut self, i: usize) {
        let removed = self.tabs.remove(i);
        if removed == self.active && !self.tabs.is_empty() {
            self.active = self.tabs[i.saturating_sub(1)];
        }
        self.reveal();
    }
}

impl Tabs {
    pub fn order(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.panes.iter().flat_map(|pane| pane.tabs.iter().copied())
    }

    pub(in crate::standalone) fn position(&self, id: EntityId) -> Option<(usize, usize)> {
        self.panes
            .iter()
            .enumerate()
            .find_map(|(i, pane)| pane.tabs.iter().position(|&t| t == id).map(|j| (i, j)))
    }

    pub(super) fn pane(&self, id: EntityId) -> &Pane {
        &self.panes[self.position(id).expect("tab belongs to a pane").0]
    }

    pub fn reveal(&self, id: EntityId) {
        if let Some((i, j)) = self.position(id) {
            if self.combined.get() {
                if i != 0 {
                    self.panes[i].scroll.scroll_to_item(j);
                }
                let offset = self.panes[..i].iter().map(|p| p.tabs.len()).sum::<usize>();
                self.panes[0].scroll.scroll_to_item(offset + j);
            } else {
                self.panes[i].scroll.scroll_to_item(j);
            }
        }
    }

    pub(super) fn activate(&mut self, id: EntityId) -> bool {
        let Some((i, _)) = self.position(id) else {
            return false;
        };
        self.panes[i].active = id;
        self.reveal(id);
        true
    }

    pub fn replace(&mut self, old: EntityId, new: EntityId) {
        let (i, j) = self.position(old).expect("active tab");
        self.untitled.remove(&old);
        if self.close_placeholder == Some(old) {
            self.close_placeholder = None;
        }
        self.transfer_history(old, new);
        self.panes[i].tabs[j] = new;
        if self.panes[i].active == old {
            self.panes[i].active = new;
            if !self.combined() {
                self.reveal(new);
            }
        }
        self.cancel();
    }

    pub fn forget(&mut self, id: EntityId) {
        if self.close_placeholder == Some(id) {
            self.close_placeholder = None;
        }
        self.history.remove(&id);
        self.navigating.remove(&id);
        self.untitled.remove(&id);
        self.parked.remove(&id);
        if let Some((i, j)) = self.position(id) {
            self.panes[i].remove(j);
            if self.panes[i].tabs.is_empty() {
                self.panes.remove(i);
                self.normalize();
            }
        }
    }

    pub(super) fn neighbor(&self, id: EntityId) -> Option<EntityId> {
        let (i, j) = self.position(id)?;
        let tabs = &self.panes[i].tabs;
        if tabs.len() > 1 {
            Some(tabs[if j > 0 { j - 1 } else { 1 }])
        } else {
            self.panes
                .get(if i > 0 { i - 1 } else { 1 })
                .map(|p| p.active)
        }
    }

    pub(super) fn normalize(&mut self) {
        let total: f32 = self.panes.iter().map(|p| p.share).sum();
        let scale = self.panes.len() as f32 / total;
        for pane in &mut self.panes {
            pane.share *= scale;
        }
    }
}

// The divider has a much wider pointer target than its painted line.
pub(in crate::standalone) const GAP: f32 = 1.;
pub(super) const MIN_TAB: f32 = 38.;
pub(super) const TAB_HEIGHT: f32 = 32.;
pub(super) const TAB_GAP: f32 = 3.;
pub(super) const BUTTON_GAP: f32 = 4.;
pub(super) const SMALL_BUTTON: f32 = 20.;
pub(super) const SMALL_GAP: f32 = 2.;

// All tabs and a selectable icon with Close always fit. Give the board
// and inspector their own buttons as space returns. The remaining actions
// are available in All tabs, even at the minimum independent pane width.
const fn strip_width(tab: f32, buttons: f32, button: f32, gap: f32) -> f32 {
    tab + buttons * (button + gap) + 2. * gap
}
pub(super) const TITLED_COLUMN: f32 = strip_width(72., 3., metrics::COMPACT, BUTTON_GAP);
pub(super) const SMALL_COLUMN: f32 = strip_width(MIN_TAB, 3., SMALL_BUTTON, SMALL_GAP);
pub(super) const ONE_EXTRA: f32 = strip_width(MIN_TAB, 2., SMALL_BUTTON, SMALL_GAP);
pub(in crate::standalone) const MIN_COLUMN: f32 = strip_width(MIN_TAB, 1., SMALL_BUTTON, SMALL_GAP);

// All indices are insertion boundaries in the original order, before removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::standalone) enum Placement {
    Insert(usize, usize),
    Split(usize),
}

impl Tabs {
    pub fn combined(&self) -> bool {
        self.combined.get()
    }

    pub fn active_in(&self, column: usize, foreground: EntityId) -> EntityId {
        if self.combined() {
            foreground
        } else {
            self.panes[column].active
        }
    }

    pub(super) fn header_count(&self) -> usize {
        if self.combined() { 1 } else { self.panes.len() }
    }

    pub(super) fn header_len(&self, i: usize) -> usize {
        if self.combined() {
            self.parked.len() + 1
        } else {
            self.panes[i].tabs.len()
        }
    }

    pub(super) fn header_target(&self, bar: usize, index: usize) -> Placement {
        if !self.combined() {
            return Placement::Insert(bar, index);
        }
        let mut at = index;
        for (i, pane) in self.panes.iter().enumerate() {
            if at < pane.tabs.len() || i + 1 == self.panes.len() {
                return Placement::Insert(i, at);
            }
            at -= pane.tabs.len();
        }
        unreachable!("one pane always remains")
    }

    /// The neighboring boundary of a one-tab column means moving across its
    /// divider. The outer boundary on its own side is a no-op, as in Obim.
    pub(super) fn move_boundary(&self, from: usize, at: usize) -> usize {
        if at == from {
            at.saturating_sub(1)
        } else if at == from + 1 {
            (at + 1).min(self.panes.len())
        } else {
            at
        }
    }

    pub(in crate::standalone) fn valid(&self, id: EntityId, target: Placement) -> bool {
        let Some((i, j)) = self.position(id) else {
            return false;
        };
        match target {
            Placement::Insert(k, at) => self
                .panes
                .get(k)
                .is_some_and(|p| at <= p.tabs.len() && (i != k || (j != at && j + 1 != at))),
            Placement::Split(at) => {
                let to = self.move_boundary(i, at);
                at <= self.panes.len() && (self.panes[i].tabs.len() > 1 || (to != i && to != i + 1))
            }
        }
    }

    pub fn place(&mut self, id: EntityId, target: Placement) -> bool {
        if !self.valid(id, target) {
            return false;
        }
        let (i, j) = self.position(id).unwrap();
        match target {
            Placement::Insert(k, at) if i == k => {
                let tabs = &mut self.panes[i].tabs;
                tabs.remove(j);
                tabs.insert(at - usize::from(j < at), id);
            }
            Placement::Insert(k, at) => {
                self.panes[i].remove(j);
                self.panes[k].tabs.insert(at, id);
                self.panes[k].active = id;
                if self.panes[i].tabs.is_empty() {
                    self.panes.remove(i);
                    self.normalize();
                }
            }
            Placement::Split(at) if self.panes[i].tabs.len() == 1 => {
                let to = self.move_boundary(i, at);
                let pane = self.panes.remove(i);
                self.panes.insert(to - usize::from(i < to), pane);
            }
            Placement::Split(at) => {
                self.panes[i].remove(j);
                self.panes.insert(at, Pane::new(id));
            }
        }
        self.reveal(id);
        true
    }

    pub(in crate::standalone) fn can_split(&self) -> bool {
        if self.combined() {
            return false;
        }
        let n = self.panes.len();
        let width = zoom::base(self.pane_area.get().size.width);
        width >= (n + 1) as f32 * MIN_COLUMN + n as f32 * GAP
    }

    // Only the presentation collapses. Restoring space brings back the same
    // order, widths, selections and live editors.
    pub fn columns(&self, width: f32, board: bool) -> Vec<f32> {
        let n = self.panes.len();
        let free = width - GAP * (n - 1) as f32;
        self.combined
            .set(n > 1 && (board || free < MIN_COLUMN * n as f32));
        if n == 1 || self.combined() {
            return vec![width];
        }
        let mut result = self.distribute(free);
        if let Some(resize) = &self.resize {
            resize.preview(&mut result);
        }
        result
    }

    pub(super) fn distribute(&self, free: f32) -> Vec<f32> {
        let n = self.panes.len();
        let mut result = vec![0.; n];
        let mut remain = free;
        let mut weight: f32 = self.panes.iter().map(|p| p.share).sum();
        let mut indices: Vec<_> = (0..n).collect();
        indices.sort_by(|&a, &b| self.panes[a].share.total_cmp(&self.panes[b].share));
        for (j, i) in indices.into_iter().enumerate() {
            let share = self.panes[i].share;
            let w = if j + 1 == n {
                remain
            } else {
                (remain * share / weight).max(MIN_COLUMN)
            };
            result[i] = w;
            remain -= w;
            weight -= share;
        }
        result
    }

    pub(in crate::standalone) fn resize_pair_key(
        &mut self,
        mut widths: Vec<f32>,
        i: usize,
        key: &str,
    ) {
        if i + 1 >= widths.len() {
            return;
        }
        let pair = widths[i] + widths[i + 1];
        let target = chrome::resized(widths[i], 0., pair, pair / 2., false, key);
        let delta = target - widths[i];
        adjust(&mut widths, i, delta);
        self.resize_columns(&widths);
    }

    pub(super) fn resize_columns(&mut self, widths: &[f32]) {
        if widths.len() != self.panes.len() {
            return;
        }
        for (pane, width) in self.panes.iter_mut().zip(widths) {
            pane.share = *width;
        }
        self.normalize();
    }
}

pub(super) fn adjust(widths: &mut [f32], left: usize, delta: f32) {
    if left + 1 >= widths.len() {
        return;
    }
    let pair = widths[left] + widths[left + 1];
    let min = (pair / 3.).clamp(MIN_COLUMN, 260.).min(pair / 2.);
    widths[left] = (widths[left] + delta).clamp(min, pair - min);
    widths[left + 1] = pair - widths[left];
}
