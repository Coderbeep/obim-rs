//! Obim stores relative sizes for Files, Bookmarks and Recent. Collapsed
//! sections keep their last weight while their visible neighbors share space.
use serde::{Deserialize, Serialize};

pub(super) const HEADING: f32 = 32.;
const MINIMUM: [f32; 3] = [96., 72., 72.];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub(super) struct Sections {
    pub files: bool,
    pub bookmarks: bool,
    pub recent: bool,
    pub weights: [f32; 3],
}

impl Default for Sections {
    fn default() -> Self {
        Self {
            files: true,
            bookmarks: true,
            recent: false,
            weights: [2., 1., 1.],
        }
    }
}

impl Sections {
    fn open(self) -> [bool; 3] {
        [self.files, self.bookmarks, self.recent]
    }

    pub fn validated(mut self) -> Self {
        if self
            .weights
            .iter()
            .any(|w| !w.is_finite() || !(0.0001..=4.001).contains(w))
        {
            self.weights = Self::default().weights;
        }
        self
    }

    /// The minimums include the headers. Tiny windows surrender unused body
    /// space first, keeping the headings and at least one Files row available.
    pub fn heights(self, height: f32) -> [f32; 3] {
        let mut open = self.open();
        let mut result = [HEADING; 3];
        let count = open.iter().filter(|&&b| b).count();
        if count == 0 {
            return result;
        }
        let mut room = (height - (3 - count) as f32 * HEADING).max(0.);
        let min: f32 = (0..3).filter(|&i| open[i]).map(|i| MINIMUM[i]).sum();
        if room < min {
            let mut body = (height - 3. * HEADING).max(0.);
            let mut slots = count;
            if open[0] {
                let first = (body / count as f32).max(24.).min(body);
                result[0] += first;
                body -= first;
                slots -= 1;
            }
            for i in 1..3 {
                if open[i] {
                    result[i] += body / slots as f32;
                }
            }
            return result;
        }
        loop {
            let weight: f32 = (0..3).filter(|&i| open[i]).map(|i| self.weights[i]).sum();
            if weight == 0. {
                break;
            }
            let share = room / weight;
            if let Some(i) = (0..3).find(|&i| open[i] && self.weights[i] * share < MINIMUM[i]) {
                result[i] = MINIMUM[i];
                room -= result[i];
                open[i] = false;
            } else {
                for i in 0..3 {
                    if open[i] {
                        result[i] = self.weights[i] * share;
                    }
                }
                break;
            }
        }
        result
    }

    pub fn divider(self, below: usize, height: f32) -> Option<Divider> {
        let open = self.open();
        if !open[below] {
            return None;
        }
        let above = (0..below).rev().find(|&i| open[i])?;
        let heights = self.heights(height);
        let low = MINIMUM[above] - heights[above];
        let high = heights[below] - MINIMUM[below];
        if low >= high {
            return None;
        }
        Some(Divider {
            above,
            below,
            heights,
            initial: self,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Divider {
    above: usize,
    below: usize,
    heights: [f32; 3],
    initial: Sections,
}

impl Divider {
    pub fn moved(self, delta: f32) -> Sections {
        let Self {
            above,
            below,
            mut heights,
            mut initial,
        } = self;
        let delta = delta.clamp(
            MINIMUM[above] - heights[above],
            heights[below] - MINIMUM[below],
        );
        heights[above] += delta;
        heights[below] -= delta;
        let open = initial.open();
        let total: f32 = (0..3).filter(|&i| open[i]).map(|i| heights[i]).sum();
        let weight: f32 = (0..3)
            .filter(|&i| open[i])
            .map(|i| initial.weights[i])
            .sum();
        for i in 0..3 {
            if open[i] {
                initial.weights[i] = heights[i] / total * weight;
            }
        }
        initial
    }
}
