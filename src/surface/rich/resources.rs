//! Bounded note-local and workspace resource lookup. A picker result is a
//! source string, never authority to read a file. Revalidate on use.
mod workspace;
use super::*;
use crate::markdown::ResourceTarget;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use unicode_normalization::UnicodeNormalization;

pub(super) fn key(value: &str) -> String {
    value.nfc().collect::<String>().to_lowercase()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileKind {
    Note,
    Text,
    Image,
    Pdf,
}

impl FileKind {
    pub(super) fn of(path: &str) -> Option<Self> {
        use crate::file_type::FileType;
        match FileType::of(Path::new(path)) {
            FileType::Markdown => Some(Self::Note),
            FileType::Text | FileType::Json | FileType::Canvas => Some(Self::Text),
            FileType::Pdf => Some(Self::Pdf),
            FileType::Image => Some(Self::Image),
            FileType::External => {
                crate::file_type::is_image_attachment(Path::new(path)).then_some(Self::Image)
            }
        }
    }
}

// Decode Markdown URIs once per segment. Wiki paths are already literal.
// Treat an encoded slash, parent component or device prefix as invalid.
pub(super) fn relative(raw: &str, wiki: bool) -> Option<String> {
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

pub(super) fn checked_file(base: &Path, path: &str) -> Option<PathBuf> {
    let relative = relative(path, true)?;
    let file = base.join(relative).canonicalize().ok()?;
    (file.starts_with(base) && file.is_file()).then_some(file)
}

#[derive(Default, Debug)]
pub(super) struct Directory {
    pub ready: bool,
    pub scope: Option<folder::Scope>,
    entries: BTreeSet<String>,
    names: BTreeMap<String, Vec<String>>,
    stems: BTreeMap<String, Vec<String>>,
    folders: BTreeSet<String>,
    section_query: Option<String>,
    notes: Vec<NoteSections>,
    matches: Option<workspace::Query>,
    pub(super) loading_workspace: bool,
    files: Vec<Suggestion>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status<'a> {
    Found(&'a str),
    Ambiguous(usize),
    Missing,
    Unknown,
}

impl Directory {
    pub(super) fn clear_workspace(&mut self) {
        self.matches = None;
        self.loading_workspace = false;
        self.files.clear();
        self.notes.clear();
        self.section_query = None;
    }

    fn add(&mut self, path: String) {
        let Some(kind) = FileKind::of(&path) else {
            return;
        };
        if !self.entries.insert(path.clone()) {
            return;
        }
        let key_path = key(&path);
        if kind == FileKind::Note
            && let Some((stem, _)) = key_path.rsplit_once('.')
        {
            self.stems
                .entry(stem.to_owned())
                .or_default()
                .push(path.clone());
        }
        self.names.entry(key_path).or_default().push(path);
    }

    fn load(base: &Path, folder: Option<&str>) -> Self {
        let mut dir = Self {
            ready: true,
            ..Self::default()
        };
        for folder in ["", "attachments"].into_iter().chain(folder) {
            if dir.folders.contains(folder) {
                continue;
            }
            let Some(path) = base
                .join(folder)
                .canonicalize()
                .ok()
                .filter(|p| p.starts_with(base))
            else {
                continue;
            };
            let Ok(entries) = std::fs::read_dir(path) else {
                continue;
            };
            let mut complete = true;
            for (i, item) in entries.enumerate() {
                if i >= 1024 {
                    complete = false;
                    break;
                }
                let Ok(item) = item else {
                    continue;
                };
                if !item.file_type().is_ok_and(|t| t.is_file()) {
                    continue;
                }
                let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if name.starts_with('.')
                    || name.contains(['\\', ':'])
                    || name.contains(char::is_control)
                {
                    continue;
                }
                dir.add(if folder.is_empty() {
                    name
                } else {
                    format!("{folder}/{name}")
                });
            }
            if complete {
                dir.folders.insert(folder.to_owned());
            }
        }
        dir
    }

    pub(super) fn lookup<'a>(&'a self, path: &str, wiki: bool) -> Status<'a> {
        if !wiki && let Some(full) = self.entries.get(path) {
            return Status::Found(full);
        }
        let names = if wiki {
            self.stems.get(&key(note_stem(path)))
        } else {
            self.names.get(&key(path))
        };
        if let Some(matches) = names {
            return match matches.as_slice() {
                [name] => Status::Found(name),
                _ => Status::Ambiguous(matches.len()),
            };
        }
        let parent = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        if self.folders.contains(parent) {
            Status::Missing
        } else {
            Status::Unknown
        }
    }
}

pub(super) struct Local<'a> {
    pub path: String,
    pub wiki_note: bool,
    pub fragment: Option<&'a str>,
    pub pdf: Option<crate::markdown::PdfReference>,
}

impl Directory {
    /// Prefer the spelling on disk. A percent sign may be part of a name.
    /// Always validate the decoded alternative before consulting the index.
    fn known(&self, raw: &str, wiki_note: bool, attachment: bool) -> Option<String> {
        let decoded = relative(raw, false)?;
        let literal = relative(raw, true)?;
        for path in [&literal, &decoded] {
            match self.lookup(path, wiki_note) {
                Status::Found(name) => return Some(name.to_owned()),
                Status::Ambiguous(_) => return Some(path.clone()),
                _ => {}
            }
            if attachment
                && !path.contains('/')
                && let Status::Found(name) = self.lookup(&format!("attachments/{path}"), false)
            {
                return Some(name.to_owned());
            }
            if decoded == literal {
                break;
            }
        }
        None
    }

    pub(super) fn image_name(&self, raw: &str, wiki: bool) -> Option<String> {
        if let Some(scope) = &self.scope {
            let name = if wiki {
                raw
            } else {
                raw.split(['?', '#']).next()?
            };
            match scope.lookup(name, wiki, true) {
                FolderMatch::Found(path) if FileKind::of(path) == Some(FileKind::Image) => {
                    // This is a private cache key. Slash-prefixed keys can only
                    // be opened through the host's checked file handle.
                    return Some(format!("/{path}"));
                }
                FolderMatch::Ambiguous(_) => return None,
                _ => (),
            }
        }
        if let Some(name) = self.known(raw, false, wiki) {
            return Some(name);
        }
        let name = if wiki {
            raw
        } else {
            raw.split(['?', '#']).next()?
        };
        self.known(name, false, wiki)
            .or_else(|| relative(name, false))
    }

    pub(super) fn local<'a>(&self, target: &'a str, wiki: bool) -> Option<Local<'a>> {
        use crate::markdown::PdfReference;
        if target.contains(':') || target.starts_with('#') {
            return None;
        }
        let (raw, mut fragment) = target
            .split_once('#')
            .map_or((target, None), |(p, f)| (p, Some(f)));
        if let Some(scope) = &self.scope {
            let reference = PdfReference::is_reference(target);
            let pdf_target = reference
                || (!wiki
                    && FileKind::of(
                        &percent_encoding::percent_decode_str(raw).decode_utf8_lossy(),
                    ) == Some(FileKind::Pdf));
            match scope.lookup(raw, wiki && !reference, false) {
                FolderMatch::Found(path) => {
                    let pdf = if reference {
                        if FileKind::of(path) != Some(FileKind::Pdf) {
                            return None;
                        }
                        let mut pdf = PdfReference::parse_workspace(target)?;
                        pdf.path = path.into();
                        Some(pdf)
                    } else {
                        None
                    };
                    return Some(Local {
                        path: format!("/{path}"),
                        wiki_note: false,
                        fragment,
                        pdf,
                    });
                }
                FolderMatch::Ambiguous(_) => return None,
                // Workspace PDFs use root-relative URIs unless explicitly
                // qualified. Never fall back to a different sibling PDF.
                FolderMatch::Missing if pdf_target => return None,
                FolderMatch::Missing => (),
            }
        }
        if PdfReference::is_reference(target) {
            let pdf = PdfReference::parse(target)?;
            return Some(Local {
                path: pdf.path.clone(),
                wiki_note: false,
                fragment,
                pdf: Some(pdf),
            });
        }
        // A literal hash in a Markdown filename wins over a fragment.
        let path = if !wiki
            && fragment.is_some()
            && let Some(name) = self.known(target, false, false)
        {
            fragment = None;
            name
        } else {
            self.known(raw, wiki, false)
                .or_else(|| relative(raw, false))?
        };
        Some(Local {
            path,
            wiki_note: wiki,
            fragment,
            pdf: None,
        })
    }
}

/// One async read per edited path. Typing more of the fragment filters
/// the same set of headings. A new path, Save As or Ctrl-Space replaces it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Scan {
    folder: Option<String>,
    note: Option<String>,
    workspace: Option<workspace::Query>,
}

impl Scan {
    pub fn for_target(target: &ResourceTarget<'_>, scoped: bool) -> Self {
        let (raw, fragment) = target
            .destination
            .split_once('#')
            .map_or((target.destination, false), |(path, _)| (path, true));
        let path = relative(raw, false);
        let folder = raw
            .rsplit_once('/')
            .and_then(|(dir, _)| relative(dir, target.wiki));
        Self {
            folder,
            note: path.filter(|_| fragment && !target.image),
            workspace: scoped
                .then(|| workspace::Query::from_target(target))
                .flatten(),
        }
    }
}

#[derive(Debug)]
struct NoteSections {
    // Keep the accepted spelling separate from the path shown in results.
    // A qualified wiki destination may start with "./" to avoid ambiguity.
    name: String,
    display_path: Option<String>,
    // None marks the open buffer. Resolve it at suggestion time so edits
    // are reflected even if the same note is also present on disk.
    sections: Option<Vec<PickerSection>>,
}

#[derive(Debug)]
struct PickerSection {
    section: crate::markdown::Section,
    level: u8,
    line: usize,
}

fn picker_sections(doc: &Markdown) -> Vec<PickerSection> {
    // sections() builds its canonical slugs from this same outline, in order.
    doc.sections()
        .into_iter()
        .zip(doc.outline())
        .map(|(section, heading)| PickerSection {
            section,
            level: heading.level,
            line: heading.lines.start + 1,
        })
        .collect()
}

/// Whether the file name can unambiguously be used as a section link target.
pub fn allowed_sections(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !name.is_empty()
        && name == name.trim()
        && !name.ends_with('.')
        && !name.contains([
            '#', '%', '[', ']', '^', '|', '<', '>', '"', ':', '?', '*', '\\',
        ])
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

impl Directory {
    fn read_sections(&mut self, base: &Path, query: String, current: Option<&str>) {
        use std::io::Read;
        self.section_query = Some(query.clone());
        let search = key(&query);
        if search.is_empty() || !allowed_sections(&query) {
            return;
        }
        let mut candidates = Vec::new();
        let mut exact = false;
        for path in self.entries.iter().map(String::as_str).chain(current) {
            if FileKind::of(path) != Some(FileKind::Note) || !allowed_sections(path) {
                continue;
            }
            let name = key(path);
            let stem = name.rsplit_once('.').unwrap().0;
            if name == search || stem == search {
                if !exact {
                    candidates.clear();
                    exact = true;
                }
                candidates.push(path);
            } else if !exact && name.contains(&search) {
                candidates.push(path);
            }
        }
        candidates.sort_unstable_by_key(|&path| (Some(path) != current, path.len(), path));
        candidates.dedup();
        // Never walk a workspace or load an entire directory into memory.
        // These are direct local files from the same directory index.
        let mut remaining = 2 * 1024 * 1024;
        for name in candidates.into_iter().take(8) {
            let sections = if Some(name) == current {
                None
            } else {
                let Some(path) = checked_file(base, name) else {
                    continue;
                };
                if crate::file_type::FileType::of(&path) != crate::file_type::FileType::Markdown {
                    continue;
                }
                let Ok(file) = std::fs::File::open(path) else {
                    continue;
                };
                let limit = remaining.min(512 * 1024);
                if limit == 0 {
                    break;
                }
                let mut text = String::new();
                let result = file.take((limit + 1) as u64).read_to_string(&mut text);
                remaining -= text.len().min(remaining);
                if result.is_err() || text.len() > limit || text.contains('\0') {
                    continue;
                }
                let session = Session::new("headings".into(), text.trim_start_matches('\u{feff}'));
                Some(picker_sections(&Markdown::parse(&session.snapshot())))
            };
            self.notes.push(NoteSections {
                name: name.into(),
                display_path: None,
                sections,
            });
        }
    }
}

fn note_stem(path: &str) -> &str {
    if FileKind::of(path) == Some(FileKind::Note) {
        path.rsplit_once('.').unwrap().0
    } else {
        path
    }
}

/// For explicit activation, resolve relative paths which have not been
/// indexed too. Never guess when the two note extensions both match.
pub(super) fn locate(
    base: &Path,
    directory: &Directory,
    path: &str,
    wiki: bool,
) -> Option<PathBuf> {
    let named = match directory.lookup(path, wiki) {
        Status::Ambiguous(_) => return None,
        Status::Found(name) => Some(name),
        _ => None,
    };
    if !wiki {
        FileKind::of(path)?;
        return checked_file(base, named.unwrap_or(path));
    }
    let path = note_stem(path);
    let mut candidates = BTreeSet::new();
    for name in [format!("{path}.md"), format!("{path}.markdown")]
        .iter()
        .map(String::as_str)
        .chain(named)
    {
        if let Some(file) = checked_file(base, name)
            && FileKind::of(file.to_str()?) == Some(FileKind::Note)
        {
            candidates.insert(file);
        }
    }
    (candidates.len() == 1).then(|| candidates.pop_first().unwrap())
}

#[derive(Clone, Debug)]
pub(super) struct Suggestion {
    pub label: String,
    pub value: String,
    pub kind: SuggestionKind,
}

#[derive(Clone, Debug)]
pub(super) enum SuggestionKind {
    File(FileKind),
    Section {
        note: Arc<str>,
        level: u8,
        line: usize,
    },
}

fn for_markdown(path: &str) -> String {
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
pub(super) fn file_link(label: &str, path: &str, image: bool) -> String {
    file_link_to_section(label, path, image, None).0
}

pub(super) fn file_link_to_section(
    label: &str,
    path: &str,
    image: bool,
    section: Option<&crate::markdown::Section>,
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
    link.push_str(&crate::markdown::serialize_destination(&target, false));
    link.push(')');
    (link, shadow)
}

pub(super) fn suggestions(
    doc: &Markdown,
    target: &ResourceTarget<'_>,
    assets: &objects::Assets,
) -> Vec<Suggestion> {
    let query = target.destination;
    let scoped = assets.directory.scope.is_some();
    if query.len() > 4096
        || query.contains(':')
        || query.starts_with("//")
        || (!scoped && query.starts_with('/'))
    {
        return Vec::new();
    }
    let ready = scoped
        && !assets.directory.loading_workspace
        && assets.directory.matches.is_some()
        && assets.directory.matches == workspace::Query::from_target(target);
    let mut results = Vec::new();
    let mut offer = |label: String, value: String, kind, search: &str, needle: &str| {
        let text = key(search);
        let Some(at) = text.find(needle) else {
            return;
        };
        let score = if text == needle {
            0
        } else if at == 0 || text[..at].ends_with('/') {
            1
        } else {
            2
        };
        results.push((
            score,
            label.len(),
            label.clone(),
            Suggestion { label, value, kind },
        ));
    };
    let current_note = || {
        assets
            .directory
            .scope
            .as_ref()
            .and_then(|scope| scope.source.to_str())
            .or(assets.note_name.as_deref())
            .unwrap_or("Current note")
    };
    if let Some((raw, fragment)) = query.split_once('#') {
        if target.image {
            return Vec::new();
        }
        let needle = key(&percent_encoding::percent_decode_str(fragment).decode_utf8_lossy());
        let mut section_matches = |path: &str, label: &str, sections: &[PickerSection]| {
            let note = Arc::<str>::from(label);
            let prefix = if target.wiki {
                path.to_owned()
            } else {
                for_markdown(path)
            };
            for entry in sections {
                let section = &entry.section;
                let value = format!("{prefix}{}", section.fragment());
                let title = if section.title.is_empty() {
                    &section.slug
                } else {
                    &section.title
                };
                offer(
                    title.to_owned(),
                    value,
                    SuggestionKind::Section {
                        note: note.clone(),
                        level: entry.level,
                        line: entry.line,
                    },
                    &format!("{title} {}", section.slug),
                    &needle,
                );
            }
        };
        if raw.is_empty() {
            if assets.note_name.as_deref().is_none_or(allowed_sections) {
                section_matches("", current_note(), &picker_sections(doc));
            }
        } else if ready
            || (!assets.directory.loading_workspace
                && assets.directory.matches.is_none()
                && relative(raw, false)
                    .as_ref()
                    .is_some_and(|path| assets.directory.section_query.as_ref() == Some(path)))
        {
            for note in &assets.directory.notes {
                if !ready
                    && target.wiki
                    && note.name.rsplit_once('.').is_some_and(|(stem, _)| {
                        matches!(assets.directory.lookup(stem, true), Status::Ambiguous(_))
                    })
                {
                    continue;
                }
                let current;
                let list = if let Some(sections) = &note.sections {
                    sections
                } else {
                    current = picker_sections(doc);
                    &current
                };
                section_matches(
                    &note.name,
                    note.display_path.as_deref().unwrap_or(&note.name),
                    list,
                );
            }
        }
    } else {
        let raw = query.strip_prefix('/').unwrap_or(query);
        let needle = if raw.is_empty() {
            String::new()
        } else if let Some(path) = assets
            .directory
            .known(
                raw,
                target.wiki && !target.image,
                target.wiki && target.image,
            )
            .or_else(|| relative(raw, target.wiki))
        {
            key(&path)
        } else {
            return vec![];
        };
        // The workspace picker owns the whole result set. A still-loading
        // query must never accept an ambiguous basename from the local cache.
        let local = !assets.directory.loading_workspace && !ready;
        let files = local
            .then_some(&assets.directory.entries)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .chain(assets.staged.paths())
            .collect::<BTreeSet<_>>();
        for path in files {
            let Some(kind) = FileKind::of(path) else {
                continue;
            };
            if target.image && kind != FileKind::Image
                || target.image && target.wiki && !Markdown::supports_wiki_image(path)
                || !target.image && target.wiki && kind != FileKind::Note
                || target.wiki && (path.contains("]]") || path.contains('#'))
            {
                continue;
            }
            if target.wiki && !target.image && kind == FileKind::Note {
                let (stem, _) = path.rsplit_once('.').unwrap();
                if matches!(assets.directory.lookup(stem, true), Status::Ambiguous(_)) {
                    continue;
                }
            }
            let value = if target.wiki {
                path.to_owned()
            } else {
                for_markdown(path)
            };
            offer(
                path.to_owned(),
                value,
                SuggestionKind::File(kind),
                path,
                &needle,
            );
        }
        if query.is_empty()
            && !target.image
            && assets.note_name.as_deref().is_none_or(allowed_sections)
        {
            let note = Arc::<str>::from(current_note());
            for entry in picker_sections(doc).into_iter().take(12) {
                let section = entry.section;
                offer(
                    format!("# {}", section.title),
                    section.fragment(),
                    SuggestionKind::Section {
                        note: note.clone(),
                        level: entry.level,
                        line: entry.line,
                    },
                    "",
                    "",
                );
            }
        }
    }
    // Heading suggestions follow document order, including duplicates.
    let sections = !target.image && query.contains('#');
    if !sections {
        results.sort_by(|a, b| (&a.0, &a.1, &a.2).cmp(&(&b.0, &b.1, &b.2)));
    }
    let mut ranked = if ready {
        assets.directory.files.clone()
    } else {
        Vec::new()
    };
    ranked.extend(results.into_iter().map(|(_, _, _, s)| s));
    ranked.truncate(if sections { 100 } else { 32 });
    ranked
}

impl PlainTextEditor {
    // Dropping the previous Task cancels delivery on Save As, replacement or
    // disposal. The original picker is refreshed only if it is still active.
    pub(super) fn refresh_resources(&mut self, scan: Scan, cx: &mut Context<Self>) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        state.resource_scan = None;
        let Some(base) = state.cache.borrow().assets.base.clone() else {
            return;
        };
        let current = state.cache.borrow().assets.note_name.clone();
        let scope = state.cache.borrow().assets.directory.scope.clone();
        let drafts = match &scope {
            Some(scope) if scan.note.is_some() => workspace::live_notes(state, scope, cx),
            _ => BTreeMap::new(),
        };
        let request = scan.clone();
        state.cache.borrow_mut().assets.directory.loading_workspace =
            scope.is_some() && request.workspace.is_some();
        let task = cx.background_executor().spawn(async move {
            // Ranking against an admitted workspace must not re-read local
            // directories for each character. Only hosts without a catalog
            // need the note-local fallback.
            let mut directory = Directory::default();
            if let Some((query, scope)) = request.workspace.zip(scope)
                && query.read(&scope, drafts, &mut directory)
            {
                return (base, Some(scope), directory);
            }
            directory = Directory::load(&base, request.folder.as_deref());
            if let Some(note) = request.note {
                directory.read_sections(&base, note, current.as_deref());
            }
            (base, None, directory)
        });
        state.resource_scan = Some((
            scan,
            cx.spawn(async move |editor, cx| {
                let (base, scope, mut directory) = task.await;
                let _ = editor.update(cx, |editor, cx| {
                    let Some(state) = editor.markdown.as_mut() else {
                        return;
                    };
                    {
                        let mut cache = state.cache.borrow_mut();
                        if cache.assets.base.as_ref() != Some(&base) {
                            return;
                        }
                        let previous = &mut cache.assets.directory;
                        if let Some(scope) = scope {
                            if !previous.scope.as_ref().is_some_and(|active| {
                                active.source == scope.source
                                    && Arc::ptr_eq(&active.index, &scope.index)
                            }) {
                                return;
                            }
                            previous.loading_workspace = false;
                            previous.matches = directory.matches;
                            previous.files = directory.files;
                            previous.notes = directory.notes;
                            previous.section_query = directory.section_query;
                        } else {
                            directory.scope = previous.scope.take();
                            *previous = directory;
                        }
                    }
                    state.invalidate(&editor.list);
                    editor.update_suggestions(cx);
                    cx.notify();
                });
            }),
        ));
    }
}

impl objects::Assets {
    pub(super) fn link_status(&self, destination: &str, wiki: bool) -> Option<Status<'_>> {
        if destination.starts_with('#')
            || destination.contains(':')
            || (!wiki && super::links::web_link(destination).is_some())
        {
            return None;
        }
        if let Some(scope) = &self.directory.scope {
            let name = destination.split('#').next()?;
            let note = wiki && !crate::markdown::PdfReference::is_reference(destination);
            match scope.lookup(name, note, false) {
                FolderMatch::Found(path) if self.directory.local(destination, wiki).is_some() => {
                    return Some(Status::Found(path));
                }
                FolderMatch::Ambiguous(count) => return Some(Status::Ambiguous(count)),
                _ => (),
            }
        }
        let Some(link) = self.directory.local(destination, wiki) else {
            return Some(Status::Missing);
        };
        if self.staged.share(&link.path).is_some() {
            return None;
        }
        if !wiki
            && link.fragment.is_some()
            && link.pdf.is_none()
            && FileKind::of(&link.path) == Some(FileKind::Pdf)
        {
            return Some(Status::Missing);
        }
        Some(self.directory.lookup(&link.path, link.wiki_note))
    }
    pub(super) fn link_style(
        &self,
        destination: &str,
        wiki: bool,
    ) -> Option<crate::markdown::Style> {
        use crate::markdown::Style;
        match self.link_status(destination, wiki)? {
            Status::Missing => Some(Style::Unresolved),
            Status::Ambiguous(_) => Some(Style::Ambiguous),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Directory, FileKind, Markdown, Session, Status, SuggestionKind, locate, objects, relative,
        suggestions,
    };

    #[test]
    fn picker_distinguishes_duplicate_titles_by_heading_level_and_source_line() {
        let text = "# Session\n\n### Session\n\n[[#ses]]";
        let doc = Markdown::parse(&Session::new("picker".into(), text).snapshot());
        let target = doc
            .resource_at(crate::Selection::caret(text.find("]]").unwrap()))
            .unwrap();
        let rows = suggestions(&doc, &target, &objects::Assets::default());
        assert_eq!(rows.len(), 2);
        for (row, (level, line, fragment)) in
            rows.iter().zip([(1, 1, "#session"), (3, 3, "#session-1")])
        {
            let SuggestionKind::Section {
                note,
                level: depth,
                line: source,
            } = &row.kind
            else {
                panic!("expected a heading")
            };
            assert_eq!(note.as_ref(), "Current note");
            assert_eq!((*depth, *source), (level, line));
            assert_eq!(row.label, "Session");
            assert_eq!(row.value, fragment);
        }
    }

    #[test]
    fn picker_displays_the_image_filename_and_keeps_its_escaped_destination() {
        let text = "![Diagram](ma)";
        let doc = Markdown::parse(&Session::new("picker".into(), text).snapshot());
        let target = doc
            .resource_at(crate::Selection::caret(text.len() - 1))
            .unwrap();
        let mut assets = objects::Assets::default();
        assets.directory.entries.insert("Images/Map #1.png".into());
        let rows = suggestions(&doc, &target, &assets);
        assert_eq!(rows.len(), 1);
        assert!(matches!(
            rows[0].kind,
            SuggestionKind::File(FileKind::Image)
        ));
        assert_eq!(rows[0].label, "Images/Map #1.png");
        assert_eq!(rows[0].value, "Images/Map %231.png");
    }

    #[test]
    fn paths_are_literal_for_wiki_and_decoded_once_for_markdown() {
        assert_eq!(
            relative("map%20view.png", true).as_deref(),
            Some("map%20view.png")
        );
        assert_eq!(
            relative("map%20view.png", false).as_deref(),
            Some("map view.png")
        );
        assert_eq!(
            relative("map%2520view.png", false).as_deref(),
            Some("map%20view.png")
        );
        assert_eq!(
            relative("album/Photo%FF.png", false).as_deref(),
            Some("album/Photo%FF.png")
        );
        for path in [
            "../secret.md",
            "./../secret",
            "%2E%2e/secret",
            "%2e%2e/Photo%FF.png",
            "notes%2Fsecret",
            "%5Csecret",
            "%00secret",
            "//x",
            "/Users/a",
            "http://host",
            "file%3Afoo",
            "a%0Ab",
        ] {
            assert!(relative(path, false).is_none(), "{path}");
        }
    }

    #[test]
    fn literal_files_win_and_wiki_notes_cannot_steal_pdf_parameters() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("attachments")).unwrap();
        for path in [
            "100%.md",
            "100%25.md",
            "100%Bad.md",
            "Hash#name.md",
            "Manual.pdf",
            "Manual.pdf.md",
            "Only.pdf",
            "My note.md",
            "space file.png",
            "space%20file.png",
            "attachments/Chart 1.png",
        ] {
            std::fs::write(root.join(path), "# A").unwrap();
        }
        let directory = Directory::load(&root, None);
        for (text, wiki, expected, heading) in [
            ("100%25.md", false, "100%25.md", None),
            ("100%25", true, "100%25.md", None),
            ("100%Bad", true, "100%Bad.md", None),
            ("100%Bad.md", false, "100%Bad.md", None),
            ("Hash#name.md", false, "Hash#name.md", None),
            ("Hash%23name.md", false, "Hash#name.md", None),
            ("My%20note", true, "My note.md", None),
            ("My%20note.md#Title", false, "My note.md", Some("Title")),
            ("Manual.pdf#Title", true, "Manual.pdf.md", Some("Title")),
            ("Manual.pdf#page=1", true, "Manual.pdf", Some("page=1")),
            ("Manual.pdf", true, "Manual.pdf.md", None),
            ("Manual.pdf", false, "Manual.pdf", None),
        ] {
            let link = directory.local(text, wiki).unwrap();
            let path = locate(&root, &directory, &link.path, link.wiki_note).unwrap();
            assert_eq!(path, root.join(expected), "{text}");
            assert_eq!(link.fragment, heading);
        }
        assert!(locate(&root, &directory, "Only.pdf", true).is_none());
        for bad in [
            "Manual.pdf#%70age=wrong",
            "Manual.pdf#comment=bad",
            "Manual.pdf#color=red",
            "Manual.pdf#page=2&bad=x",
            "/Manual.pdf#page=1",
        ] {
            assert!(directory.local(bad, true).is_none(), "{bad}");
        }
        for wiki in [true, false] {
            assert_eq!(
                directory.image_name("space%20file.png", wiki).as_deref(),
                Some("space%20file.png")
            );
        }
        assert_eq!(
            directory.image_name("Chart%201.png", true).as_deref(),
            Some("attachments/Chart 1.png")
        );
        assert_ne!(
            directory.image_name("Chart%201.png", false).as_deref(),
            Some("attachments/Chart 1.png")
        );
        assert_eq!(super::for_markdown("space%20file.png"), "space%20file.png");
        assert_eq!(super::for_markdown("100%.png"), "100%.png");
        for name in [
            "File#1.md",
            "100%.md",
            "Folder/[1].md",
            "^1.md",
            "f|g.md",
            "a?.md",
            "con.md",
            "next:2.md",
        ] {
            assert!(!super::allowed_sections(name));
        }
    }
    #[test]
    fn bounded_folder_lookup_and_ambiguity() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        std::fs::create_dir(base.join("notes")).unwrap();
        for path in [
            "ABC.md",
            "ABC.markdown",
            "Notes.md",
            "notes/Only.md",
            "A.png",
            ".hidden.md",
            "run.command",
        ] {
            std::fs::write(base.join(path), "Sample").unwrap();
        }
        let dir = Directory::load(&base, None);
        assert_eq!(dir.lookup("Abc", true), Status::Ambiguous(2));
        assert_eq!(dir.lookup("Notes", false), Status::Missing);
        assert_eq!(dir.lookup("notes", true), Status::Found("Notes.md"));
        assert_eq!(dir.lookup("notes/Only", true), Status::Unknown);
        assert_eq!(dir.lookup(".hidden.md", true), Status::Missing);
        assert_eq!(dir.lookup("other.png", true), Status::Missing);
        assert!(locate(&base, &dir, "ABC", true).is_none());
        assert!(locate(&base, &dir, "run.command", false).is_none());
        assert!(locate(&base, &dir, "notes/Only", true).is_some());
        assert!(locate(&base, &dir, "Other/Notes", true).is_none());
        let dir = Directory::load(&base, Some("notes"));
        assert_eq!(
            dir.lookup("notes/Only", true),
            Status::Found("notes/Only.md")
        );
    }
}
