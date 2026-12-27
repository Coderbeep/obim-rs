//! Local, read-only Excalidraw previews. Build geometry from data only. No
//! scripts, links, fonts or embedded resources from a scene are executed.
use super::geometry::*;
use obim_native_editor::surface::{PreviewImage, render_diagram};
use serde::{
    Deserialize, Deserializer,
    de::{SeqAccess, Visitor},
};
use std::{
    borrow::Cow,
    fmt::Write as _,
    fs::File,
    io::{self, Read},
    path::Path,
};

const LIMIT: usize = 8 * 1024 * 1024;
const MAX_SHAPES: usize = 10_000;
const MAX_POINTS: usize = 100_000;

pub(in crate::standalone) fn native(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("excalidraw"))
}

pub(super) fn markdown(path: &Path) -> bool {
    path.file_name()
        .and_then(|v| v.to_str())
        .is_some_and(|s| s.to_ascii_lowercase().ends_with(".excalidraw.md"))
}

pub(in crate::standalone) fn read(file: File) -> io::Result<(PreviewImage, u32)> {
    let mut text = String::new();
    file.take((LIMIT + 1) as u64).read_to_string(&mut text)?;
    render(&text)
}

pub(super) fn render(text: &str) -> io::Result<(PreviewImage, u32)> {
    if text.len() > LIMIT {
        return Err(io::Error::other("Drawing exceeds the 8 MiB preview limit."));
    }
    extract(text)
        .and_then(|s| svg(&s))
        .and_then(|(svg, paper)| render_diagram(&svg).map(|image| (image, paper)))
        .ok_or_else(|| io::Error::other("No supported drawing elements to preview."))
}

fn extract(text: &str) -> Option<Cow<'_, str>> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('{') {
        return Some(text.into());
    }
    let body = text
        .rsplit_once("## Drawing")
        .map_or(text, |(_, body)| body);
    for marker in ["~~~", "```"] {
        let Some((_, block)) = body.rsplit_once(&format!("{marker}compressed-json")) else {
            continue;
        };
        let (data, _) = block.split_once(marker)?;
        return decompress(data).map(Cow::Owned);
    }
    for marker in ["~~~", "```"] {
        let Some((_, block)) = body.rsplit_once(&format!("{marker}json")) else {
            continue;
        };
        return block
            .split_once(marker)
            .map(|(data, _)| Cow::Borrowed(data));
    }
    None
}

// Obsidian's compressed-json fence is LZ-String over UTF-16. Each dictionary
// entry is a slice of the output already produced, so long repetitive runs
// don't create a second, unbounded dictionary of expanded strings.
fn decompress(data: &str) -> Option<String> {
    let mut bytes = data.bytes().filter(|b| !b.is_ascii_whitespace());
    let mut pending = 0u8;
    let mut bits = 0u8;
    let mut read = |count: u32| -> Option<usize> {
        let mut value = 0;
        for i in 0..count {
            if bits == 0 {
                pending = match bytes.next()? {
                    b @ b'A'..=b'Z' => b - b'A',
                    b @ b'a'..=b'z' => b - b'a' + 26,
                    b @ b'0'..=b'9' => b - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => return None,
                };
                bits = 6;
            }
            bits -= 1;
            value |= (((pending >> bits) & 1) as usize) << i;
        }
        Some(value)
    };
    let mut dict = vec![0..0; 3];
    let mut output: Vec<u16> = Vec::new();
    let mut previous: Option<usize> = None;
    while dict.len() <= 1_000_000 && output.len() <= LIMIT / 2 {
        let start = output.len();
        let code = read(usize::BITS - dict.len().leading_zeros())?;
        match code {
            0 | 1 => {
                output.push(read(if code == 0 { 8 } else { 16 })? as u16);
                dict.push(start..start + 1);
            }
            2 => {
                return String::from_utf16(&output)
                    .ok()
                    .filter(|s| s.len() <= LIMIT);
            }
            index if index == dict.len() => {
                let from = previous?;
                if start - from + start + 1 > LIMIT / 2 {
                    return None;
                }
                output.extend_from_within(from..start);
                output.push(output[from]);
            }
            index => {
                let range = dict.get(index)?.clone();
                if start + range.len() > LIMIT / 2 {
                    return None;
                }
                output.extend_from_within(range);
            }
        }
        if let Some(from) = previous {
            dict.push(from..start + 1);
        }
        previous = Some(start);
    }
    None
}

#[derive(Deserialize)]
struct Drawing {
    #[serde(rename = "appState")]
    settings: Option<Settings>,
    #[serde(deserialize_with = "elements")]
    elements: Vec<Shape>,
}

#[derive(Deserialize)]
struct Settings {
    #[serde(rename = "viewBackgroundColor")]
    paper: Option<String>,
}

// Check counts while decoding. Even a small file can otherwise allocate
// millions of mostly empty Shape values before the renderer sees it.
fn elements<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Shape>, D::Error> {
    struct Elements;
    impl<'de> Visitor<'de> for Elements {
        type Value = Vec<Shape>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an Excalidraw element array")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut shapes = Vec::new();
            let mut points = 0;
            while let Some(shape) = seq.next_element::<Shape>()? {
                points += shape.points.len();
                if shapes.len() == MAX_SHAPES || points > MAX_POINTS {
                    return Err(serde::de::Error::custom(
                        "Drawing exceeds the preview budget",
                    ));
                }
                shapes.push(shape);
            }
            Ok(shapes)
        }
    }
    d.deserialize_seq(Elements)
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Shape {
    #[serde(rename = "type")]
    kind: String,
    is_deleted: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    angle: f64,
    opacity: Option<f64>,
    stroke_color: String,
    stroke_width: Option<f64>,
    stroke_style: String,
    background_color: String,
    roundness: Option<serde::de::IgnoredAny>,
    points: Vec<[f64; 2]>,
    start_arrowhead: Option<String>,
    end_arrowhead: Option<String>,
    text: String,
    text_align: String,
    font_size: Option<f64>,
    line_height: Option<f64>,
}

fn color<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.starts_with('#')
        && matches!(s.len(), 4 | 5 | 7 | 9)
        && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        s
    } else if s == "transparent" {
        "none"
    } else {
        fallback
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn svg(text: &str) -> Option<(String, u32)> {
    let drawing: Drawing = serde_json::from_str(text).ok()?;
    // Excalidraw uses light ink on dark paper as well as dark ink on
    // white. Keep the saved paper in both the thumbnail and the viewer.
    let paper = drawing
        .settings
        .and_then(|s| s.paper)
        .and_then(|s| {
            let hex = s.strip_prefix('#')?;
            (hex.len() == 6)
                .then(|| u32::from_str_radix(hex, 16).ok())
                .flatten()
        })
        .unwrap_or(0xffffff);
    let mut bounds: Option<Rect> = None;
    let mut body = String::new();
    for s in drawing.elements.iter().filter(|s| !s.is_deleted) {
        let (x, y, w, h) = (s.x, s.y, s.width, s.height);
        if [x, y, w, h, s.angle].iter().any(|v| v.abs() > 1e8) {
            continue;
        }
        let mut extent = Rect::new(pt(0., 0.), pt(w, h));
        let ink = color(&s.stroke_color, "#1e1e1e");
        let fill = color(&s.background_color, "none");
        let width = s.stroke_width.unwrap_or(2.).clamp(0.25, 32.);
        let opacity = s.opacity.unwrap_or(100.).clamp(0., 100.) / 100.;
        let dash = match s.stroke_style.as_str() {
            "dashed" => "stroke-dasharray=\"10 7\"",
            "dotted" => "stroke-dasharray=\"1 6\"",
            _ => "",
        };
        let mut element = String::new();
        match s.kind.as_str() {
            "rectangle" | "frame" => {
                let radius = if s.roundness.is_some() {
                    (w.min(h) * 0.18).min(16.)
                } else {
                    0.
                };
                write!(
                    element,
                    "<rect width=\"{w}\" height=\"{h}\" rx=\"{radius}\"/>"
                )
                .ok()?;
            }
            "ellipse" => write!(
                element,
                "<ellipse cx=\"{0}\" cy=\"{1}\" rx=\"{0}\" ry=\"{1}\"/>",
                w / 2.,
                h / 2.
            )
            .ok()?,
            "diamond" => write!(
                element,
                "<polygon points=\"{},0 {w},{} {},{h} 0,{}\"/>",
                w / 2.,
                h / 2.,
                w / 2.,
                h / 2.
            )
            .ok()?,
            "line" | "arrow" | "freedraw" | "draw" if !s.points.is_empty() => {
                extent = Rect::default();
                element.push_str("<polyline fill=\"none\" points=\"");
                for &[a, b] in &s.points {
                    if a.abs() > 1e8 || b.abs() > 1e8 {
                        return None;
                    }
                    write!(element, "{a},{b} ").ok()?;
                    extent = extent.union(Rect::new(pt(a, b), pt(a, b)));
                }
                element.push_str("\"/>");
                if s.points.len() > 1 {
                    let end = s.points.len() - 1;
                    if s.start_arrowhead.is_some() {
                        arrow(&mut element, s.points[1], s.points[0], width);
                    }
                    if s.end_arrowhead.is_some() || s.kind == "arrow" && s.start_arrowhead.is_none()
                    {
                        arrow(&mut element, s.points[end - 1], s.points[end], width);
                    }
                }
            }
            "text" if !s.text.is_empty() => {
                let font = s.font_size.unwrap_or(20.).clamp(3., 500.);
                let (align, start) = match s.text_align.as_str() {
                    "center" => ("middle", w / 2.),
                    "right" => ("end", w),
                    _ => ("start", 0.),
                };
                let step = font * s.line_height.unwrap_or(1.25).clamp(0.8, 3.);
                for (i, line) in s.text.lines().take(500).enumerate() {
                    let top = font + i as f64 * step;
                    write!(element,"<text x=\"{start}\" y=\"{top}\" text-anchor=\"{align}\" font-size=\"{font}\" stroke=\"none\" fill=\"{ink}\">{}</text>",escape(line)).ok()?;
                }
            }
            _ => continue,
        }
        let c = extent.center();
        let (sin, cos) = s.angle.sin_cos();
        let rotated = CORNERS
            .into_iter()
            .map(|corner| {
                let d = extent.corner(corner) - c;
                let p = pt(x, y) + c + pt(cos * d.x - sin * d.y, sin * d.x + cos * d.y);
                Rect::new(p, p)
            })
            .reduce(Rect::union)?
            .expand(width);
        bounds = Some(bounds.map_or(rotated, |b| b.union(rotated)));
        write!(body,"<g transform=\"translate({x} {y}) rotate({} {} {})\" stroke=\"{ink}\" stroke-width=\"{width}\" fill=\"{fill}\" opacity=\"{opacity}\" {dash}>{element}</g>",s.angle.to_degrees(),c.x,c.y).ok()?;
        if body.len() > LIMIT {
            return None;
        }
    }
    let area = bounds?.expand(16.);
    let size = area.size();
    let ratio = (760. / size.x.max(size.y)).min(2.);
    let sheet = format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#{paper:06x}\"/>",
        area.min.x, area.min.y, size.x, size.y
    );
    Some((
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\" stroke-linejoin=\"round\" stroke-linecap=\"round\">{sheet}{body}</svg>",
            size.x * ratio,
            size.y * ratio,
            area.min.x,
            area.min.y,
            size.x,
            size.y
        ),
        paper,
    ))
}

fn arrow(out: &mut String, [x, y]: [f64; 2], [a, b]: [f64; 2], width: f64) {
    let d = pt(x - a, y - b);
    let tangent = d * ((width * 5.).clamp(9., 24.) / d.length().max(0.01));
    let normal = pt(-tangent.y, tangent.x) * 0.45;
    let c = pt(a, b) + tangent;
    let l = c + normal;
    let r = c - normal;
    let _ = write!(
        out,
        "<polyline fill=\"none\" stroke-dasharray=\"none\" points=\"{},{} {a},{b} {},{}\"/>",
        l.x, l.y, r.x, r.y
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    const RAW: &str = r#"{"type":"excalidraw","version":2,"elements":[{"type":"rectangle","x":2,"y":4,"width":280,"height":80},{"type":"text","x":8,"y":20,"width":200,"height":40,"text":"Test 🌱 café 日本語"}]}"#;
    // compressToBase64(RAW), generated independently with LZ-String 1.5.
    const COMPRESSED: &str = "N4IgLgngDgpiBcIYA8DGBDANgSwCYCd0B3EAGhADcZ8BnbAewDsEAmcmTGAWxkbBoQBtUJFgIQ+GKjDpGAc05kQyVuQgIALOSJ4wAC1YAOAAzk9MbHL1gEJgL6kR0OIjAob5FfENrWpkDq4+n7+5pbWmv5uyDaIACowNGAABIA8G4CM+8kYAGYAl8mAp6aANOaAeVEgdgC6dkA==";

    #[test]
    fn both_markdown_encodings_match_the_original_drawing() {
        let folded = format!("{}\r\n{}", &COMPRESSED[..40], &COMPRESSED[40..]);
        assert_eq!(decompress(&folded).as_deref(), Some(RAW));
        let compressed = format!(
            "---\nexcalidraw-plugin: parsed\n---\n## Drawing\n```compressed-json\n{folded}\n```\n%%"
        );
        let markdown = format!("## Drawing\n~~~json\n{RAW}\n~~~");
        for text in [RAW, &compressed, &markdown] {
            let data = extract(text).unwrap();
            assert_eq!(data.trim(), RAW);
            let (image, paper) = svg(&data).unwrap();
            assert_eq!(paper, 0xffffff);
            assert!(image.contains("Test 🌱 café 日本語"));
            assert!(image.contains("<rect"));
        }
    }

    #[test]
    fn invalid_or_empty_drawings_fail_closed() {
        for s in ["!", "=", "A", "", &COMPRESSED[..32]] {
            assert!(decompress(s).is_none());
        }
        for s in [
            "",
            "## Drawing\n~~~json\n{}",
            "~~~compressed-json\nBAD\n~~~",
            r#"{"elements":[{"type":"rectangle","isDeleted":true}]}"#,
        ] {
            assert!(render(s).is_err());
        }
    }

    #[test]
    fn preview_limits_apply_while_reading_even_invisible_shapes() {
        let many = format!(r#"{{"elements":[{}{{}}]}}"#, "{},".repeat(MAX_SHAPES));
        assert!(serde_json::from_str::<Drawing>(&many).is_err());
        let points = format!(
            r#"{{"elements":[{{"isDeleted":true,"points":[{}[0,0]]}}]}}"#,
            "[0,0],".repeat(MAX_POINTS)
        );
        assert!(serde_json::from_str::<Drawing>(&points).is_err());
    }

    #[test]
    fn render_only_supported_geometry_and_escape_text() {
        let json = r##"{"appState":{"viewBackgroundColor":"#172b4d"},"elements":[
            {"type":"text","x":-200,"text":"<image href='file:///foo'/> & </text>","strokeColor":"url(file:///foo)"},
            {"type":"ellipse","width":120,"height":90,"angle":0.5,"strokeStyle":"dashed"},
            {"type":"diamond","width":80,"height":80,"backgroundColor":"#abcdef"},
            {"type":"freedraw","points":[[5,7],[20,10],[24.2,16.3]]},
            {"type":"arrow","points":[[0,0],[12,7],[99,90]],"startArrowhead":"arrow","endArrowhead":"arrow"},
            {"type":"text","text":"old","isDeleted":true},
            {"type":"image","fileId":"linked"}
        ]}"##;
        let (output, paper) = svg(json).unwrap();
        assert_eq!(paper, 0x172b4d);
        assert!(output.contains("fill=\"#172b4d\""));
        assert!(output.contains("&lt;image") && output.contains("&amp;"));
        assert!(!output.contains("<image") && !output.contains("url(") && !output.contains("old"));
        assert!(
            output.contains("#abcdef")
                && output.contains("<ellipse")
                && output.contains("<polygon")
        );
        assert_eq!(output.matches("<polyline").count(), 4);
    }
}
