//! Transient board geometry. A view owns its gesture and discards it
//! when the underlying scene changes. Pointer routing, drawing, modifiers
//! and committing or cancelling a gesture remain with the host.
use crate::{
    Endpoint, Scene,
    geometry::{Camera, Curve, Pt, Rect, Side},
};
use std::collections::HashSet;

/// Pan starts in local view units. Other gesture points are in world units.
#[derive(Debug)]
pub enum Gesture {
    Pan {
        start: Pt,
        center: Pt,
    },
    Box {
        start: Pt,
        end: Pt,
        original: HashSet<usize>,
    },
    Move {
        start: Pt,
        nodes: HashSet<usize>,
        crossing: Vec<usize>,
        delta: Pt,
        duplicate: bool,
    },
    Resize {
        start: Pt,
        node: usize,
        handle: Pt,
        rect: Rect,
    },
    Connect {
        node: usize,
        side: Side,
        // A selected wire can move either end without losing its label,
        // arrowheads, ID, custom color or plugin metadata.
        original: Option<(usize, Endpoint, Pt)>,
        end: Pt,
        target: Option<(usize, Side)>,
    },
}

impl Gesture {
    /// Update a preview from a local point without editing the document.
    /// A constrained move locks to one axis. A constrained resize retains
    /// the aspect ratio. Pen samples use the independent ink API.
    pub fn drag(
        &mut self,
        scene: &Scene,
        camera: &mut Camera,
        selected: &mut HashSet<usize>,
        local: Pt,
        constrained: bool,
    ) {
        let p = camera.world(local);
        match self {
            Gesture::Pan { start, center } => {
                camera.center = *center - (local - *start) / camera.zoom
            }
            Gesture::Box {
                start,
                end,
                original,
            } => {
                *end = p;
                selected.clone_from(original);
                selected.extend(scene.cards().query(Rect::new(*start, p)));
            }
            Gesture::Move { start, delta, .. } => {
                let mut d = p - *start;
                if d.length() * camera.zoom < 2. {
                    d = Pt::default();
                }
                if constrained {
                    if d.x.abs() >= d.y.abs() {
                        d.y = 0.;
                    } else {
                        d.x = 0.;
                    }
                }
                *delta = d.round();
            }
            Gesture::Resize {
                node,
                start,
                handle,
                rect,
            } => {
                let Some(old) = scene.nodes().get(*node).map(|n| n.rect) else {
                    return;
                };
                *rect = if (p - *start).length() * camera.zoom < 2. {
                    old
                } else {
                    old.resized(*handle, p - *start, constrained)
                };
            }
            Gesture::Connect {
                node, end, target, ..
            } => {
                *end = p;
                *target = scene.connection_target(p, *node, 12. / camera.zoom);
            }
        }
    }
}

impl Scene {
    /// Resolve group contents and crossing wires once, at gesture start.
    pub fn begin_move(&self, start: Pt, selected: &HashSet<usize>, duplicate: bool) -> Gesture {
        let nodes = self.with_contents(selected);
        Gesture::Move {
            start,
            crossing: self.crossing(&nodes),
            nodes,
            delta: Pt::default(),
            duplicate,
        }
    }

    pub fn preview_rect(&self, i: usize, gesture: Option<&Gesture>) -> Option<Rect> {
        let r = self.nodes.get(i)?.rect;
        Some(match gesture {
            Some(Gesture::Move { nodes, delta, .. }) if nodes.contains(&i) => r.translated(*delta),
            Some(Gesture::Resize { node, rect, .. }) if *node == i => *rect,
            _ => r,
        })
    }

    pub fn preview_curve(&self, i: usize, gesture: Option<&Gesture>) -> Option<Curve> {
        let (a, b) = self.endpoints(i)?;
        Some(self.edges[i].curve(
            self.preview_rect(a, gesture)?,
            self.preview_rect(b, gesture)?,
        ))
    }

    /// Cards and wires in paint order, taking any uncommitted geometry
    /// into account. Hosts can supply larger wire bounds for label overhang.
    pub fn visible(
        &self,
        view: Rect,
        wire_view: Rect,
        gesture: Option<&Gesture>,
    ) -> (Vec<usize>, Vec<usize>) {
        let query = |offset: Pt| {
            (
                self.cards().query(view.translated(offset)),
                self.wires().query(wire_view.translated(offset)),
            )
        };
        // Query the stationary and moving parts in their original coordinates.
        // Only wires crossing the selection can change shape during a move.
        let (mut cards, mut wires) = match gesture {
            Some(Gesture::Move {
                nodes,
                delta,
                crossing,
                ..
            }) if *delta != Pt::default() => {
                let (mut cards, mut wires) = query(*delta * -1.);
                if nodes.len() == self.nodes().len() {
                    return (cards, wires);
                }
                let (fixed_cards, fixed_wires) = query(Pt::default());
                cards.extend(fixed_cards);
                wires.extend(fixed_wires);
                wires.extend_from_slice(crossing);
                (cards, wires)
            }
            Some(Gesture::Resize { node, .. }) => {
                let (mut cards, mut wires) = query(Pt::default());
                cards.push(*node);
                wires.extend_from_slice(self.incident(*node));
                (cards, wires)
            }
            _ => return query(Pt::default()),
        };
        cards.sort_unstable();
        cards.dedup();
        cards.retain(|&i| {
            self.preview_rect(i, gesture)
                .is_some_and(|r| r.intersects(view))
        });
        wires.sort_unstable();
        wires.dedup();
        wires.retain(|&i| {
            self.preview_curve(i, gesture)
                .is_some_and(|c| c.bounds().intersects(wire_view))
        });
        (cards, wires)
    }
}
