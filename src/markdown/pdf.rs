//! Parse Obim PDF references into editor intents. Resolving and opening a
//! file is a separate host decision and never a side effect of parsing.
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfReference {
    pub path: String,
    pub page: u64,
    pub focus: Option<PdfFocus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PdfFocus {
    Annotation(String),
    InvalidAnnotation,
    InvalidSelection,
    Selection {
        start: (u32, u32),
        end: (u32, u32),
    },
    /// A captured quotation binds the same PDF.js range to the source edition.
    /// Hosts must verify the check before revealing or painting the selection.
    Quote {
        start: (u32, u32),
        end: (u32, u32),
        check: [u8; 16],
    },
}

fn numbers(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit())
}

impl PdfFocus {
    pub fn selection_bounds(&self) -> Option<((u32, u32), (u32, u32))> {
        match *self {
            Self::Selection { start, end } | Self::Quote { start, end, .. } => Some((start, end)),
            _ => None,
        }
    }

    pub fn is_quote(&self) -> bool {
        matches!(self, Self::Quote { .. })
    }

    fn selection(text: &str) -> Option<Self> {
        let mut parts = text.split(',');
        let mut coordinate = || {
            let s = parts.next()?;
            numbers(s)
                .then(|| s.parse::<u32>().ok())?
                .filter(|&n| n <= 1_000_000)
        };
        let start = (coordinate()?, coordinate()?);
        let end = (coordinate()?, coordinate()?);
        (start < end && parts.next().is_none()).then_some(Self::Selection { start, end })
    }

    fn annotation(id: &str) -> Option<Self> {
        let (obj, generation) = id.split_once('R')?;
        (id.len() <= 64 && numbers(obj) && (generation.is_empty() || numbers(generation)))
            .then(|| Self::Annotation(id.into()))
    }
}

pub(super) fn has_pdf_suffix(value: &str) -> bool {
    ends_in_pdf(value.split_once('#').map_or(value, |(p, _)| p))
}

// A decoded path can contain a literal '#'. Split the URI before decoding.
fn ends_in_pdf(path: &str) -> bool {
    path.get(path.len().saturating_sub(4)..)
        .is_some_and(|ext| ext.eq_ignore_ascii_case(".pdf"))
}

const ENCODE: percent_encoding::AsciiSet = NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'.')
    .remove(b'-')
    .remove(b'_')
    .remove(b'~');

impl PdfReference {
    /// Convert a literal PDF wiki destination to a portable, validated URI.
    pub fn wiki_uri(value: &str) -> Option<String> {
        wiki_uri(value)
    }

    /// Copy the same page-only reference used by Obim. Wiki targets keep
    /// literal filenames. A name with wiki delimiters needs an encoded URI.
    pub fn page_link(relative: &str, page: u64) -> Option<String> {
        Self::passage_link(relative, page, None)
    }

    /// Make portable Obim references. Never expose a direct dictionary's
    /// page slot or an unresolved range as a durable link.
    pub fn passage_link(relative: &str, page: u64, focus: Option<&PdfFocus>) -> Option<String> {
        // Copied references have no source note. Emit only a canonical path
        // from the workspace root, even though typed links may traverse upward.
        if relative
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
        {
            return None;
        }
        let suffix = match focus {
            None => String::new(),
            Some(PdfFocus::Annotation(id)) if PdfFocus::annotation(id).is_some() => {
                format!("&annotation={id}")
            }
            Some(focus) => {
                let ((a, b), (c, d)) = focus.selection_bounds()?;
                let range = format!("{a},{b},{c},{d}");
                PdfFocus::selection(&range)?;
                let mut suffix = format!("&selection={range}");
                if let PdfFocus::Quote { check, .. } = focus {
                    suffix.push_str(&format!("&obim-quote={:032x}", u128::from_be_bytes(*check)));
                }
                suffix
            }
        };
        // Quote labels must distinguish identically named papers in a draft.
        let stem = if focus.is_some_and(PdfFocus::is_quote) {
            relative.get(..relative.len().checked_sub(4)?)?
        } else {
            std::path::Path::new(relative).file_stem()?.to_str()?
        };
        let label = format!("{stem}, p. {page}");
        let target = format!("{relative}#page={page}{suffix}");
        if wiki_uri(&target).is_some() && !relative.contains(['#', '?']) {
            return Some(format!("[[{target}|{label}]]"));
        }
        let target = format!(
            "{}#page={page}{suffix}",
            utf8_percent_encode(relative, &ENCODE)
        );
        Self::parse(&target)?;
        let mut escaped = String::new();
        for ch in label.chars() {
            if "\\`*_{}[]()#+-.!<>|&$~".contains(ch) || (ch == '%' && label.contains("%%")) {
                escaped.push('\\');
            }
            escaped.push(ch);
        }
        Some(format!("[{escaped}]({target})"))
    }
    /// Explicit PDF parameters distinguish references (even malformed
    /// ones) from a wiki note like [[Manual.pdf#History]].
    pub fn is_reference(uri: &str) -> bool {
        let Some((path, fragment)) = uri.rsplit_once('#') else {
            return false;
        };
        if !ends_in_pdf(&percent_decode_str(path).decode_utf8_lossy()) {
            return false;
        }
        fragment.split('&').any(|pair| {
            pair.contains('=')
                && url::form_urlencoded::parse(pair.as_bytes())
                    .next()
                    .is_some_and(|(key, _)| {
                        matches!(
                            &*key,
                            "page"
                                | "selection"
                                | "annotation"
                                | "comment"
                                | "color"
                                | "obim-scope"
                                | "obim-quote"
                        )
                    })
        })
    }

    /// Decode exactly once. Only a host with a retained workspace root may
    /// normalize literal parent segments relative to the source document.
    pub fn workspace_path(raw: &str) -> Option<String> {
        if raw.starts_with('/')
            || raw.contains(['#', '?', '\\', ':'])
            || raw.contains(char::is_whitespace)
        {
            return None;
        }
        let mut path = String::new();
        for (i, segment) in raw.split('/').enumerate() {
            if segment.match_indices('%').any(|(i, _)| {
                !segment
                    .as_bytes()
                    .get(i + 1..i + 3)
                    .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
            }) {
                return None;
            }
            let s = percent_decode_str(segment).decode_utf8().ok()?;
            if s.contains(['/', '\\', ':'])
                || s.contains(char::is_control)
                || (s != segment && matches!(s.as_ref(), "." | ".."))
            {
                return None;
            }
            if i > 0 {
                path.push('/');
            }
            path.push_str(&s);
        }
        ends_in_pdf(&path).then_some(path)
    }

    pub fn parse(uri: &str) -> Option<Self> {
        let reference = Self::parse_workspace(uri)?;
        (!reference.path.split('/').any(|s| s == "..")).then_some(reference)
    }

    /// The caller must resolve the decoded path against the source and verify
    /// containment before using it. Standalone documents use parse instead.
    pub fn parse_workspace(uri: &str) -> Option<Self> {
        let (raw, fragment) = uri.rsplit_once('#')?;
        let path = Self::workspace_path(raw)?;
        let mut page = None;
        let mut focus = None;
        let mut check = None;
        for (key, v) in url::form_urlencoded::parse(fragment.as_bytes()) {
            match &*key {
                "page" if page.is_none() && numbers(&v) => {
                    let n = v.parse::<u64>().ok()?;
                    if !(1..=9_007_199_254_740_991).contains(&n) {
                        return None;
                    }
                    page = Some(n);
                }
                "selection" if focus.is_none() => {
                    focus = Some(PdfFocus::selection(&v).unwrap_or(PdfFocus::InvalidSelection))
                }
                "obim-quote" if check.is_none() => {
                    if v.len() != 32 || !v.bytes().all(|c| c.is_ascii_hexdigit()) {
                        return None;
                    }
                    check = Some(u128::from_str_radix(&v, 16).ok()?.to_be_bytes());
                }
                "annotation" if focus.is_none() => {
                    focus = Some(PdfFocus::annotation(&v).unwrap_or(PdfFocus::InvalidAnnotation))
                }
                _ => return None,
            }
        }
        if let Some(check) = check {
            let (start, end) = focus?.selection_bounds()?;
            focus = Some(PdfFocus::Quote { start, end, check });
        }
        Some(Self {
            path,
            page: page?,
            focus,
        })
    }
}

// Wiki targets are literal filenames. Even valid percent escapes are part
// of their names, unlike URI destinations in regular Markdown.
pub(super) fn wiki_uri(value: &str) -> Option<String> {
    let (path, params) = value.split_once('#')?;
    if !has_pdf_suffix(path)
        || path.trim() != path
        || path.starts_with('/')
        || path.contains(['|', '^', ':', '[', ']', '\\'])
        || path.contains("%%")
        || path.contains(char::is_control)
    {
        return None;
    }
    let encoded = format!("{}#{params}", utf8_percent_encode(path, &ENCODE));
    PdfReference::parse_workspace(&encoded).map(|_| encoded)
}

// Markdown-it unescapes HTML entities in PDF destinations. Reuse the
// existing CommonMark parser for a bounded, single reference, leaving
// escaped ampersands and non-PDF filenames intact.
pub(super) fn entity(chars: impl Iterator<Item = char>) -> Option<(usize, String)> {
    let mut raw = String::from("&");
    for c in chars.take(33) {
        raw.push(c);
        if c == ';' {
            let value: String = pulldown_cmark::Parser::new(&raw)
                .filter_map(|event| match event {
                    pulldown_cmark::Event::Text(text) => Some(text.into_string()),
                    _ => None,
                })
                .collect();
            return (value != raw && !value.is_empty()).then_some((raw.len() - 1, value));
        }
        if c != '#' && !c.is_ascii_alphanumeric() {
            break;
        }
    }
    None
}
