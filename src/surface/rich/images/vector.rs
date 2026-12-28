//! Rasterize static local, pasted or dropped artwork. Never resolve
//! linked files, embedded images, CSS, or fonts from the sender.
use image::DynamicImage;
use resvg::{tiny_skia, usvg};

pub(in crate::surface::rich) fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    const LIMIT: usize = 512 * 1024;
    if bytes.len() > LIMIT {
        return None;
    }
    #[cfg(target_os = "macos")]
    let mut uncompressed = Vec::new();
    #[cfg(target_os = "macos")]
    let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
        use std::io::Read;
        // Apply the same size, node and offline restrictions to SVGZ.
        flate2::read::GzDecoder::new(bytes)
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut uncompressed)
            .ok()?;
        if uncompressed.len() > LIMIT {
            return None;
        }
        uncompressed.as_slice()
    } else {
        bytes
    };
    let xml = std::str::from_utf8(bytes).ok()?;
    let doc = usvg::roxmltree::Document::parse_with_options(
        xml,
        usvg::roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 4096,
            ..Default::default()
        },
    )
    .ok()?;
    if !doc.root_element().has_tag_name("svg") {
        return None;
    }
    for node in doc.descendants().filter(|n| n.is_element()) {
        if node.ancestors().nth(32).is_some()
            || !matches!(
                node.tag_name().name(),
                "svg"
                    | "g"
                    | "defs"
                    | "rect"
                    | "circle"
                    | "path"
                    | "polygon"
                    | "polyline"
                    | "ellipse"
                    | "line"
                    | "linearGradient"
                    | "radialGradient"
                    | "stop"
                    | "title"
                    | "desc"
                    | "clipPath"
            )
        {
            return None;
        }
        for attr in node.attributes() {
            if attr.name() == "href"
                || attr.name().to_ascii_lowercase().starts_with("on")
                || attr
                    .value()
                    .to_ascii_lowercase()
                    .split("url(")
                    .skip(1)
                    .any(|v| !v.trim_start().starts_with('#'))
            {
                return None;
            }
        }
    }
    let opt = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_xmltree(&doc, &opt).ok()?;
    let w = tree.size().width().ceil() as u32;
    let h = tree.size().height().ceil() as u32;
    if tree.root().children().is_empty() || !super::allowed(w, h) || w * h > 4_000_000 {
        return None;
    }
    let mut image = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut image.as_mut());
    super::from_premultiplied(image.take(), w, h)
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn compressed_artwork_shares_the_offline_policy_and_inflated_size_limit() {
    fn gzip(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut stream = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        stream.write_all(bytes).unwrap();
        stream.finish().unwrap()
    }
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="24"><rect width="32" height="24"/></svg>"#;
    let compressed = gzip(svg);
    assert_eq!(decode(&compressed).unwrap().width(), 32);
    assert!(decode(&compressed[..compressed.len() - 3]).is_none());
    let embed = br#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="24"><image href="https://invalid.example/photo.png"/></svg>"#;
    assert!(decode(&gzip(embed)).is_none());
    let mut big = svg.to_vec();
    big.resize(512 * 1024 + 1, b' ');
    assert!(decode(&gzip(&big)).is_none());
}

#[test]
fn pasted_static_artwork_becomes_a_transparent_png() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="24">
      <rect width="16" height="20" fill="#00ffff" opacity="0.5"/>
    </svg>"##;
    let batch = super::prepare(vec![super::Input::Bytes(svg.to_vec())]).unwrap();
    assert!(batch[0].file.path().ends_with(".png"));
    let pixels = image::load_from_memory(batch[0].file.bytes())
        .unwrap()
        .to_rgba8();
    assert_eq!(pixels.dimensions(), (32, 24));
    let [red, green, blue, alpha] = pixels.get_pixel(4, 4).0;
    assert_eq!([red, green, blue], [0, 255, 255]);
    assert!(matches!(alpha, 127 | 128));
    assert_eq!(pixels.get_pixel(26, 4).0[3], 0);
}

#[test]
fn reject_unsupported_or_external_svg_content() {
    for fragment in [
        "<script/>",
        "<image href='file:///tmp/image.png'/>",
        "<image href='data:image/png;base64,xxxx'/>",
        "<use href='#cycle' id='cycle'/>",
        "<g onload='x()'/>",
        "<style>rect{fill:red}</style>",
        "<rect fill='url(http://example.com/svg)'/>",
        "<foreignObject/>",
    ] {
        let xml = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><circle r='6'/>{fragment}</svg>"
        );
        assert!(decode(xml.as_bytes()).is_none(), "{fragment}");
    }
    assert!(decode(b"<!DOCTYPE svg [<!ENTITY x 'test'>]><svg>&x;</svg>").is_none());
    assert!(decode(b"<svg xmlns='http://www.w3.org/2000/svg' width='9999' height='1'><circle r='1'/></svg>").is_none());
    assert!(decode(b"<svg/>").is_none());
}
