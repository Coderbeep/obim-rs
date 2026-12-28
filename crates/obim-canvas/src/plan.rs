//! Bind the source edits and their incremental scene update to one snapshot.
use crate::{
    Endpoint, Field, Item, Scene,
    edits::{self, Patch},
    geometry::{Pt, Rect, Side},
};
use obim_core::{Commit, Edit, EditorError, HistoryGroup, Session, Snapshot};
use serde_json::{Value, json};
use std::{collections::HashSet, ops::Range};

/// A single-use canvas operation. A host may inspect the resulting size
/// before applying it as one editor transaction.
#[must_use]
pub struct Plan {
    origin: Snapshot,
    edits: Vec<Edit>,
    update: Update,
}

enum Update {
    Patch(Patch),
    Insert(Box<Scene>, bool),
    Replace(Box<Scene>),
    Delete(Vec<Range<usize>>),
    Reorder(Vec<usize>),
    None,
}

/// Check both the document version and the identity of the source text.
/// Useful for discarding late parse results when a view changes documents.
pub fn same_source(a: &Snapshot, b: &Snapshot) -> bool {
    a.document_id == b.document_id && a.revision == b.revision && a.text().is_instance(b.text())
}

impl Scene {
    /// Bind source offsets to the editor's immutable snapshot. After undo,
    /// redo or an external edit, construct a new scene from the new snapshot.
    pub fn from_snapshot(snapshot: Snapshot) -> Result<Self, String> {
        let mut scene = Self::parse(&snapshot.text().to_string())?;
        scene.origin = Some(snapshot);
        Ok(scene)
    }

    pub fn is_current(&self, snapshot: &Snapshot) -> bool {
        self.origin
            .as_ref()
            .is_some_and(|origin| same_source(origin, snapshot))
    }

    fn snapshot(&self) -> Result<&Snapshot, String> {
        self.origin
            .as_ref()
            .ok_or_else(|| "Editing requires a canvas snapshot.".into())
    }

    fn check_nodes(&self, selected: &HashSet<usize>) -> Result<(), String> {
        if selected.iter().any(|&i| i >= self.nodes.len()) {
            return Err("The card selection is out of date.".into());
        }
        Ok(())
    }

    /// Copy the original JSON for the selected cards and internal wires.
    pub fn copy(&self, nodes: &HashSet<usize>) -> Result<String, String> {
        self.check_nodes(nodes)?;
        Ok(self.subset(self.snapshot()?, nodes))
    }

    /// Change fields on distinct rows. A null value removes an optional key.
    /// Each row is decoded again before any edit can reach the session.
    pub fn plan_patch(
        &self,
        changes: impl IntoIterator<Item = (Item, Value)>,
    ) -> Result<Plan, String> {
        let origin = self.snapshot()?;
        let mut patch = self.patch(origin, changes)?;
        Ok(Plan::new(
            origin,
            std::mem::take(&mut patch.edits),
            Update::Patch(patch),
        ))
    }

    /// Edit the existing text, link address or label for an item.
    pub fn plan_text(&self, item: Item, value: &str) -> Result<Plan, String> {
        let (field, _) = self
            .editable(item)
            .ok_or("This canvas item has no editable text.")?;
        let key = match field {
            Field::Text => "text",
            Field::Url => "url",
            Field::Label => "label",
        };
        self.plan_patch([(item, json!({(key):value}))])
    }

    /// Apply a preset or custom color, or clear the override with None.
    pub fn plan_color(
        &self,
        items: impl IntoIterator<Item = Item>,
        color: Option<&str>,
    ) -> Result<Plan, String> {
        self.plan_patch(items.into_iter().map(|item| (item, json!({"color":color}))))
    }

    pub fn plan_resize(&self, node: usize, rect: Rect) -> Result<Plan, String> {
        self.plan_patch([(Item::Node(node), edits::geometry(rect))])
    }

    /// Translate exactly these cards using JSON Canvas integer coordinates.
    /// Use [`Scene::with_contents`] to include cards inside selected groups.
    pub fn plan_move(&self, nodes: &HashSet<usize>, delta: Pt) -> Result<Plan, String> {
        self.check_nodes(nodes)?;
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return Err("Invalid movement.".into());
        }
        self.plan_patch(nodes.iter().map(|&i| {
            (
                Item::Node(i),
                edits::movement(self.nodes[i].rect.translated(delta)),
            )
        }))
    }

    /// Insert raw JSON objects, retaining vendor fields. Place new cards
    /// behind the current stack when creating a surrounding group.
    pub fn plan_insert(
        &self,
        mut nodes: Vec<String>,
        mut edges: Vec<String>,
        behind: bool,
    ) -> Result<Plan, String> {
        let origin = self.snapshot()?;
        if nodes.is_empty() && edges.is_empty() {
            return Ok(Plan::new(origin, Vec::new(), Update::None));
        }
        for row in nodes.iter_mut().chain(&mut edges) {
            let trimmed = row.trim();
            if trimmed.len() != row.len() {
                *row = trimmed.to_owned();
            }
        }
        let extra = self.additions(&nodes, &edges)?;
        let edits = self.insert(origin.len_bytes(), &nodes, &edges, behind);
        let update = if self.can_integrate(&extra) {
            Update::Insert(Box::new(extra), behind)
        } else {
            // Empty documents and missing arrays need a new source map.
            // Prepare it before committing so a failure cannot split the two.
            let new_text = edits::apply(&origin.text().to_string(), 0, &edits);
            Update::Replace(Box::new(Self::parse(&new_text)?))
        };
        Ok(Plan::new(origin, edits, update))
    }

    fn card_id(&self, index: usize) -> Result<&str, String> {
        self.nodes
            .get(index)
            .map(|n| n.id.as_str())
            .ok_or_else(|| "The connection target is out of date.".into())
    }

    /// Connect two existing card ports with a host-generated wire ID.
    pub fn plan_connect(
        &self,
        id: String,
        (a, from): (usize, Side),
        (b, to): (usize, Side),
    ) -> Result<Plan, String> {
        let edge = json!({"id":id, "fromNode":self.card_id(a)?, "fromSide":from,
            "toNode":self.card_id(b)?, "toSide":to});
        self.plan_insert(Vec::new(), vec![edge.to_string()], false)
    }

    pub fn plan_reconnect(
        &self,
        edge: usize,
        endpoint: Endpoint,
        target: (usize, Side),
    ) -> Result<Plan, String> {
        let (node, side) = target;
        let id = self.card_id(node)?;
        let fields = match endpoint {
            Endpoint::From => json!({"fromNode":id,"fromSide":side}),
            Endpoint::To => json!({"toNode":id,"toSide":side}),
        };
        self.plan_patch([(Item::Edge(edge), fields)])
    }

    /// Cycle through one arrow, both arrows, reversed and no arrows.
    pub fn plan_cycle_arrows(&self, edge: usize) -> Result<Plan, String> {
        let wire = self
            .edges
            .get(edge)
            .ok_or("The connection selection is out of date.")?;
        let (from, to) = match wire.arrows() {
            [false, true] => ("arrow", "arrow"),
            [true, true] => ("arrow", "none"),
            [true, false] => ("none", "none"),
            [false, false] => ("none", "arrow"),
        };
        self.plan_patch([(Item::Edge(edge), json!({"fromEnd":from,"toEnd":to}))])
    }

    /// Delete selected cards, their incident wires and an optional selected wire.
    pub fn plan_delete(&self, nodes: &HashSet<usize>, edge: Option<usize>) -> Result<Plan, String> {
        let origin = self.snapshot()?;
        self.check_nodes(nodes)?;
        if edge.is_some_and(|i| i >= self.edges.len()) {
            return Err("The connection selection is out of date.".into());
        }
        let edits = self.remove(nodes, edge);
        let cuts = edits
            .iter()
            .map(|e| e.range.start.0..e.range.end.0)
            .collect();
        Ok(Plan::new(origin, edits, Update::Delete(cuts)))
    }

    /// Move the selection, including group contents, to the front or back.
    pub fn plan_reorder(&self, nodes: &HashSet<usize>, front: bool) -> Result<Plan, String> {
        let origin = self.snapshot()?;
        self.check_nodes(nodes)?;
        Ok(match self.reorder(origin, nodes, front) {
            Some((edit, order)) => Plan::new(origin, vec![edit], Update::Reorder(order)),
            None => Plan::new(origin, Vec::new(), Update::None),
        })
    }
}

impl Plan {
    fn new(origin: &Snapshot, edits: Vec<Edit>, update: Update) -> Self {
        Self {
            origin: origin.clone(),
            edits,
            update,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// UTF-8 bytes after the operation, saturating on overflow.
    pub fn len_after(&self) -> usize {
        self.edits
            .iter()
            .fold(self.origin.len_bytes(), |size, edit| {
                size.saturating_sub(edit.range.end.0 - edit.range.start.0)
                    .saturating_add(edit.insert.len())
            })
    }

    /// Commit once, then update only the affected rows and indexes.
    /// Both the scene and session must still refer to the planned source.
    pub fn apply(
        self,
        scene: &mut Scene,
        session: &mut Session,
        group: HistoryGroup,
    ) -> Result<Commit, EditorError> {
        if !scene.is_current(&self.origin) || !same_source(&self.origin, &session.snapshot()) {
            return Err(EditorError::StaleRevision);
        }
        let commit = session.apply_host_group(self.origin.revision, self.edits, group)?;
        if commit.before_revision == commit.after_revision {
            return Ok(commit);
        }
        match self.update {
            Update::Patch(patch) => patch.update(scene),
            Update::Insert(extra, behind) => {
                let integrated = scene.integrate(*extra, behind);
                debug_assert!(integrated);
            }
            Update::Replace(next) => *scene = *next,
            Update::Delete(cuts) => scene.prune(&cuts),
            Update::Reorder(order) => scene.restack(order),
            Update::None => {}
        }
        scene.origin = Some(session.snapshot());
        Ok(commit)
    }
}
