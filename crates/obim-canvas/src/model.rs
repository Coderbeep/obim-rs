//! Parse the two JSON Canvas arrays once. The rope stays authoritative, with
//! byte ranges for surgical edits. Never reserialize a document from this
//! projection, which intentionally knows nothing about vendor extensions.
use super::geometry::*;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

#[derive(Debug, Deserialize)]
#[serde(try_from = "NodeData")]
pub struct Node {
    pub id: String,
    pub rect: Rect,
    pub color: Option<String>,
    pub content: Content,
    pub(crate) preview: std::sync::OnceLock<super::text::Body>,
}

#[derive(Debug)]
pub enum Content {
    Text(String),
    File {
        path: String,
        subpath: Option<String>,
    },
    Link(String),
    Group {
        label: String,
        background: Option<String>,
        style: Option<String>,
    },
    Unknown(String),
}

/// The kind of text a host should present for inline editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Text,
    Url,
    Label,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    From,
    To,
}

impl Node {
    /// Lazily parse a text card once, including inline Markdown marks.
    pub fn preview(&self) -> Option<&super::text::Body> {
        let Content::Text(value) = &self.content else {
            return None;
        };
        Some(
            self.preview
                .get_or_init(|| super::text::Body::preview(value, None)),
        )
    }

    pub fn group(&self) -> bool {
        matches!(self.content, Content::Group { .. })
    }

    pub fn file(&self) -> Option<&str> {
        match &self.content {
            Content::File { path, .. } => Some(path),
            Content::Group { background, .. } => background.as_deref(),
            _ => None,
        }
    }

    pub fn editable(&self) -> Option<(Field, &str)> {
        match &self.content {
            Content::Text(value) => Some((Field::Text, value)),
            Content::Group { label, .. } => Some((Field::Label, label)),
            Content::Link(value) => Some((Field::Url, value)),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeData {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    color: Option<String>,
    text: Option<String>,
    file: Option<String>,
    subpath: Option<String>,
    url: Option<String>,
    label: Option<String>,
    background: Option<String>,
    background_style: Option<String>,
}

impl TryFrom<NodeData> for Node {
    type Error = &'static str;
    fn try_from(n: NodeData) -> Result<Self, Self::Error> {
        if n.id.is_empty()
            || n.width < 1.
            || n.height < 1.
            || [n.x, n.y, n.width, n.height]
                .iter()
                .any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE)
        {
            return Err("A card has an invalid ID, position or size.");
        }
        let origin = pt(n.x, n.y);
        let content = match n.kind.as_str() {
            "text" => Content::Text(n.text.ok_or("Missing card text")?),
            "file" => Content::File {
                path: n.file.ok_or("Missing file path")?,
                subpath: n.subpath,
            },
            "link" => Content::Link(n.url.ok_or("Missing URL")?),
            "group" => Content::Group {
                label: n.label.unwrap_or_default(),
                background: n.background,
                style: n.background_style,
            },
            _ => Content::Unknown(n.kind),
        };
        Ok(Self {
            id: n.id,
            preview: Default::default(),
            rect: Rect::new(origin, origin + pt(n.width, n.height)),
            color: n.color,
            content,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    pub id: String,
    pub from_node: String,
    pub to_node: String,
    pub from_side: Option<Side>,
    pub to_side: Option<Side>,
    pub from_end: Option<String>,
    pub to_end: Option<String>,
    pub color: Option<String>,
    pub label: Option<String>,
}

impl Edge {
    pub fn sides(&self, a: Rect, b: Rect) -> (Side, Side) {
        let from = self.from_side.unwrap_or_else(|| a.side_toward(b.center()));
        let to = self.to_side.unwrap_or_else(|| b.side_toward(a.center()));
        (from, to)
    }

    pub fn arrows(&self) -> [bool; 2] {
        [
            self.from_end.as_deref() == Some("arrow"),
            self.to_end.as_deref() != Some("none"),
        ]
    }

    pub fn curve(&self, a: Rect, b: Rect) -> Curve {
        let (from, to) = self.sides(a, b);
        Curve::between(a.anchor(from), from, b.anchor(to), to)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Item {
    Node(usize),
    Edge(usize),
}

#[derive(Default, Debug)]
pub(crate) struct Rows {
    pub array: Option<Range<usize>>,
    pub rows: Vec<Range<usize>>,
}

#[derive(Default, Debug)]
pub(crate) struct Source {
    pub nodes: Rows,
    pub edges: Rows,
    pub root_end: Option<usize>,
    pub has_keys: bool,
}

impl Source {
    pub fn span(&self, item: Item) -> Range<usize> {
        match item {
            Item::Node(i) => self.nodes.rows[i].clone(),
            Item::Edge(i) => self.edges.rows[i].clone(),
        }
    }
}

#[derive(Default, Debug)]
pub struct Scene {
    pub(crate) origin: Option<obim_core::Snapshot>,
    pub(crate) source: Source,
    pub(crate) nodes: Vec<Node>,
    pub(crate) edges: Vec<Edge>,
    pub(crate) ids: HashMap<String, usize>,
    pub(crate) cards: Index,
    pub(crate) wires: Index,
    pub(crate) incident: Vec<Vec<usize>>,
}

// Distinguish a missing optional array from an invalid explicit null.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
struct Root<'a> {
    #[serde(borrow, default, deserialize_with = "present")]
    nodes: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "present")]
    edges: Option<&'a RawValue>,
}

pub(crate) fn span(text: &str, part: &str) -> Range<usize> {
    // All callers borrow raw JSON values directly from the input string.
    let start = part.as_ptr() as usize - text.as_ptr() as usize;
    start..start + part.len()
}

fn rows<'a, T: Deserialize<'a>>(
    text: &'a str,
    raw: Option<&'a RawValue>,
    name: &str,
) -> Result<(Rows, Vec<T>), String> {
    let Some(array) = raw else {
        return Ok((Rows::default(), Vec::new()));
    };
    let entries: Vec<&RawValue> = serde_json::from_str(array.get())
        .map_err(|e| format!("Expected an array of {name}. {e}"))?;
    let ranges = Rows {
        array: Some(span(text, array.get())),
        rows: entries.iter().map(|v| span(text, v.get())).collect(),
    };
    let values = entries
        .iter()
        .enumerate()
        .map(|(i, v)| {
            if !v.get().starts_with('{') {
                return Err(format!("{name}[{i}] must be an object."));
            }
            serde_json::from_str(v.get()).map_err(|e| format!("{name}[{i}], {e}"))
        })
        .collect::<Result<_, _>>()?;
    Ok((ranges, values))
}

impl Scene {
    /// Cards in stacking order, back to front.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    /// Connections in source order, including unresolved endpoints.
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }
    pub fn node_index(&self, id: &str) -> Option<usize> {
        self.ids.get(id).copied()
    }
    pub fn cards(&self) -> &Index {
        &self.cards
    }
    pub fn wires(&self) -> &Index {
        &self.wires
    }
    /// Indices of resolved connections at a card. Self-loops appear once.
    pub fn incident(&self, node: usize) -> &[usize] {
        self.incident.get(node).map_or(&[], Vec::as_slice)
    }

    /// Parse a read-only projection. Use [`Scene::from_snapshot`] for edits.
    pub fn parse(text: &str) -> Result<Self, String> {
        let content = text.trim_start_matches('\u{feff}').trim();
        if content.is_empty() {
            return Ok(Self::default());
        }
        if !content.starts_with('{') {
            return Err("A canvas must be a JSON object.".into());
        }
        let root: Root<'_> = serde_json::from_str(content).map_err(|e| e.to_string())?;
        let (node_rows, nodes) = rows::<Node>(text, root.nodes, "nodes")?;
        let (edge_rows, edges) = rows::<Edge>(text, root.edges, "edges")?;
        let mut seen = HashSet::new();
        for edge in &edges {
            if edge.id.is_empty() || !seen.insert(&edge.id) {
                return Err("A connection ID is missing or repeated.".into());
            }
        }
        let mut scene = Self {
            nodes,
            edges,
            source: Source {
                nodes: node_rows,
                edges: edge_rows,
                root_end: Some(span(text, content).end - 1),
                has_keys: !content[1..content.len() - 1].trim().is_empty(),
            },
            ..Self::default()
        };
        scene.reindex();
        if scene.ids.len() != scene.nodes.len() {
            return Err("Two cards share the same ID.".into());
        }
        Ok(scene)
    }

    /// Editable field and current value for an inline editor.
    pub fn editable(&self, item: Item) -> Option<(Field, &str)> {
        match item {
            Item::Node(i) => self.nodes.get(i)?.editable(),
            Item::Edge(i) => Some((
                Field::Label,
                self.edges.get(i)?.label.as_deref().unwrap_or_default(),
            )),
        }
    }

    /// Bounds of selected cards, independent of the current view.
    pub fn selection_bounds(&self, nodes: &HashSet<usize>) -> Option<Rect> {
        nodes
            .iter()
            .filter_map(|&i| self.nodes.get(i).map(|n| n.rect))
            .reduce(Rect::union)
    }

    /// The topmost other card within a host-supplied world-space radius.
    pub fn connection_target(
        &self,
        point: Pt,
        except: usize,
        radius: f64,
    ) -> Option<(usize, Side)> {
        if !radius.is_finite() || radius < 0. {
            return None;
        }
        self.cards
            .query(Rect::new(point, point).expand(radius))
            .into_iter()
            .rev()
            .find(|&i| i != except)
            .map(|i| (i, self.nodes[i].rect.side_toward(point)))
    }

    pub fn endpoints(&self, i: usize) -> Option<(usize, usize)> {
        let edge = self.edges.get(i)?;
        Some((
            *self.ids.get(&edge.from_node)?,
            *self.ids.get(&edge.to_node)?,
        ))
    }

    pub(crate) fn reindex(&mut self) {
        self.ids = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), i))
            .collect();
        self.cards = Index::build(self.nodes.iter().enumerate().map(|(i, n)| (n.rect, i)));
        let mut incident = vec![Vec::new(); self.nodes.len()];
        self.wires = Index::build(self.edges.iter().enumerate().filter_map(|(i, edge)| {
            // Preserve dangling edges. They can be resolved by a later edit.
            let (a, b) = self.endpoints(i)?;
            incident[a].push(i);
            if a != b {
                incident[b].push(i);
            }
            Some((
                edge.curve(self.nodes[a].rect, self.nodes[b].rect).bounds(),
                i,
            ))
        }));
        self.incident = incident;
    }

    /// Connections to stationary cards must be considered separately from
    /// translated geometry. Each has exactly one endpoint in the moving set.
    pub fn crossing(&self, moving: &HashSet<usize>) -> Vec<usize> {
        if moving.len() == self.nodes.len() && moving.iter().all(|&i| i < self.nodes.len()) {
            return Vec::new();
        }
        moving
            .iter()
            .flat_map(|&node| self.incident(node).iter().copied())
            .filter(|&edge| {
                self.endpoints(edge)
                    .is_some_and(|(a, b)| moving.contains(&a) != moving.contains(&b))
            })
            .collect()
    }

    pub fn with_contents(&self, selected: &HashSet<usize>) -> HashSet<usize> {
        let mut moving: HashSet<_> = selected
            .iter()
            .copied()
            .filter(|&i| i < self.nodes.len())
            .collect();
        if moving.len() == self.nodes.len() {
            return moving;
        }
        let mut groups = moving
            .iter()
            .copied()
            .filter(|&i| self.nodes[i].group())
            .collect::<Vec<_>>();
        // A selected outer group already covers its selected descendants.
        groups.sort_unstable_by(|&a, &b| {
            let size = |i: usize| {
                let s = self.nodes[i].rect.size();
                s.x * s.y
            };
            size(b).total_cmp(&size(a))
        });
        let mut included = HashSet::new();
        for i in groups {
            if included.contains(&i) {
                continue;
            }
            let r = self.nodes[i].rect;
            for j in self.cards.query(r) {
                let child = self.nodes[j].rect;
                if r.contains(child.min) && r.contains(child.max) {
                    moving.insert(j);
                    if self.nodes[j].group() {
                        included.insert(j);
                    }
                }
            }
        }
        moving
    }
}
