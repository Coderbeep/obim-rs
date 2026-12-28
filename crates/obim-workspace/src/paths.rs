//! Portable workspace names and root-relative changes. The host checks
//! permissions and file identities before applying any changes.
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::HashSet,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Folder,
    Note,
    Canvas,
    Image,
    Archive,
    Pdf,
    PdfNotes,
    Other,
}

impl Kind {
    pub fn file(path: &Path) -> Self {
        use obim_core::file_type::FileType;
        let extension = path
            .extension()
            .and_then(OsStr::to_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        match FileType::extension(&extension) {
            FileType::Markdown => Self::Note,
            FileType::Canvas => Self::Canvas,
            FileType::Pdf => Self::Pdf,
            FileType::Image => Self::Image,
            _ => match extension.as_str() {
                "7z" | "bz" | "bz2" | "gz" | "gzip" | "jar" | "rar" | "tar" | "tbz" | "tbz2"
                | "tgz" | "war" | "xz" | "zip" | "zst" => Self::Archive,
                _ => Self::Other,
            },
        }
    }

    pub fn opens(self) -> bool {
        self != Self::Folder
    }

    pub fn branch(self) -> bool {
        matches!(self, Self::Folder | Self::PdfNotes)
    }

    /// Use the physical filename, including the PDF extension for a grouped PDF.
    pub fn edit_name(self, name: &OsStr) -> io::Result<&str> {
        if self == Kind::Folder {
            name.to_str()
        } else {
            Path::new(name).file_stem().and_then(OsStr::to_str)
        }
        .ok_or_else(|| io::Error::other("This name is not UTF-8."))
    }

    pub fn renamed(self, original: &OsStr, value: &str) -> io::Result<String> {
        let mut name = NewKind::Folder.filename(value)?;
        if self != Kind::Folder
            && let Some(ext) = Path::new(original).extension().and_then(OsStr::to_str)
            && !name
                .to_lowercase()
                .ends_with(&format!(".{}", ext.to_lowercase()))
        {
            name.push('.');
            name.push_str(ext);
        }
        NewKind::Folder.filename(&name)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NewKind {
    Note,
    Canvas,
    Folder,
}

/// Keep names portable across Obim workspaces on macOS, Windows and Linux.
pub fn portable(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || stem
            .strip_prefix("com")
            .or_else(|| stem.strip_prefix("lpt"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
    !name.is_empty()
        && !device
        && name.trim() == name
        && !name.ends_with('.')
        && !name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        && !name.contains(char::is_control)
}

impl NewKind {
    /// Propose the first unused default title from a single directory listing.
    /// Include Markdown stems so alternate note extensions reserve the title.
    pub fn suggest(
        self,
        entries: impl IntoIterator<Item = io::Result<(PathBuf, Kind)>>,
    ) -> io::Result<String> {
        let mut names = HashSet::new();
        for entry in entries {
            let (path, kind) = entry?;
            let name = path
                .file_name()
                .ok_or_else(|| io::Error::other("Missing entry name."))?;
            if (kind == Kind::Note || kind == Kind::Canvas && self == Self::Canvas)
                && let Some(stem) = path.file_stem()
            {
                names.insert(stem.to_string_lossy().to_lowercase());
            }
            names.insert(name.to_string_lossy().to_lowercase());
        }
        let prefix = match self {
            Self::Note => "Untitled",
            Self::Canvas => "Canvas",
            Self::Folder => "New folder",
        };
        let mut i = 1;
        loop {
            let name = format!("{prefix} {i}");
            if !names.contains(&name.to_lowercase()) {
                return Ok(name);
            }
            i += 1;
        }
    }

    pub fn filename(self, value: &str) -> io::Result<String> {
        let value = value.trim();
        if value.is_empty() {
            return Err(io::Error::other("Enter a name."));
        }
        if value.starts_with('.') || !portable(value) {
            return Err(io::Error::other(
                "Choose a portable name without reserved characters or a leading or trailing dot.",
            ));
        }
        let name = if self == Self::Note && Kind::file(Path::new(value)) != Kind::Note {
            format!("{value}.md")
        } else if self == Self::Canvas && Kind::file(Path::new(value)) != Kind::Canvas {
            format!("{value}.canvas")
        } else {
            value.to_owned()
        };
        if name.len() > 255 {
            return Err(io::Error::other("Choose a shorter name."));
        }
        Ok(name)
    }
}

/// An empty setting denotes the workspace root.
pub fn normalize_directory(value: &str) -> Option<PathBuf> {
    let portable = value.trim().replace('\\', "/");
    if portable.starts_with('/') {
        return None;
    }
    let mut relative = PathBuf::new();
    if portable.is_empty() {
        return Some(relative);
    }
    for component in portable.trim_end_matches('/').split('/') {
        if NewKind::Folder.filename(component).ok()? != component {
            return None;
        }
        relative.push(component);
    }
    Some(relative)
}

/// Companion directory of a PDF, including the original file extension.
pub fn companion(path: &Path) -> PathBuf {
    let mut notes = path.as_os_str().to_owned();
    notes.push(".notes");
    notes.into()
}

/// The PDF that would own this companion folder, if the file exists.
pub fn companion_pdf(path: &Path) -> Option<PathBuf> {
    if path.extension()? != "notes" {
        return None;
    }
    let pdf = path.with_extension("");
    (Kind::file(&pdf) == Kind::Pdf).then_some(pdf)
}

/// Keep selection order and host identity data while removing duplicates
/// and descendants. Supply physical paths, including the PDF itself for a
/// grouped PDF. Selecting a PDF also covers everything in its companion.
pub fn selection_roots<T: Clone>(
    items: &[T],
    physical: impl Fn(&T) -> (Kind, Arc<Path>),
) -> Vec<T> {
    let mut covered = HashSet::new();
    let entries = items
        .iter()
        .map(|item| {
            let (kind, path) = physical(item);
            match kind {
                Kind::Folder => {
                    covered.insert(path.clone());
                }
                Kind::Pdf | Kind::PdfNotes => {
                    covered.insert(Arc::from(companion(&path)));
                }
                _ => {}
            }
            (item, path)
        })
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter_map(|(item, path)| {
            if path.ancestors().skip(1).any(|p| covered.contains(p)) || !seen.insert(path) {
                None
            } else {
                Some(item.clone())
            }
        })
        .collect()
}

pub fn numbered(name: &OsStr, index: usize) -> OsString {
    if index == 0 {
        return name.to_owned();
    }
    let path = Path::new(name);
    let mut result = path.file_stem().unwrap_or(name).to_owned();
    result.push(format!(" {index}"));
    if let Some(ext) = path.extension() {
        result.push(".");
        result.push(ext);
    }
    result
}

/// Use canonical decomposition for case-insensitive collision checks.
pub fn folded(name: &OsStr) -> String {
    name.to_string_lossy()
        .nfd()
        .collect::<String>()
        .to_lowercase()
}

// Compare digit runs without rounding long numbers or losing leading-zero ties.
// The outer sort uses the original spelling (and then raw bytes) for final ties.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a, b);
    while !x.is_empty() && !y.is_empty() {
        let run = |s: &str| {
            s.bytes()
                .take_while(|c| c.is_ascii_digit() == s.as_bytes()[0].is_ascii_digit())
                .count()
        };
        let (left, right) = (&x[..run(x)], &y[..run(y)]);
        let order = if left.as_bytes()[0].is_ascii_digit() && right.as_bytes()[0].is_ascii_digit() {
            let (l, r) = (left.trim_start_matches('0'), right.trim_start_matches('0'));
            l.len().cmp(&r.len()).then_with(|| l.cmp(r))
        } else {
            left.encode_utf16().cmp(right.encode_utf16())
        };
        if !order.is_eq() {
            return order;
        }
        x = &x[left.len()..];
        y = &y[right.len()..];
    }
    x.len()
        .cmp(&y.len())
        .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
}

/// A batch of root-relative moves and removals. Each path is interpreted
/// in the original namespace. Match the first ancestor once, so simultaneous
/// moves (including swaps) never apply a second mapping to the destination.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes(Vec<(PathBuf, Option<PathBuf>)>);

impl Changes {
    pub fn record_move(&mut self, from: PathBuf, to: PathBuf) {
        self.0.push((from, Some(to)));
    }

    pub fn record_removal(&mut self, path: PathBuf) {
        self.0.push((path, None));
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The original selection order, omitting removed items.
    pub fn destinations(&self) -> impl Iterator<Item = &Path> {
        self.0.iter().filter_map(|(_, path)| path.as_deref())
    }

    /// None means the path or its ancestor was removed.
    pub fn path<'a>(&self, path: &'a Path) -> Option<Cow<'a, Path>> {
        for (from, to) in &self.0 {
            if let Ok(tail) = path.strip_prefix(from) {
                let to = to.as_ref()?;
                return Some(Cow::Owned(if tail.as_os_str().is_empty() {
                    to.clone()
                } else {
                    to.join(tail)
                }));
            }
        }
        Some(Cow::Borrowed(path))
    }

    pub fn map(&self, path: &Arc<Path>) -> Option<Arc<Path>> {
        self.path(path).map(|p| match p {
            Cow::Borrowed(_) => path.clone(),
            Cow::Owned(p) => p.into(),
        })
    }
}
