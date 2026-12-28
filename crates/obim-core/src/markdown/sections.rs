//! Use the same canonical anchors for navigation and completion. Human
//! titles are a fallback only after checking every canonical slug.
use super::Markdown;
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug)]
pub struct Section {
    pub title: String,
    pub slug: String,
    pub offset: usize,
}

fn slug(title: &str) -> String {
    static LINKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"!?\[([^\]]*)\]\([^)]*\)").unwrap());
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
    static SYMBOLS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}\p{M}_\-\s]").unwrap());
    let titles = LINKS.replace_all(title, "$1");
    let plain = TAGS.replace_all(&titles, "");
    SYMBOLS
        .replace_all(&plain.trim().to_lowercase(), "")
        .replace(char::is_whitespace, "-")
}

impl Section {
    pub fn fragment(&self) -> String {
        const ESCAPE: percent_encoding::AsciiSet = NON_ALPHANUMERIC.remove(b'-').remove(b'_');
        format!("#{}", utf8_percent_encode(&self.slug, &ESCAPE))
    }
}
impl Markdown {
    /// Display the source label without ATX markers or a Setext underline.
    /// The inspector needs the same titles as internal navigation, without
    /// computing normalized URL slugs on every edit.
    pub fn heading_title(&self, heading: &super::Heading) -> String {
        let end = if heading.underline.is_some() {
            self.lines[heading.lines.end - 2].range.end
        } else {
            heading.label.end
        };
        self.source[heading.label.start..end]
            .replace("\r\n", "\n")
            .replace(['\n', '\r'], " ")
            .trim()
            .to_owned()
    }

    pub fn sections(&self) -> Vec<Section> {
        let mut used = HashSet::new();
        let mut suffix = HashMap::<String, usize>::new();
        self.outline()
            .map(|heading| {
                let title = self.heading_title(heading);
                let mut base = slug(&title);
                if base.is_empty() {
                    base = "section".into();
                }
                let mut slug = base.clone();
                if !used.insert(slug.clone()) {
                    let next = suffix.entry(base.clone()).or_default();
                    loop {
                        *next += 1;
                        slug = format!("{base}-{next}");
                        if used.insert(slug.clone()) {
                            break;
                        }
                    }
                }
                Section {
                    title,
                    slug,
                    offset: heading.label.start,
                }
            })
            .collect()
    }

    /// The caller strips the leading hash. A bare hash denotes the top.
    pub fn anchor(&self, fragment: &str) -> Option<usize> {
        if fragment.is_empty() {
            return Some(0);
        }
        if fragment.match_indices('%').any(|(i, _)| {
            !fragment
                .as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|p| p.iter().all(u8::is_ascii_hexdigit))
        }) {
            return None;
        }
        let target = percent_decode_str(fragment)
            .decode_utf8()
            .ok()?
            .to_lowercase()
            .nfc()
            .collect::<String>();
        let sections = self.sections();
        if let Some(h) = sections.iter().find(|h| h.slug.nfc().eq(target.chars())) {
            return Some(h.offset);
        }
        let readable = slug(&target);
        sections
            .iter()
            .find(|h| {
                h.title.to_lowercase().nfc().eq(target.chars())
                    || slug(&h.title).nfc().eq(readable.chars())
            })
            .map(|h| h.offset)
    }
}
