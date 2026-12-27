//! Parse only static thumbnail metadata. No DOM, script, remote image URL
//! or markup reaches the renderer. The worker emits one bounded BGRA frame.
use super::request::{Kind, Request, Response, Transport};
use image::{ImageFormat, ImageReader, RgbaImage};
use regex::Regex;
use std::{io::Cursor, sync::LazyLock};
use url::Url;

const CANDIDATES: usize = 4;
const TILE: u32 = 96;

fn decode_attribute(value: &str) -> String {
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)&(amp|quot|apos|lt|gt|#\d+|#x[\da-f]+);").unwrap());
    ENTITY
        .replace_all(value, |m: &regex::Captures<'_>| {
            let entity = m[1].to_ascii_lowercase();
            let symbol = match entity.as_str() {
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                "lt" => '<',
                "gt" => '>',
                number => {
                    let code = if let Some(hex) = number.strip_prefix("#x") {
                        u32::from_str_radix(hex, 16)
                    } else {
                        number[1..].parse()
                    };
                    let Some(symbol) = code.ok().and_then(char::from_u32) else {
                        return String::new();
                    };
                    symbol
                }
            };
            symbol.to_string()
        })
        .into_owned()
}

fn metadata(tag: &str) -> Option<String> {
    static ATTR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\s+([a-z][a-z0-9._:-]*)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
            .unwrap()
    });
    let (mut property, mut name, mut content, mut rel, mut href) = (None, None, None, None, None);
    for m in ATTR.captures_iter(tag) {
        let field = match m[1].to_ascii_lowercase().as_str() {
            "property" => &mut property,
            "name" => &mut name,
            "content" => &mut content,
            "rel" => &mut rel,
            "href" => &mut href,
            _ => continue,
        };
        let raw = m.get(2).or_else(|| m.get(3)).or_else(|| m.get(4))?.as_str();
        field.get_or_insert_with(|| decode_attribute(raw));
    }
    if property.or(name).is_some_and(|p| {
        matches!(
            p.to_ascii_lowercase().as_str(),
            "og:image" | "twitter:image"
        )
    }) {
        content
    } else if rel.is_some_and(|r| {
        r.split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case("icon"))
    }) {
        href
    } else {
        None
    }
}

fn candidates(base: &Url, html: &[u8]) -> Vec<Url> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<!--.*?-->|<script\b[^>]*>.*?</script\s*>|<(?:meta|link)\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap()
    });
    let html = String::from_utf8_lossy(html);
    let links = TAG.find_iter(&html).filter_map(|m| {
        let tag = m.as_str();
        if tag.starts_with("<!--")
            || tag
                .get(1..7)
                .is_some_and(|name| name.eq_ignore_ascii_case("script"))
        {
            return None;
        }
        metadata(tag)
    });
    let mut urls = Vec::new();
    for target in links.chain(std::iter::once("/favicon.ico".into())) {
        if target.trim().is_empty() || target.len() > 8192 || target.contains(char::is_control) {
            continue;
        }
        if let Ok(mut url) = base.join(&target) {
            url.set_fragment(None);
            if !urls.contains(&url) {
                urls.push(url);
                if urls.len() == CANDIDATES {
                    break;
                }
            }
        }
    }
    urls
}

fn thumbnail(response: Response) -> Option<RgbaImage> {
    let format = match response.content_type.as_str() {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::WebP,
        "image/gif" => ImageFormat::Gif,
        "image/x-icon" | "image/vnd.microsoft.icon" => ImageFormat::Ico,
        _ => return None,
    };
    if image::guess_format(&response.bytes).ok()? != format {
        return None;
    }
    let reader = || {
        let mut reader = ImageReader::with_format(Cursor::new(&response.bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        reader
    };
    let (w, h) = reader().into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 8 * 1024 * 1024 {
        return None;
    }
    let image = reader().decode().ok()?;
    // Crop before resizing so very thin banners never need an enormous
    // intermediate bitmap. Use only the first frame of an animated image.
    let side = w.min(h);
    let mut pixels = image
        .crop_imm((w - side) / 2, (h - side) / 2, side, side)
        .resize_exact(TILE, TILE, image::imageops::FilterType::Triangle)
        .into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(pixels)
}

pub(super) fn load(transport: &dyn Transport, url: Url, request: &Request) -> Option<RgbaImage> {
    let (page_url, page) = request.read(transport, url, Kind::Page)?;
    if page.content_type != "text/html" {
        return None;
    }
    for candidate in candidates(&page_url, &page.bytes) {
        if request.stopped() {
            return None;
        }
        if let Some((_, response)) = request.read(transport, candidate, Kind::Image)
            && let Some(bitmap) = thumbnail(response)
            && !request.stopped()
        {
            return Some(bitmap);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_keeps_page_order_resolves_against_redirects_and_deduplicates_targets() {
        let url = Url::parse("https://example.org/article/index").unwrap();
        let html = br#"
            <!-- <link rel=icon href=comment.png> -->
            <script>const text = '<link rel=icon href=script.png>';</script>
            <meta content='card.png?x=1&amp;y=&#x32;' property="og:image">
            <meta name="twitter:image" content="card.png?x=1&y=2">
            <LINK REL="shortcut ICON" HREF="/icon.ico">
            <meta data-name="twitter:image" content="ignored.png">
        "#;
        let found = candidates(&url, html);
        assert_eq!(
            found.iter().map(Url::as_str).collect::<Vec<_>>(),
            [
                "https://example.org/article/card.png?x=1&y=2",
                "https://example.org/icon.ico",
                "https://example.org/favicon.ico",
            ]
        );
        assert_eq!(candidates(&url, b"<link rel=icon href=1><link rel=icon href=2><link rel=icon href=3><link rel=icon href=4><link rel=icon href=5>").len(), CANDIDATES);
    }
}
