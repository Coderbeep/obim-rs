//! Generate disjoint edits in the original UTF-8 coordinates. A pointer
//! gesture commits one batch, regardless of how many cards it moved.
use super::{geometry::*, model::*};
use obim_core::{Edit, Snapshot};
use serde_json::{Value, json, value::RawValue};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::Path,
    sync::Arc,
};

// Do not let a non-finite value silently become zero through an integer
// cast. Required coordinates that serialize as null fail row validation.
fn coordinate(value: f64) -> Value {
    if value.is_finite() {
        (value.round() as i64).into()
    } else {
        Value::Null
    }
}

pub(crate) fn movement(rect: Rect) -> Value {
    json!({"x":coordinate(rect.min.x),"y":coordinate(rect.min.y)})
}

pub(crate) fn geometry(rect: Rect) -> Value {
    let mut fields = movement(rect);
    fields["width"] = coordinate(rect.size().x);
    fields["height"] = coordinate(rect.size().y);
    fields
}

/// Supported content for new cards. For import or duplication, insert the
/// original rows directly so any additional vendor fields are preserved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewCard<'a> {
    Text(&'a str),
    Link(&'a str),
    File(&'a str),
    Group(&'a str),
}

impl NewCard<'_> {
    /// Build a JSON row for [`Scene::plan_insert`] using the host's ID.
    pub fn row(self, id: String, rect: Rect, color: Option<&str>) -> String {
        let (kind, key, value) = match self {
            Self::Text(value) => ("text", "text", value),
            Self::Link(value) => ("link", "url", value),
            Self::File(value) => ("file", "file", value),
            Self::Group(value) => ("group", "label", value),
        };
        let mut row = geometry(rect);
        row["id"] = id.into();
        row["type"] = kind.into();
        row[key] = value.into();
        if let Some(color) = color {
            row["color"] = color.into();
        }
        row.to_string()
    }
}

fn fields(raw: &str, offset: usize, patch: &Value) -> Vec<Edit> {
    let old: BTreeMap<String, &RawValue> = serde_json::from_str(raw).expect("parsed object");
    let changes = patch.as_object().expect("field patch");
    // A reset removes an optional key altogether. Keep extension payloads
    // raw, including high-precision numbers and nested plugin objects.
    if changes
        .iter()
        .any(|(key, value)| value.is_null() && old.contains_key(key))
    {
        let mut pairs: Vec<_> = old
            .iter()
            .filter(|(k, _)| !changes.contains_key(*k))
            .map(|(k, v)| format!("{}:{}", json!(k), v.get()))
            .collect();
        pairs.extend(
            changes
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| format!("{}:{v}", json!(k))),
        );
        return vec![Edit::new(
            offset..offset + raw.len(),
            format!("{{{}}}", pairs.join(",")),
        )];
    }
    let mut added = String::new();
    let mut edits = Vec::new();
    for (key, value) in changes {
        if let Some(old) = old.get(key) {
            let previous = old.get();
            let next = value.to_string();
            if previous == next {
                continue;
            }
            let at = offset + span(raw, previous).start;
            // Editing one character in a long text card must not retain
            // another full copy of the card for every keystroke.
            let mut start = previous
                .bytes()
                .zip(next.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            while !previous.is_char_boundary(start) {
                start -= 1;
            }
            let mut suffix = previous[start..]
                .bytes()
                .rev()
                .zip(next[start..].bytes().rev())
                .take_while(|(a, b)| a == b)
                .count();
            while !previous.is_char_boundary(previous.len() - suffix)
                || !next.is_char_boundary(next.len() - suffix)
            {
                suffix -= 1;
            }
            edits.push(Edit::new(
                at + start..at + previous.len() - suffix,
                &next[start..next.len() - suffix],
            ));
        } else if !value.is_null() {
            added.push_str(&format!(",{}:{value}", json!(key)));
        }
    }
    if !added.is_empty() {
        let at = offset + raw.len() - 1;
        edits.push(Edit::new(at..at, added));
    }
    edits.sort_unstable_by_key(|e| e.range.start.0);
    edits
}

pub(crate) fn apply(raw: &str, offset: usize, edits: &[Edit]) -> String {
    let mut next = String::with_capacity(raw.len());
    let mut start = 0;
    for edit in edits {
        next.push_str(&raw[start..edit.range.start.0 - offset]);
        next.push_str(&edit.insert);
        start = edit.range.end.0 - offset;
    }
    next.push_str(&raw[start..]);
    next
}

/// Only affected rows are re-decoded for edits to text, labels, color or
/// geometry. History replay can also hydrate a fresh projection.
enum Replacement {
    Node(usize, Node),
    Edge(usize, Edge),
}

pub(super) struct Patch {
    pub edits: Vec<Edit>,
    updates: Vec<Replacement>,
    shifts: Vec<(usize, isize)>,
}

impl Patch {
    pub(crate) fn update(self, scene: &mut Scene) {
        let mut cards = Vec::new();
        let mut incident = Vec::new();
        for change in self.updates {
            match change {
                Replacement::Node(i, mut n) => {
                    let old = &mut scene.nodes[i];
                    if old.rect != n.rect {
                        cards.push((i, n.rect));
                        incident.extend_from_slice(&scene.incident[i]);
                    }
                    if matches!((&old.content,&n.content),(Content::Text(a),Content::Text(b)) if a==b)
                    {
                        std::mem::swap(&mut old.preview, &mut n.preview);
                    }
                    scene.nodes[i] = n;
                }
                Replacement::Edge(i, e) => {
                    let old = scene.endpoints(i);
                    if scene.edges[i].from_side != e.from_side
                        || scene.edges[i].to_side != e.to_side
                    {
                        incident.push(i);
                    }
                    scene.edges[i] = e;
                    if let (Some((a, b)), Some((c, d))) = (old, scene.endpoints(i))
                        && (a, b) != (c, d)
                    {
                        for card in [a, b] {
                            scene.incident[card].retain(|&index| index != i);
                        }
                        for card in [c, d] {
                            let connected = &mut scene.incident[card];
                            if let Err(at) = connected.binary_search(&i) {
                                connected.insert(at, i);
                            }
                        }
                        incident.push(i);
                    }
                }
            }
        }
        scene.cards.update(&cards);
        incident.sort_unstable();
        incident.dedup();
        let wires = incident
            .into_iter()
            .filter_map(|i| {
                let (a, b) = scene.endpoints(i)?;
                let bounds = scene.edges[i]
                    .curve(scene.nodes[a].rect, scene.nodes[b].rect)
                    .bounds();
                Some((i, bounds))
            })
            .collect::<Vec<_>>();
        scene.wires.update(&wires);
        if self.shifts.is_empty() {
            return;
        }
        let shift = |at: &mut usize| {
            let k = self.shifts.partition_point(|(end, _)| *end <= *at);
            if k > 0 {
                *at = at.checked_add_signed(self.shifts[k - 1].1).unwrap();
            }
        };
        let source = &mut scene.source;
        for list in [&mut source.nodes, &mut source.edges] {
            let first = list.rows.partition_point(|r| r.end < self.shifts[0].0);
            for range in list.rows[first..].iter_mut().chain(list.array.iter_mut()) {
                // A whole-row color reset starts at the opening brace.
                // All other changes lie strictly between the braces.
                shift(&mut range.start);
                shift(&mut range.end);
            }
        }
        if let Some(end) = &mut source.root_end {
            shift(end);
        }
    }
}

impl Rows {
    /// Map the ordered row boundaries through sorted deletions in one pass.
    /// A removed row collapses to zero bytes, including when a separator on
    /// either side is part of the deletion.
    fn prune<T>(&mut self, values: &mut Vec<T>, cuts: &[Range<usize>]) {
        let Some(array) = &mut self.array else { return };
        let mut pending = cuts.iter().peekable();
        let mut removed = 0;
        let mut shift = |offset: &mut usize| {
            while pending.peek().is_some_and(|r| r.end <= *offset) {
                removed += pending.next().unwrap().len();
            }
            if let Some(cut) = pending.peek() {
                *offset = (*offset).min(cut.start);
            }
            *offset -= removed;
        };
        shift(&mut array.start);
        let mut rows = self.rows.iter_mut();
        values.retain(|_| {
            let span = rows.next().unwrap();
            shift(&mut span.start);
            shift(&mut span.end);
            span.start < span.end
        });
        self.rows.retain(|span| span.start < span.end);
        shift(&mut array.end);
    }

    /// Mirror the separators emitted by insert(). Source ranges for the
    /// other array move only if that array follows the insertion point.
    fn insert_rows(&mut self, other: &mut Rows, added: &Rows, before: bool) -> usize {
        if added.rows.is_empty() {
            return 0;
        }
        let array = self.array.as_mut().expect("checked destination");
        let existing = self.rows.len();
        let prepend = before && existing > 0;
        let pos = if prepend {
            self.rows[0].start
        } else {
            self.rows.last().map_or(array.start + 1, |r| r.end)
        };
        let mut end = pos;
        for r in &added.rows {
            // Comma and newline go after prepended rows and before appended rows.
            if !prepend && !self.rows.is_empty() {
                end += 2;
            }
            self.rows.push(end..end + r.len());
            end += r.len();
            if prepend {
                end += 2;
            }
        }
        let delta = end - pos;
        if prepend {
            for span in &mut self.rows[..existing] {
                span.start += delta;
                span.end += delta;
            }
            self.rows.rotate_left(existing);
        }
        array.end += delta;
        if let Some(after) = &mut other.array
            && after.start > pos
        {
            for span in std::iter::once(after).chain(other.rows.iter_mut()) {
                span.start += delta;
                span.end += delta;
            }
        }
        delta
    }
}

impl Scene {
    pub(crate) fn can_integrate(&self, extra: &Scene) -> bool {
        self.source.root_end.is_some()
            && (extra.nodes.is_empty() || self.source.nodes.array.is_some())
            && (extra.edges.is_empty() || self.source.edges.array.is_some())
    }

    pub(crate) fn additions(&self, nodes: &[String], edges: &[String]) -> Result<Scene, String> {
        let extra = Scene::parse(&format!(
            "{{\"nodes\":[{}],\"edges\":[{}]}}",
            nodes.join(",\n"),
            edges.join(",\n")
        ))?;
        // The incremental source map assumes one complete object per row
        // and exactly the separators emitted by insert.
        for (input, parsed) in [
            (nodes, &extra.source.nodes.rows),
            (edges, &extra.source.edges.rows),
        ] {
            if input.len() != parsed.len()
                || input.iter().zip(parsed).any(|(s, r)| s.len() != r.len())
            {
                return Err("Each canvas row must be one JSON object.".into());
            }
        }
        if extra.nodes.iter().any(|n| self.ids.contains_key(&n.id)) {
            return Err("Duplicate card ID.".into());
        }
        if !extra.edges.is_empty() {
            let ids = extra.edges.iter().map(|e| &e.id).collect::<HashSet<_>>();
            if self.edges.iter().any(|e| ids.contains(&e.id)) {
                return Err("Duplicate connection ID.".into());
            }
        }
        Ok(extra)
    }

    /// Most creations and pastes append to existing arrays. Keep the
    /// previous cards, their shaped previews and both indices intact.
    pub(crate) fn integrate(&mut self, extra: Scene, behind: bool) -> bool {
        if !self.can_integrate(&extra) {
            return false;
        }
        let Source {
            nodes,
            edges,
            root_end,
            ..
        } = &mut self.source;
        let growth = nodes.insert_rows(edges, &extra.source.nodes, behind)
            + edges.insert_rows(nodes, &extra.source.edges, false);
        *root_end.as_mut().unwrap() += growth;
        let start = self.nodes.len();
        self.nodes.extend(extra.nodes);
        // A group inserted at the bottom changes row numbers. New cards
        // may also have resolved previously dangling wires.
        if behind || self.wires.len() != self.edges.len() {
            if behind {
                self.nodes.rotate_left(start);
            }
            self.edges.extend(extra.edges);
            self.reindex();
            return true;
        }
        self.cards.extend(
            self.nodes[start..]
                .iter()
                .enumerate()
                .map(|(i, n)| (n.rect, start + i)),
        );
        for (i, n) in self.nodes[start..].iter().enumerate() {
            self.ids.insert(n.id.clone(), start + i);
            self.incident.push(Vec::new());
        }
        let start = self.edges.len();
        self.edges.extend(extra.edges);
        let mut wires = Vec::new();
        for i in start..self.edges.len() {
            if let Some((a, b)) = self.endpoints(i) {
                self.incident[a].push(i);
                if a != b {
                    self.incident[b].push(i);
                }
                let area = self.edges[i]
                    .curve(self.nodes[a].rect, self.nodes[b].rect)
                    .bounds();
                wires.push((area, i));
            }
        }
        self.wires.extend(wires);
        true
    }

    pub(crate) fn patch(
        &self,
        snapshot: &Snapshot,
        changes: impl IntoIterator<Item = (Item, Value)>,
    ) -> Result<Patch, String> {
        let mut edits = Vec::new();
        let mut updates = Vec::new();
        let mut seen = HashSet::new();
        for (item, values) in changes {
            let exists = match item {
                Item::Node(i) => i < self.nodes.len(),
                Item::Edge(i) => i < self.edges.len(),
            };
            if !exists || !seen.insert(item) || !values.is_object() {
                return Err("Expected one field update per existing canvas row.".into());
            }
            let range = self.source.span(item);
            let raw = snapshot.text().byte_slice(range.clone()).to_string();
            let row = fields(&raw, range.start, &values);
            if row.is_empty() {
                continue;
            }
            let next = apply(&raw, range.start, &row);
            let update = match item {
                Item::Node(i) => {
                    let node: Node = serde_json::from_str(&next).map_err(|e| e.to_string())?;
                    if node.id != self.nodes[i].id {
                        return Err("The card ID changed.".into());
                    }
                    Replacement::Node(i, node)
                }
                Item::Edge(i) => {
                    let edge: Edge = serde_json::from_str(&next).map_err(|e| e.to_string())?;
                    let rerouted = edge.from_node != self.edges[i].from_node
                        || edge.to_node != self.edges[i].to_node;
                    if edge.id != self.edges[i].id
                        || rerouted
                            && (self.endpoints(i).is_none()
                                || !self.ids.contains_key(&edge.from_node)
                                || !self.ids.contains_key(&edge.to_node))
                    {
                        return Err("The connection changed.".into());
                    }
                    Replacement::Edge(i, edge)
                }
            };
            edits.extend(row);
            updates.push(update);
        }
        edits.sort_unstable_by_key(|e| e.range.start.0);
        let mut total = 0isize;
        let shifts = edits
            .iter()
            .filter_map(|e| {
                let delta = e.insert.len() as isize - (e.range.end.0 - e.range.start.0) as isize;
                total += delta;
                (delta != 0).then_some((e.range.end.0, total))
            })
            .collect();
        Ok(Patch {
            edits,
            updates,
            shifts,
        })
    }

    pub(crate) fn insert(
        &self,
        len: usize,
        nodes: &[String],
        edges: &[String],
        behind: bool,
    ) -> Vec<Edit> {
        let Some(end) = self.source.root_end else {
            return vec![Edit::new(
                0..len,
                format!(
                    "{{\n  \"nodes\": [{}],\n  \"edges\": [{}]\n}}\n",
                    nodes.join(",\n"),
                    edges.join(",\n")
                ),
            )];
        };
        let mut edits = Vec::new();
        let mut missing = String::new();
        for (name, list, add, front) in [
            ("nodes", &self.source.nodes, nodes, behind),
            ("edges", &self.source.edges, edges, false),
        ] {
            if add.is_empty() {
                continue;
            }
            let rows = add.join(",\n");
            if let Some(array) = &list.array {
                let (at, insert) = match (list.rows.first(), list.rows.last(), front) {
                    (Some(first), _, true) => (first.start, format!("{rows},\n")),
                    (_, Some(last), false) => (last.end, format!(",\n{rows}")),
                    _ => (array.start + 1, rows),
                };
                edits.push(Edit::new(at..at, insert));
            } else {
                if self.source.has_keys || !missing.is_empty() {
                    missing.push(',');
                }
                missing.push_str(&format!("\n  \"{name}\": [{rows}]\n"));
            }
        }
        if !missing.is_empty() {
            edits.push(Edit::new(end..end, missing));
        }
        edits.sort_unstable_by_key(|e| e.range.start.0);
        edits
    }

    pub(crate) fn remove(&self, nodes: &HashSet<usize>, edge: Option<usize>) -> Vec<Edit> {
        let removed = |name: &str| self.ids.get(name).is_some_and(|i| nodes.contains(i));
        let mut edits = Vec::new();
        delete_runs(&self.source.nodes.rows, |i| nodes.contains(&i), &mut edits);
        delete_runs(
            &self.source.edges.rows,
            |i| {
                let e = &self.edges[i];
                edge == Some(i) || removed(&e.from_node) || removed(&e.to_node)
            },
            &mut edits,
        );
        edits.sort_unstable_by_key(|e| e.range.start.0);
        edits
    }

    pub(crate) fn prune(&mut self, cuts: &[Range<usize>]) {
        self.source.nodes.prune(&mut self.nodes, cuts);
        self.source.edges.prune(&mut self.edges, cuts);
        if let Some(end) = &mut self.source.root_end {
            *end -= cuts.iter().map(|r| r.len()).sum::<usize>();
        }
        self.reindex();
    }

    /// Array order defines stacking. Emit the smallest consecutive span
    /// that changes, reusing every original row and inter-row separator.
    pub(crate) fn reorder(
        &self,
        text: &Snapshot,
        selected: &HashSet<usize>,
        front: bool,
    ) -> Option<(Edit, Vec<usize>)> {
        let rows = &self.source.nodes.rows;
        let moving = self.with_contents(selected);
        let (mut bottom, top): (Vec<_>, Vec<_>) =
            (0..rows.len()).partition(|i| moving.contains(i) != front);
        bottom.extend(top);
        let order = bottom;
        let first = (0..rows.len()).find(|&i| order[i] != i)?;
        let last = (first..rows.len()).rev().find(|&i| order[i] != i)?;
        let span = rows[first].start..rows[last].end;
        let source = text.text().byte_slice(span.clone()).to_string();
        let mut next = String::with_capacity(source.len());
        for i in first..=last {
            let original = &rows[order[i]];
            next.push_str(&source[original.start - span.start..original.end - span.start]);
            if i < last {
                next.push_str(&source[rows[i].end - span.start..rows[i + 1].start - span.start]);
            }
        }
        Some((Edit::new(span, next), order))
    }

    /// Keep the decoded cards and previews. Only the card index and the
    /// original JSON byte ranges change. Wire geometry is independent of z.
    pub(crate) fn restack(&mut self, order: Vec<usize>) {
        let rows = &self.source.nodes.rows;
        let mut at = rows[0].start;
        let mut dest = vec![0; rows.len()];
        let mut next = Vec::with_capacity(rows.len());
        for (i, j) in order.into_iter().enumerate() {
            dest[j] = i;
            if i > 0 {
                at += rows[i].start - rows[i - 1].end;
            }
            next.push(at..at + rows[j].len());
            at += rows[j].len();
        }
        self.source.nodes.rows = next;
        for index in self.ids.values_mut() {
            *index = dest[*index];
        }
        for i in 0..dest.len() {
            while dest[i] != i {
                let j = dest[i];
                self.nodes.swap(i, j);
                self.incident.swap(i, j);
                dest.swap(i, j);
            }
        }
        self.cards = Index::build(self.nodes.iter().enumerate().map(|(i, n)| (n.rect, i)));
    }

    pub(crate) fn subset(&self, text: &Snapshot, nodes: &HashSet<usize>) -> String {
        let raw = |item: Item| text.text().byte_slice(self.source.span(item)).to_string();
        let mut order: Vec<_> = nodes.iter().copied().collect();
        order.sort_unstable();
        let cards = order
            .iter()
            .map(|&i| raw(Item::Node(i)))
            .collect::<Vec<_>>();
        let wires = (0..self.edges.len())
            .filter(|&i| {
                self.endpoints(i)
                    .is_some_and(|(a, b)| nodes.contains(&a) && nodes.contains(&b))
            })
            .map(|i| raw(Item::Edge(i)))
            .collect::<Vec<_>>();
        format!(
            "{{\"nodes\":[{}],\"edges\":[{}]}}",
            cards.join(","),
            wires.join(",")
        )
    }
}

fn delete_runs(rows: &[Range<usize>], remove: impl Fn(usize) -> bool, edits: &mut Vec<Edit>) {
    let mut i = 0;
    while i < rows.len() {
        if !remove(i) {
            i += 1;
            continue;
        }
        let start = i;
        while i < rows.len() && remove(i) {
            i += 1;
        }
        let range = if i < rows.len() {
            rows[start].start..rows[i].start
        } else if start > 0 {
            rows[start - 1].end..rows[i - 1].end
        } else {
            rows[0].start..rows[i - 1].end
        };
        edits.push(Edit::new(range, ""));
    }
}

// Regenerate IDs, preserving relative placement, paint order, styling and
// only connections internal to the copied selection.
/// Remap a copied subgraph using host-generated IDs. External connections
/// are omitted. The destination scene checks for collisions on insertion.
pub fn paste(
    text: &str,
    center: Option<Pt>,
    mut id: impl FnMut() -> String,
) -> Result<(Vec<String>, Vec<String>), String> {
    if center.is_some_and(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return Err("Invalid paste position.".into());
    }
    let scene = Scene::parse(text)?;
    let delta = match (center, scene.cards.bounds()) {
        (Some(p), Some(bounds)) => (p - bounds.center()).round(),
        _ => pt(32., 32.),
    };
    let mut ids = HashMap::new();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (i, node) in scene.nodes.iter().enumerate() {
        let raw = &text[scene.source.span(Item::Node(i))];
        let mut changes = movement(node.rect.translated(delta));
        let new_id = id();
        changes["id"] = json!(new_id);
        ids.insert(&node.id, new_id);
        nodes.push(apply(raw, 0, &fields(raw, 0, &changes)));
    }
    for (i, e) in scene.edges.iter().enumerate() {
        let (Some(a), Some(b)) = (ids.get(&e.from_node), ids.get(&e.to_node)) else {
            continue;
        };
        let raw = &text[scene.source.span(Item::Edge(i))];
        let changes = json!({"id":id(),"fromNode":a,"toNode":b});
        edges.push(apply(raw, 0, &fields(raw, 0, &changes)));
    }
    Ok((nodes, edges))
}

/// Explorer moves repair only exact, workspace-root paths in file cards and
/// group backgrounds. Strings inside text cards and plugin data stay literal.
pub fn repair(text: &str, paths: &HashMap<Arc<Path>, Arc<Path>>) -> Vec<Edit> {
    let Ok(scene) = Scene::parse(text) else {
        return Vec::new();
    };
    let mut edits = Vec::new();
    for (i, n) in scene.nodes.iter().enumerate() {
        let Some(old) = n.file() else {
            continue;
        };
        let Some(new) = paths.get(Path::new(old)).and_then(|p| p.to_str()) else {
            continue;
        };
        if new == old {
            continue;
        }
        let key = if n.group() { "background" } else { "file" };
        let range = scene.source.span(Item::Node(i));
        edits.extend(fields(
            &text[range.clone()],
            range.start,
            &json!({(key):new}),
        ));
    }
    edits
}
