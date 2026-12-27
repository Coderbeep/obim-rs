//! Publish a complete sibling before the host may remove any source bytes.
//! Both directions are ordinary, explicitly note-relative Markdown links.
#[cfg(test)]
mod tests;
use super::{Folder, Kind, NewKind, invalid, links};
use crate::standalone::{knap, media::TEXT_LIMIT};
use obim_native_editor::{
    Edit, Session, Snapshot, frontmatter, markdown::Markdown, surface::StagedAttachments,
};
use ropey::Rope;
use std::{
    collections::HashSet,
    io::{self, Read},
    ops::Range,
    path::{Path, PathBuf},
};

pub(in crate::standalone) struct Extraction {
    pub source: PathBuf,
    pub parent: (u64, u64),
    pub selection: Range<usize>,
    pub snapshot: Snapshot,
    pub saved: Rope,
    pub staged: StagedAttachments,
    pub title: String,
    pub reserved: HashSet<String>,
}

pub(in crate::standalone) struct Published {
    pub path: PathBuf,
    pub inode: u64,
    pub text: String,
    pub body: usize,
    // If either copy changed at publication, preserve both. The user must
    // see which file was created rather than retrying an ambiguous write.
    pub edit: Option<Edit>,
}

struct Link {
    text: String,
    destination: String,
}

impl Link {
    fn new(folder: &Folder, path: &Path) -> io::Result<Self> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(invalid)?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?;
        let mut label = String::new();
        for ch in stem.chars() {
            if ch.is_control() {
                return Err(invalid());
            }
            if "\\[]*_~&<>|\u{60}".contains(ch) {
                label.push('\\');
            }
            label.push(ch);
        }
        let encoded = links::encode(name);
        if encoded != name && folder.file_inode(&path.with_file_name(&encoded)).is_some() {
            return Err(io::Error::other(
                "A literal percent-encoded filename would shadow the link. Choose a different name.",
            ));
        }
        let destination = format!("./{encoded}");
        Ok(Self {
            text: format!("[{label}]({destination})"),
            destination,
        })
    }

    fn rendered(&self, source: &str, at: usize) -> bool {
        let mut rendered = false;
        links::rendered_links(source, |link| {
            rendered = link.range == (at..at + self.text.len())
                && !link.wiki
                && link.destination == self.destination;
            !rendered && link.range.start < at
        });
        rendered
    }

    fn replacement(
        &self,
        source: &str,
        range: &Range<usize>,
        extracted: &str,
        transferred_at: usize,
    ) -> io::Result<Edit> {
        let mut linked = source.to_owned();
        linked.replace_range(range.clone(), &self.text);
        if !self.rendered(&linked, range.start) {
            return Err(io::Error::other(
                "Select a passage outside code, comments or another link.",
            ));
        }
        check_resources(source, range, &linked, extracted, transferred_at)?;
        Ok(Edit::new(range.clone(), self.text.clone()))
    }
}

// A rendered replacement alone is insufficient. CommonMark can silently
// discard an outer link, or separate a reference from its definition.
fn check_resources(
    source: &str,
    selection: &Range<usize>,
    linked: &str,
    extracted: &str,
    transferred_at: usize,
) -> io::Result<()> {
    fn side(selection: &Range<usize>, range: &Range<usize>) -> Option<bool> {
        if selection.start >= range.end || selection.end <= range.start {
            return Some(false);
        }
        (selection.start <= range.start && selection.end >= range.end).then_some(true)
    }
    let mut error = None;
    let mut anchors = std::collections::HashMap::new();
    let mut remaining = None;
    let mut transferred = None;
    let mut moves_heading = None;
    links::rendered_resources(source, true, |doc, link| {
        let Some(moved) = side(selection, &link.range) else {
            error = Some("Select the entire link or image, including its destination.");
            return false;
        };
        if let Some(definition) = &link.definition
            && side(selection, definition) != Some(moved)
        {
            error = Some("Keep each reference link or image with its definition.");
            return false;
        }
        if let Some(name) = link.destination.strip_prefix('#')
            && (moved
                || *moves_heading.get_or_insert_with(|| {
                    doc.headings
                        .iter()
                        .any(|h| h.syntax.end > selection.start && h.syntax.start < selection.end)
                }))
        {
            // Avoid repeatedly building an unbounded heading index on a
            // pathological document. A smaller selection stays lossless.
            if anchors.len() >= 64 && !anchors.contains_key(name) {
                error = Some("Select a smaller passage with fewer local links.");
                return false;
            }
            // Match the exact same heading in the final documents. Moving just
            // the label or renumbering duplicate slugs can break a link even
            // when its original label offset stays on the expected side.
            let (before, after, inside) = *anchors.entry(name.to_owned()).or_insert_with(|| {
                let before = doc.anchor(name);
                let lookup = |target: &mut Option<Markdown>, text: &str| {
                    target
                        .get_or_insert_with(|| {
                            Markdown::parse(&Session::new("after".into(), text).snapshot())
                        })
                        .anchor(name)
                };
                let after = before.and_then(|_| lookup(&mut remaining, linked));
                let inside = before.and_then(|_| lookup(&mut transferred, extracted));
                (before, after, inside)
            });
            let kept = match before {
                None => !moved,
                Some(at) if moved => {
                    !name.is_empty()
                        && selection.contains(&at)
                        && inside == Some(transferred_at + (at - selection.start))
                }
                Some(at) if at < selection.start || name.is_empty() => after == Some(at),
                Some(at) if at >= selection.end => {
                    after == Some(linked.len() - (source.len() - at))
                }
                Some(_) => false,
            };
            if !kept {
                error = Some("Keep local links and their complete headings together.");
                return false;
            }
        }
        true
    });
    error.map_or(Ok(()), |message| Err(io::Error::other(message)))
}

impl Extraction {
    fn original(&self, folder: &Folder) -> io::Result<()> {
        let (file, _) = folder.read_bounded_note(&self.source, None, TEXT_LIMIT)?;
        if file.parent_id != Some(self.parent) || self.saved != file.saved {
            return Err(io::Error::other(
                "The original note changed on disk. Review it before extracting.",
            ));
        }
        Ok(())
    }

    fn check_attachments(&self, folder: &Folder, parent: &Path, text: &str) -> io::Result<()> {
        let note = Session::new("selection".into(), text);
        for (path, data) in self.staged.referenced(&note.snapshot()) {
            let same = folder.regular(&parent.join(path)).is_ok_and(|file| {
                let mut bytes = vec![];
                file.take(data.len() as u64 + 1)
                    .read_to_end(&mut bytes)
                    .is_ok()
                    && bytes.as_slice() == &*data
            });
            if !same {
                return Err(io::Error::other(
                    "Save the note first so the selected attachments are available.",
                ));
            }
        }
        Ok(())
    }

    pub(in crate::standalone) fn publish(self, folder: &Folder) -> io::Result<Published> {
        let parent = self.source.parent().ok_or_else(invalid)?;
        let name = NewKind::Note.filename(&self.title)?;
        if knap::is_template(Path::new(&name)) || knap::is_template(&self.source) {
            return Err(io::Error::other(
                "Choose a Markdown note outside Knap templates.",
            ));
        }
        self.original(folder)?;
        let source = self.snapshot.text().to_string();
        let selected = source.get(self.selection.clone()).ok_or_else(invalid)?;
        if selected.trim().is_empty() {
            return Err(io::Error::other("Select some text to extract."));
        }
        let status = frontmatter::inspect(source.trim_start_matches('\u{feff}'));
        let bom = source.len() - source.trim_start_matches('\u{feff}').len();
        if self.selection.start < bom
            || (!matches!(status, frontmatter::Status::None)
                && status
                    .envelope()
                    .is_none_or(|e| self.selection.start < bom + e.range.end))
        {
            return Err(io::Error::other("Select text below the YAML header."));
        }
        self.check_attachments(folder, parent, selected)?;
        // Preserve the original boundaries around a paragraph or list.
        // The extracted note receives the entire selection byte for byte.
        let start = self.selection.start + selected.len() - selected.trim_start().len();
        let range = start..start + selected.trim().len();
        let from = Link::new(folder, &self.source)?;
        let eol = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let prefix = format!("From {}{eol}{eol}", from.text);
        let text = format!("{prefix}{selected}");
        if !from.rendered(&text, "From ".len()) {
            return Err(io::Error::other(
                "The original filename can’t be safely linked.",
            ));
        }
        let transferred_at = prefix.len() + (start - self.selection.start);
        let proposed = parent.join(name);
        let first =
            Link::new(folder, &proposed)?.replacement(&source, &range, &text, transferred_at)?;
        // A new sibling can also break short wiki links in other folders.
        // Match the resolver's stem rule, including other Markdown suffixes.
        let mut reserved = self.reserved.clone();
        let wanted = links::stem(&proposed);
        let suffix = proposed
            .extension()
            .ok_or_else(invalid)?
            .to_string_lossy()
            .to_lowercase();
        folder.walk(|item| {
            if item.kind == Kind::Note {
                let stem = links::stem(&item.path);
                if stem == wanted
                    || stem
                        .strip_prefix(&wanted)
                        .is_some_and(|s| s.starts_with(' '))
                {
                    reserved.insert(format!("{stem}.{suffix}"));
                }
            }
            true
        })?;
        let (path, inode) = folder.create_markdown_in(
            parent,
            Some(self.parent),
            &self.title,
            text.clone(),
            &reserved,
        )?;
        let edit = (|| {
            let (new, _) = folder
                .read_bounded_note(&path, Some(inode), text.len() as u64)
                .ok()?;
            if new.parent_id != Some(self.parent) || new.saved != text.as_str() {
                return None;
            }
            self.original(folder).ok()?;
            // A numbered destination can itself shadow the origin spelling.
            Link::new(folder, &self.source).ok()?;
            let actual = Link::new(folder, &path).ok()?;
            if proposed == path {
                Some(first)
            } else {
                actual
                    .replacement(&source, &range, &text, transferred_at)
                    .ok()
            }
        })();
        Ok(Published {
            path,
            inode,
            text,
            body: prefix.len(),
            edit,
        })
    }
}
