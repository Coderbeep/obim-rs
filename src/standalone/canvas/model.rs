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
pub(super) struct Node {
    pub id: String,
    pub rect: Rect,
    pub color: Option<String>,
    pub content: Content,
    pub preview: std::sync::OnceLock<super::text::Body>,
}

#[derive(Debug)]
pub(super) enum Content {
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

impl Node {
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

    pub fn editable(&self) -> Option<(&'static str, &str)> {
        match &self.content {
            Content::Text(value) => Some(("text", value)),
            Content::Group { label, .. } => Some(("label", label)),
            Content::Link(value) => Some(("url", value)),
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
                .any(|v| !v.is_finite() || v.abs() > 1e12)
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
pub(super) struct Edge {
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
pub(super) enum Item {
    Node(usize),
    Edge(usize),
}

#[derive(Default, Debug)]
pub(super) struct Rows {
    pub array: Option<Range<usize>>,
    pub rows: Vec<Range<usize>>,
}

#[derive(Default, Debug)]
pub(super) struct Source {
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
pub(super) struct Scene {
    pub source: Source,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub ids: HashMap<String, usize>,
    pub cards: Index,
    pub wires: Index,
    pub incident: Vec<Vec<usize>>,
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

pub(super) fn span(text: &str, part: &str) -> Range<usize> {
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

    pub fn endpoints(&self, i: usize) -> Option<(usize, usize)> {
        let edge = &self.edges[i];
        Some((
            *self.ids.get(&edge.from_node)?,
            *self.ids.get(&edge.to_node)?,
        ))
    }

    pub fn reindex(&mut self) {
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
        if moving.len() == self.nodes.len() {
            return Vec::new();
        }
        moving
            .iter()
            .flat_map(|&node| self.incident[node].iter().copied())
            .filter(|&edge| {
                self.endpoints(edge)
                    .is_some_and(|(a, b)| moving.contains(&a) != moving.contains(&b))
            })
            .collect()
    }

    pub fn with_contents(&self, selected: &HashSet<usize>) -> HashSet<usize> {
        let mut moving = selected.clone();
        if selected.len() == self.nodes.len() {
            return moving;
        }
        let mut groups = selected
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
