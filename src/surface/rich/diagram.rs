//! Render Mermaid only when its fence reaches the viewport. The worker owns
//! the input string. Completion never writes a selection or a source edit.
use super::*;
use mermaid_rs_renderer::{
    DiagramKind, Graph, Layout, LayoutConfig, Theme, compute_layout, parse_mermaid_strict,
    render_svg,
};
use resvg::usvg::fontdb::Database;
use std::sync::{Arc, OnceLock};

fn fonts() -> Arc<Database> {
    static FONTS: OnceLock<Arc<Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = Database::new();
            db.load_system_fonts();
            db.set_sans_serif_family("Helvetica");
            Arc::new(db)
        })
        .clone()
}

/// Render locally generated diagram geometry with the editor's offline
/// resolver, shared fonts and bounded retina rasterizer.
pub fn render_diagram(svg: &str) -> Option<objects::Picture> {
    let tree = objects::parse_vector(svg, Some(fonts()))?;
    objects::rasterize(&tree, &[])
}

// Mermaid's layout converts $$...$$ to plain math recursively. Measure
// placeholders instead, then fill the reserved boxes with STIX glyphs or
// ordinary escaped text. A broken label must not suppress the other nodes.
enum FlowLabel {
    Formula(Box<resvg::usvg::Tree>),
    Literal(Vec<String>),
}

impl FlowLabel {
    fn fallback(label: &mut String) -> Self {
        // Keep oversized labels from making the rest of the diagram tiny.
        // The entire unmodified formula remains available in source.
        let mut chars = label.chars();
        let mut lines = Vec::new();
        for _ in 0..3 {
            let line: String = chars.by_ref().take(24).collect();
            if line.is_empty() {
                break;
            }
            lines.push(line);
        }
        if chars.next().is_some()
            && let Some(last) = lines.last_mut()
        {
            last.push('…');
        }
        // Avoid the renderer's TeX, line-break and <br> normalization
        // during measurement. Restore the original text after routing.
        *label = lines
            .join("\n")
            .replace('$', "S")
            .replace('\\', "/")
            .replace('<', "{");
        Self::Literal(lines)
    }

    fn place(
        self,
        label: &mut mermaid_rs_renderer::layout::TextBlock,
        center: (f32, f32),
        labels: &mut Vec<objects::MathLabel>,
    ) {
        match self {
            Self::Formula(tree) => {
                label.lines.clear();
                labels.push(objects::MathLabel {
                    tree: *tree,
                    center,
                    width: label.width,
                    height: label.height,
                });
            }
            Self::Literal(lines) => label.lines = lines,
        }
    }
}

fn layout_with_math(
    graph: &mut Graph,
    theme: &Theme,
    config: &LayoutConfig,
    dark: bool,
) -> Option<(Layout, Vec<objects::MathLabel>)> {
    if graph.kind != DiagramKind::Flowchart {
        return Some((compute_layout(graph, theme, config), Vec::new()));
    }
    let mut font = None;
    let mut budget = 4096usize;
    let mut count = 0;
    let mut prepare = |label: &mut String| -> Option<FlowLabel> {
        if !label.contains("$$") {
            return None;
        }
        let tex = label
            .trim()
            .strip_prefix("$$")
            .and_then(|s| s.strip_suffix("$$"))
            .map(str::trim)
            .filter(|s| !s.contains("$$") && !s.is_empty());
        let Some(tex) = tex else {
            return (!safe_groups(label)).then(|| FlowLabel::fallback(label));
        };
        if count >= 32 || tex.len() > 512 || tex.len() > budget {
            return Some(FlowLabel::fallback(label));
        }
        count += 1;
        budget -= tex.len();
        let Some(tree) = objects::typeset(
            &mut font,
            tex,
            true,
            dark,
            (theme.font_size * 0.75).round() as i64,
        ) else {
            return Some(FlowLabel::fallback(label));
        };
        let size = tree.size();
        let columns = (size.width() / (theme.font_size * 0.8))
            .ceil()
            .clamp(1., 28.) as usize;
        let lines = (size.height() / (theme.font_size * config.label_line_height))
            .ceil()
            .clamp(1., 6.) as usize;
        *label = vec!["M".repeat(columns); lines].join("\n");
        Some(FlowLabel::Formula(Box::new(tree)))
    };
    let mut nodes = Vec::new();
    for (id, node) in &mut graph.nodes {
        if let Some(label) = prepare(&mut node.label) {
            nodes.push((id.clone(), label));
        }
    }
    let mut edges = Vec::new();
    for (i, edge) in graph.edges.iter_mut().enumerate() {
        if let Some(label) = edge.label.as_mut().and_then(&mut prepare) {
            edges.push((i, label));
        }
        if edge
            .start_label
            .iter()
            .chain(&edge.end_label)
            .any(|s| !safe_groups(s))
        {
            return None;
        }
    }
    if graph.subgraphs.iter().any(|g| !safe_groups(&g.label)) {
        return None;
    }
    let mut layout = compute_layout(graph, theme, config);
    let mut labels = Vec::new();
    for (id, label) in nodes {
        let node = layout.nodes.get_mut(&id)?;
        let center = (node.x + node.width * 0.5, node.y + node.height * 0.5);
        label.place(&mut node.label, center, &mut labels);
    }
    for (i, label) in edges {
        let edge = layout.edges.get_mut(i)?;
        if edge.from != graph.edges[i].from || edge.to != graph.edges[i].to {
            return None;
        }
        label.place(edge.label.as_mut()?, edge.label_anchor?, &mut labels);
    }
    Some((layout, labels))
}

// Other diagram kinds can also contain inline TeX. Bound recursive brace
// processing before allowing Mermaid to measure those labels.
fn safe_groups(s: &str) -> bool {
    if !s.contains("$$") {
        return true;
    }
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '{' => {
                depth += 1;
                if depth > 32 {
                    return false;
                }
            }
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    true
}

fn render(source: &str, dark: bool) -> Option<objects::Picture> {
    // Bound parsing, layout, generated XML, and finally the pixel buffer.
    // Avoid front matter/directives, external actions and user image URLs.
    if source.is_empty()
        || source.encode_utf16().count() > 50_000
        || source.lines().count() > 1000
        || source.contains("%%{")
        || source.starts_with("---")
        || source.contains("img:")
        || source.matches("subgraph").count() > 48
        || source.matches('&').count() > 128
    {
        return None;
    }
    let mut graph = parse_mermaid_strict(source).ok()?.graph;
    if graph.nodes.len() > 256
        || graph.edges.len() > 1000
        || graph.subgraphs.len() > 48
        || graph.pie_slices.len() > 256
        || (graph.kind != DiagramKind::Flowchart && !safe_groups(source))
    {
        return None;
    }
    graph.node_links.clear();
    let mut theme = if dark { Theme::dark() } else { Theme::modern() };
    theme.font_family = "Helvetica, sans-serif".into();
    theme.background = if dark { "#1c1c1c" } else { "#ffffff" }.into();
    if dark {
        theme.primary_color = "#283444".into();
        theme.primary_border_color = "#6583a6".into();
        theme.primary_text_color = "#e4e5e8".into();
        theme.line_color = "#91acd3".into();
        theme.text_color = "#e4e5e8".into();
    }
    let config = LayoutConfig::default();
    let (layout, labels) = layout_with_math(&mut graph, &theme, &config, dark)?;
    let svg = render_svg(&layout, &theme, &config);
    if svg.len() > 1_000_000
        || svg.contains("<image")
        || svg.contains("<script")
        || svg.contains("<foreignObject")
    {
        return None;
    }
    let tree = objects::parse_vector(&svg, Some(fonts()))?;
    objects::rasterize(&tree, &labels)
}

impl Frame {
    pub(super) fn queue_diagram(
        &self,
        index: usize,
        editor: &WeakEntity<PlainTextEditor>,
        cx: &mut App,
    ) {
        let doc = &self.doc;
        let Block::Code(id) = doc.lines[index].block else {
            return;
        };
        let code = &doc.code[id];
        let separate = RichRow::separate_preview(code.lines.len(), code.body.len());
        if separate && index != code.lines.start {
            return;
        }
        if self.mode != EditorMode::Markdown || doc.diagram(id).is_none() || self.folded(index) {
            return;
        }
        let range =
            doc.lines[code.lines.start].range.start..doc.lines[code.lines.end - 1].range.end;
        if !separate && self.active(&range) && index != code.lines.start {
            return;
        }
        let mut cache = self.cache.borrow_mut();
        if cache.rendering.len() >= 2 || cache.assets.diagram(&code.body).is_some() {
            return;
        }
        let dark = self.palette.dark;
        let key = (code.body.clone(), dark);
        if !cache.rendering.insert(key.clone()) {
            return;
        }
        let editor = editor.clone();
        let task = cx.background_executor().spawn(async move {
            let picture = std::panic::catch_unwind(|| render(&key.0, dark))
                .ok()
                .flatten();
            (key, picture)
        });
        cx.spawn(async move |cx| {
            let (key, picture) = task.await;
            let _ = editor.update(cx, |editor, cx| {
                let Some(state) = &editor.markdown else {
                    return;
                };
                let mut cache = state.cache.borrow_mut();
                cache.rendering.remove(&key);
                // Re-find every copy of this fence in the current revision.
                // Discard results if a body, note or appearance changed.
                if let Some(doc) = &state.doc
                    && state.palette.dark == key.1
                {
                    let mut valid = false;
                    for code in &doc.code {
                        if code.closed
                            && code.language.eq_ignore_ascii_case("mermaid")
                            && code.body == key.0
                        {
                            valid = true;
                            cache.rows.retain(|i, _| !code.lines.contains(i));
                            if code.lines.end <= editor.list.item_count() {
                                editor.list.remeasure_items(code.lines.clone());
                            }
                        }
                    }
                    if valid {
                        cache.assets.insert_diagram(&key.0, picture);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::render;
    #[test]
    fn flowchart_math_is_typeset_at_node_and_edge_centers() {
        let text = r#"flowchart LR
A["$$\frac{a}{b}$$"] -->|$$x^2$$| B["$$\sqrt{\pi}$$"]"#;
        let mut graph = super::parse_mermaid_strict(text).unwrap().graph;
        let theme = super::Theme::modern();
        let config = super::LayoutConfig::default();
        let (layout, labels) = super::layout_with_math(&mut graph, &theme, &config, false).unwrap();
        assert_eq!(labels.len(), 3, "{:?}", graph.nodes);
        assert!(layout.nodes["A"].label.lines.is_empty());
        assert!(layout.edges[0].label.as_ref().unwrap().lines.is_empty());
        let svg = super::render_svg(&layout, &theme, &config);
        let tree = super::objects::parse_vector(&svg, Some(super::fonts())).unwrap();
        let plain = super::objects::rasterize(&tree, &[]).unwrap();
        let with = super::objects::rasterize(&tree, &labels).unwrap();
        let before = plain.image.as_bytes(0).unwrap().as_chunks::<4>().0;
        let after = with.image.as_bytes(0).unwrap().as_chunks::<4>().0;
        let width = (with.width * 2.) as usize;
        for label in &labels {
            let ink = before.iter().zip(after).enumerate().any(|(i, (a, b))| {
                let x = (i % width) as f32 * 0.5;
                let y = (i / width) as f32 * 0.5;
                a != b
                    && (x - label.center.0).abs() <= label.width / 2.
                    && (y - label.center.1).abs() <= label.height / 2.
            });
            assert!(ink, "empty box at {:?}", label.center);
        }
        for dark in [false, true] {
            assert!(render(text, dark).is_some());
        }
        for invalid in [
            r#"graph LR
A["$$\unknownObimCommand{x}$$"] --> B"#,
            r#"graph LR
A["$$ {{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{x$$"]"#,
        ] {
            assert!(render(invalid, false).is_some());
        }
    }

    #[test]
    fn broken_math_is_literal_without_disabling_other_labels() {
        let nested = format!("{}x{}", "{".repeat(2500), "}".repeat(2500));
        let source = r#"flowchart LR
A["$$\frac{a}{b}$$"] --> B["$$\frac{$$"]
B --> C["$$\href{https://example.com}{external}$$"]
C -->|$$\notACommand{a}$$| D[Hello]
D --> E["$$NESTED$$"]"#
            .replace("NESTED", &nested);
        let mut graph = super::parse_mermaid_strict(&source).unwrap().graph;
        let theme = super::Theme::modern();
        let config = super::LayoutConfig::default();
        let (layout, labels) = super::layout_with_math(&mut graph, &theme, &config, false).unwrap();
        assert_eq!(labels.len(), 1);
        assert!(layout.nodes["A"].label.lines.is_empty());
        assert_eq!(layout.nodes["B"].label.lines, [r"$$\frac{$$"]);
        assert_eq!(layout.nodes["D"].label.lines, ["Hello"]);
        assert!(layout.nodes["E"].label.lines.join("").ends_with('…'));
        let svg = super::render_svg(&layout, &theme, &config);
        assert!(svg.contains(r"$$\frac{$$"));
        assert!(svg.contains(r"$$\notACommand{a}$$"));
        assert!(!svg.contains("href=") && !svg.contains("<a "));
        for dark in [true, false] {
            assert!(render(&source, dark).is_some());
        }
    }
    #[test]
    fn supported_diagrams_have_pixels_in_both_themes() {
        for text in [
            "graph TD\nA[Source] --> B[Preview]",
            "flowchart LR\nA[Read] --> B{Ready?}\nB -->|Yes| C[Publish]\nB -->|No| A",
            "sequenceDiagram\nAlice->>Bob: Hello\nBob-->>Alice: Hello!",
            "pie title Time\n\"Editing\" : 6\n\"Reading\" : 4",
            "stateDiagram-v2\n[*] --> Draft\nDraft --> Done",
            "classDiagram\nProject --> Note",
            "erDiagram\nPROJECT ||--o{ NOTE : includes",
            "gitGraph\n    commit\n    branch develop\n    checkout develop\n    commit",
            "mindmap\n  root((Projects))\n    Reading\n    Writing",
            "timeline\n  title Releases\n  2025 : Alpha\n  2026 : Beta",
            "gantt\n  title Writing\n  dateFormat YYYY-MM-DD\n  Draft :a1, 2025-01-01, 3d",
            "journey\n  title Editing\n  section Draft\n    Write: 5: Me",
            "quadrantChart\n  title Status\n  x-axis Short --> Long\n  y-axis Low --> High\n  Task: [0.2,0.8]",
            "xychart-beta\n  title \"Costs\"\n  x-axis [a, b, c]\n  bar [1, 2, 3]",
            "flowchart TB\n%% a comment\nsubgraph Notes\nA[\"Wiki (link)\"] --> B[/Image/]\nend\nclassDef test fill:#eee\nclass B test",
        ] {
            for dark in [false, true] {
                let pic = render(text, dark).unwrap_or_else(|| panic!("no preview for {text}"));
                assert!(pic.width > 10. && pic.height > 10.);
                let bytes = pic.image.as_bytes(0).unwrap();
                assert!(
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[3] > 0 && p[..3] != bytes[..3]),
                    "{text} was blank"
                );
            }
        }
    }
    #[test]
    fn unsupported_diagrams_keep_their_source() {
        for s in [
            "",
            "not a diagram",
            "%%{init: {}}%%\ngraph TD\nA-->B",
            "graph TD\nA@{img: \"file:///x\"}",
        ] {
            assert!(render(s, false).is_none());
        }
        assert!(render(&format!("graph TD\n{}", "A --> B\n".repeat(1001)), true).is_none());
        assert!(render(&format!("graph TD\n{}", "x".repeat(50001)), false).is_none());
    }
}
