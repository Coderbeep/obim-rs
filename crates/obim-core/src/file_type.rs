//! Match Obim's desktop file handling from a path. Unlike a request MIME type,
//! a local type comes from the same extension table every time. Keep sorting
//! groups and clipboard conversions separate from permission to edit a file.
mod extensions;

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileType {
    Markdown,
    /// JSON Canvas uses the same writable UTF-8 session as a text document.
    /// The standalone host presents that session on a spatial board.
    Canvas,
    Json,
    Text,
    Pdf,
    Image,
    External,
}

impl FileType {
    pub fn of(path: &Path) -> Self {
        let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
            return Self::External;
        };
        Self::extension(extension)
    }

    pub fn extension(extension: &str) -> Self {
        // Native editable board, independent of the generated MIME table.
        if extension.eq_ignore_ascii_case("canvas") {
            return Self::Canvas;
        }
        if extension.as_bytes().iter().any(u8::is_ascii_uppercase) {
            extensions::classify(&extension.to_ascii_lowercase())
        } else {
            extensions::classify(extension)
        }
    }

    pub fn plain(self) -> bool {
        matches!(self, Self::Text | Self::Json | Self::Canvas)
    }
}

/// Markdown and the macOS pasteboard accept TIFF, even though a standalone
/// TIFF opens through the system application. Wiki embeds use a narrower list.
pub fn is_image_attachment(path: &Path) -> bool {
    FileType::of(path) == FileType::Image
        || path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("tif") || ext.eq_ignore_ascii_case("tiff"))
}

pub fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg") || ext.eq_ignore_ascii_case("svgz"))
}

/// Only named, visible Knap sources are templates. Their generated task
/// notes are ordinary Markdown documents.
pub fn template_title(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let suffix = ".knap.md";
    let (stem, end) = name.split_at_checked(name.len().checked_sub(suffix.len())?)?;
    (!stem.trim().is_empty() && !stem.starts_with('.') && end.eq_ignore_ascii_case(suffix))
        .then_some(stem)
}

pub fn is_template(path: &Path) -> bool {
    template_title(path).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_names_match_for_rendering_and_task_discovery() {
        assert_eq!(
            template_title(Path::new("Work/Résumé.KNAP.MD")),
            Some("Résumé")
        );
        for name in [
            "Plan.md",
            ".private.knap.md",
            ".knap.md",
            "  .knap.md",
            "a.knap.md.bak",
            "雪",
        ] {
            assert!(!is_template(Path::new(name)), "{name}");
        }
    }
    #[test]
    fn path_matching_is_case_insensitive_and_uses_the_last_extension() {
        for (names, expected) in [
            ("Plan.md week.Markdown Read.mkd", FileType::Markdown),
            ("Ideas.canvas map.CANVAS", FileType::Canvas),
            (
                "a.JsON map.GEOJSON file.jsonld Book.ipynb config.webmanifest",
                FileType::Json,
            ),
            (
                "t.CPP a.ts templates.GraphQL b.jsonC a.JSON5 a.gpx list.VCF sub.VTT note.xhtml",
                FileType::Text,
            ),
            (
                "picture.jpe art.svGZ map.svg img.dib icon.ico photo.AVIF",
                FileType::Image,
            ),
            ("paper.Pdf", FileType::Pdf),
            (
                "README .hidden .json dir.md/item note.md.bak f.tiff archive.zip audio.mp3 f.bin",
                FileType::External,
            ),
        ] {
            for name in names.split_whitespace() {
                assert_eq!(FileType::of(Path::new(name)), expected, "{name}");
            }
        }
        assert!(is_image_attachment(Path::new("Scan.TIFF")));
        assert!(FileType::of(Path::new("Board.canvas")).plain());
        assert!(!is_image_attachment(Path::new("Board.canvas")));
        assert_eq!(
            FileType::of(Path::new("Board.canvas.md")),
            FileType::Markdown
        );
        assert!(!is_image_attachment(Path::new("Scan.doc")));
        assert!(is_svg(Path::new("picture.SvgZ")));
        assert!(!is_svg(Path::new("picture.svg.old")));
    }
}
