//! Convert between literal resource names and their Markdown spellings.
use std::path::{Component, Path};
use unicode_normalization::UnicodeNormalization;

pub fn key(value: &str) -> String {
    value.nfc().collect::<String>().to_lowercase()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Note,
    Text,
    Image,
    Pdf,
}

impl FileKind {
    pub fn of(path: &str) -> Option<Self> {
        use obim_core::file_type::FileType;
        match FileType::of(Path::new(path)) {
            FileType::Markdown => Some(Self::Note),
            FileType::Text | FileType::Json | FileType::Canvas => Some(Self::Text),
            FileType::Pdf => Some(Self::Pdf),
            FileType::Image => Some(Self::Image),
            FileType::External => {
                obim_core::file_type::is_image_attachment(Path::new(path)).then_some(Self::Image)
            }
        }
    }
}

// Decode Markdown URIs once per segment. Wiki paths are already literal.
// Treat an encoded slash, parent component or device prefix as invalid.
pub fn relative(raw: &str, wiki: bool) -> Option<String> {
    if raw.len() > 4096 || raw.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for piece in raw.split('/') {
        if piece.is_empty() || piece == "." {
            continue;
        }
        let decoded = if wiki {
            std::borrow::Cow::Borrowed(piece)
        } else {
            // A literal percent in a filename can look like an invalid
            // UTF-8 byte (e.g. "100%Bad.md" or "Photo%FF.png"). Never
            // substitute a replacement character and select another file.
            percent_encoding::percent_decode_str(piece)
                .decode_utf8()
                .unwrap_or(std::borrow::Cow::Borrowed(piece))
        };
        if decoded.is_empty()
            || matches!(decoded.as_ref(), "." | "..")
            || decoded.contains(['/', '\\', ':'])
            || decoded.contains(char::is_control)
        {
            return None;
        }
        parts.push(decoded);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub fn note_stem(path: &str) -> &str {
    if FileKind::of(path) == Some(FileKind::Note) {
        path.rsplit_once('.').unwrap().0
    } else {
        path
    }
}

pub fn for_markdown(path: &str) -> String {
    // serialize_destination will escape punctuation and surround spaces.
    // These characters would otherwise change how the URI is resolved.
    // The workspace PDF resolver always decodes URI escapes, including
    // literal percent sequences that happen to name an existing file.
    if relative(path, false).is_some()
        && !path.contains(['#', '?'])
        && !(path.contains('%') && FileKind::of(path) == Some(FileKind::Pdf))
    {
        return path.to_owned();
    }
    path.replace('%', "%25")
        .replace('#', "%23")
        .replace('?', "%3F")
}

/// A file from the explorer keeps its actual destination, including the
/// extension. The link text is the filename without its last extension.
pub fn file_link(label: &str, path: &str, image: bool) -> String {
    file_link_to_section(label, path, image, None).0
}

fn file_link_to_section(
    label: &str,
    path: &str,
    image: bool,
    section: Option<&obim_core::markdown::Section>,
) -> (String, Option<String>) {
    let mut link = String::new();
    if image {
        link.push('!');
    }
    link.push('[');
    for ch in label.chars() {
        if matches!(ch, '\\' | '[' | ']') || image && ch == '|' {
            link.push('\\');
        }
        link.push(ch);
    }
    link.push_str("](");
    let mut target = for_markdown(path);
    let shadow = (target != path).then(|| target.clone());
    if let Some(section) = section {
        target.push_str(&section.fragment());
    }
    link.push_str(&obim_core::markdown::serialize_destination(&target, false));
    link.push(')');
    (link, shadow)
}

/// Link to an existing workspace entry. Pin images to the root when the
/// note is in a subfolder, where a note-local file could take precedence.
pub fn workspace_link(path: &Path, nested: bool) -> Option<String> {
    workspace_link_to_section(path, nested, None).map(|(link, _)| link)
}

/// Include a selected heading when supplied. The second value is a literal
/// filename to check for collisions with the percent-encoded destination.
pub fn workspace_link_to_section(
    path: &Path,
    nested: bool,
    section: Option<&obim_core::markdown::Section>,
) -> Option<(String, Option<String>)> {
    let raw = path.to_str()?;
    if raw.len() > 4096
        || raw.contains(['\\', ':'])
        || raw.contains(char::is_control)
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let label = path.file_stem()?.to_str()?;
    let image = obim_core::file_type::is_image_attachment(path);
    // The folder resolver prefers note-local images. Pin the workspace
    // path when a sibling could shadow the dragged file. A leading www.
    // must also stay local when clicked.
    let web = raw.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("www."));
    let raw = if nested && (image || web) {
        format!("/{raw}")
    } else if web {
        format!("./{raw}")
    } else {
        raw.to_owned()
    };
    Some(file_link_to_section(label, &raw, image, section))
}

#[cfg(test)]
mod tests {
    use super::{Path, workspace_link};
    use obim_core::{Session, markdown::Markdown};

    #[test]
    fn explorer_paths_are_links_or_embeds_with_literal_labels() {
        for (file, expected) in [
            ("notes/plan.md", "[plan](notes/plan.md)"),
            ("assets/diagram.png", "![diagram](assets/diagram.png)"),
            ("a.b.pdf", "[a.b](a.b.pdf)"),
            ("archive.zip", "[archive](archive.zip)"),
            ("Images/雪 (v2).JPEG", "![雪 (v2)](<Images/雪 (v2).JPEG>)"),
            ("a [b]&c.md", r"[a \[b\]&c](<a \[b\]\&c.md>)"),
            ("Case #1?.md", "[Case #1?](<Case %231%3F.md>)"),
            ("100%25.md", "[100%25](100%25.md)"),
            ("100%25.pdf", "[100%25](100%2525.pdf)"),
            ("www.example.md", "[www.example](./www.example.md)"),
            (
                "not-previewable.psd",
                "[not-previewable](not-previewable.psd)",
            ),
            ("readme", "[readme](readme)"),
        ] {
            let link = workspace_link(Path::new(file), false).unwrap();
            assert_eq!(link, expected);
            let doc = Markdown::parse(&Session::new("test".into(), &link).snapshot());
            assert!(doc.spans.iter().any(|span| {
                matches!(span.kind, obim_core::markdown::Kind::Link { image, .. } if image == expected.starts_with('!'))
                    && span.range == (0..link.len())
            }), "{file}: {link}");
        }
        assert_eq!(
            workspace_link(Path::new("x.png"), true).as_deref(),
            Some("![x](/x.png)")
        );
        assert_eq!(
            workspace_link(Path::new("www.example.md"), true).as_deref(),
            Some("[www.example](/www.example.md)")
        );
        for file in [
            "",
            "/tmp/file.md",
            "../file",
            "a/../b",
            "a\nb.md",
            "data:x",
            r"a\b",
        ] {
            assert!(workspace_link(Path::new(file), false).is_none(), "{file}");
        }
    }
}
