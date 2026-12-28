//! Publish a complete sibling before the host may remove any source bytes.
//! Both directions are ordinary, explicitly note-relative Markdown links.
#[cfg(test)]
mod tests;
use super::{Folder, Kind, NewKind, invalid};
use crate::standalone::{knap, media::TEXT_LIMIT};
use obim_native_editor::{Edit, Session, Snapshot};
use obim_workspace::{attachments::StagedAttachments, links};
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

impl Folder {
    fn sibling_link<'a>(&self, path: &'a Path) -> io::Result<links::SiblingLink<'a>> {
        links::SiblingLink::new(path, |candidate| self.file_inode(candidate).is_some())
    }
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
        let passage = links::Passage::new(
            &source,
            self.selection.clone(),
            &folder.sibling_link(&self.source)?,
        )?;
        self.check_attachments(folder, parent, passage.selected())?;
        let proposed = parent.join(name);
        let first = passage.replacement(&folder.sibling_link(&proposed)?)?;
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
            passage.text().to_owned(),
            &reserved,
        )?;
        let edit = (|| {
            let (new, _) = folder
                .read_bounded_note(&path, Some(inode), passage.text().len() as u64)
                .ok()?;
            if new.parent_id != Some(self.parent) || new.saved != passage.text() {
                return None;
            }
            self.original(folder).ok()?;
            // A numbered destination can itself shadow the origin spelling.
            folder.sibling_link(&self.source).ok()?;
            let actual = folder.sibling_link(&path).ok()?;
            if proposed == path {
                Some(first)
            } else {
                passage.replacement(&actual).ok()
            }
        })();
        let (text, body) = passage.into_parts();
        Ok(Published {
            path,
            inode,
            text,
            body,
            edit,
        })
    }
}
