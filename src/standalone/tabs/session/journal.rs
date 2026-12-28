//! Device-local recovery. Each dirty note and each per-reader PDF comment
//! has an atomic, private file. The workspace JSON contains only its opaque ID.
//! Keep raw UTF-8 and imported bytes out of serde buffers and preferences.
use super::*;
use crate::standalone::{disk::Recovery, explorer::Store};
use obim_native_editor::Snapshot;
use obim_workspace::attachments::StagedAttachments;
use ropey::Rope;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::os::unix::fs::DirBuilderExt;

const MAX_HEADER: usize = 256 * 1024;
// Allow two 2 MiB order sequences and the task's project. Keep the existing
// header limit for every other field, including attachment names.
const MAX_TASK_LAYOUT: usize = 6 * 1024 * 1024;
const MAX_RECORD: u64 = 3 * LOAD_BUDGET + (MAX_HEADER + MAX_TASK_LAYOUT) as u64 + 36;
pub(super) const READ_BUDGET: u64 = 2 * MAX_RECORD;

#[derive(Serialize, Deserialize)]
struct Header {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task_layout: Option<serde_json::Value>,
    version: u32,
    id: String,
    workspace: String,
    path: Option<PathBuf>,
    parent: Option<(u64, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    draft_root: Option<(u64, u64)>,
    sample: bool,
    detached: Option<String>,
    base: usize,
    text: usize,
    files: Vec<(String, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pdf_comment: Option<pdf::CommentTarget>,
}

pub(super) struct Image {
    pub task_layout: Option<Arc<PendingLayout>>,
    pub file: Document,
    pub note: Snapshot,
    pub attachments: StagedAttachments,
    pub pdf_comment: Option<pdf::CommentTarget>,
}

fn invalid() -> io::Error {
    io::Error::other("Damaged or unsupported recovery file.")
}

fn directory(store: &Store, create: bool) -> io::Result<PathBuf> {
    let path = store.recovery_dir()?;
    let parent = path.parent().ok_or_else(invalid)?;
    if create {
        fs::create_dir_all(parent)?;
    }
    if !fs::symlink_metadata(parent)?.is_dir() {
        return Err(io::Error::other(
            "Recovery requires a local preferences folder.",
        ));
    }
    if create {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&path)?;
    }
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_dir() || meta.mode() & 0o077 != 0 {
        return Err(io::Error::other(
            "Recovery requires a private local folder.",
        ));
    }
    Ok(path)
}

fn name(id: Uuid) -> String {
    format!("{id}.draft")
}

pub(super) fn remove(store: &Store, id: Uuid) -> io::Result<()> {
    match directory(store, false).and_then(|path| fs::remove_file(path.join(name(id)))) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

impl Image {
    pub(super) fn unchanged(&self, previous: &Self) -> bool {
        self.task_layout == previous.task_layout
            && self.file.path == previous.file.path
            && self.file.parent_id == previous.file.parent_id
            && self.file.draft_root == previous.file.draft_root
            && self.note.text().is_instance(previous.note.text())
            && self.file.recovery == previous.file.recovery
            && self.pdf_comment == previous.pdf_comment
            && self.file.saved.is_instance(&previous.file.saved)
    }

    pub(super) fn save(&self, store: &Store, workspace: &str) -> io::Result<()> {
        let file = &self.file;
        let base = file.saved.len_bytes();
        let text = self.note.text().len_bytes();
        if base.max(text) as u64 > LOAD_BUDGET {
            return Err(io::Error::other(
                "Draft exceeds the 128 MiB text limit. Use Save As.",
            ));
        }
        let files = self.attachments.referenced(&self.note);
        let mut metadata = Header {
            task_layout: None,
            version: 1,
            id: file.id.to_string(),
            workspace: workspace.to_owned(),
            path: file.path.clone(),
            parent: file.parent_id,
            draft_root: file.draft_root,
            sample: file.sample,
            detached: match &file.recovery {
                Some(Recovery::Detached(label)) => Some(label.clone()),
                _ => None,
            },
            base,
            text,
            files: files
                .iter()
                .map(|(key, data)| (key.clone(), data.len()))
                .collect(),
            pdf_comment: self.pdf_comment.clone(),
        };
        let mut header = serde_json::to_vec(&metadata)?;
        if header.len() > MAX_HEADER
            && let Some(target) = &mut metadata.pdf_comment
        {
            // Keep the text copyable even if a large selection cannot fit.
            target.detach();
            header = serde_json::to_vec(&metadata)?;
        }
        if header.len() > MAX_HEADER {
            return Err(invalid());
        }
        // A bad or oversized optional layout must never prevent recovery
        // of the Markdown and its referenced attachments.
        if let Some(layout) = &self.task_layout
            && let Ok(value) = serde_json::to_value(layout)
        {
            metadata.task_layout = Some(value);
            let extended = serde_json::to_vec(&metadata)?;
            if extended.len() <= header.len() + MAX_TASK_LAYOUT {
                header = extended;
            }
        }
        let root = directory(store, true)?;
        let mut temp = tempfile::NamedTempFile::new_in(&root)?;
        {
            let mut out = io::BufWriter::new(temp.as_file_mut());
            let mut digest = Sha256::new();
            out.write_all(&(header.len() as u32).to_le_bytes())?;
            let mut write = |bytes: &[u8]| {
                digest.update(bytes);
                out.write_all(bytes)
            };
            write(&header)?;
            for chunk in file.saved.chunks().chain(self.note.text().chunks()) {
                write(chunk.as_bytes())?;
            }
            for (_, bytes) in files {
                write(&bytes)?
            }
            out.write_all(&digest.finalize())?;
            out.flush()?;
        }
        temp.as_file().sync_all()?;
        temp.persist(root.join(name(file.id)))
            .map_err(|e| e.error)?;
        Ok(())
    }
}

pub(super) struct Saved {
    task_layout: Option<(String, Arc<PendingLayout>)>,
    pub file: Document,
    pub session: Session,
    pub attachments: StagedAttachments,
    pub pdf_comment: Option<pdf::CommentTarget>,
}

impl Saved {
    pub(super) fn read(
        store: &Store,
        id: Uuid,
        workspace: Option<&str>,
        budget: &mut u64,
    ) -> io::Result<Self> {
        use rustix::fs::{Mode, OFlags, open};
        let path = directory(store, false)?.join(name(id));
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let file = fs::File::from(open(&path, flags, Mode::empty())?);
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.mode() & 0o077 != 0
            || meta.len() > MAX_RECORD
            || meta.len() > *budget
        {
            return Err(invalid());
        }
        let mut input = io::BufReader::new(file);
        let mut len = [0; 4];
        input.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as usize;
        if len > MAX_HEADER + MAX_TASK_LAYOUT {
            return Err(invalid());
        }
        let mut digest = Sha256::new();
        let mut read = |size| -> io::Result<Vec<u8>> {
            let mut bytes = vec![0; size];
            input.read_exact(&mut bytes)?;
            digest.update(&bytes);
            Ok(bytes)
        };
        let mut header: Header = serde_json::from_slice(&read(len)?)?;
        let task_layout = header.task_layout.take();
        if header.version != 1
            || (len > MAX_HEADER
                && (task_layout.is_none() || serde_json::to_vec(&header)?.len() > MAX_HEADER))
            || header.id != id.to_string()
            || header.text.max(header.base) as u64 > LOAD_BUDGET
            || header.files.len() > 512
            || (header.pdf_comment.is_some()
                && (task_layout.is_some()
                    || header.path.is_some()
                    || header.parent.is_some()
                    || !header.files.is_empty()))
        {
            return Err(invalid());
        }
        // Open tabs can move to a new folder. The original workspace
        // still has its old reference but no longer owns these bytes.
        if workspace.is_some_and(|key| key != header.workspace) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let assets = header
            .files
            .iter()
            .try_fold(0usize, |n, (_, count)| n.checked_add(*count))
            .ok_or_else(invalid)?;
        if assets as u64 > LOAD_BUDGET
            || (36 + len + header.base + header.text + assets) as u64 != meta.len()
        {
            return Err(invalid());
        }
        *budget -= meta.len();
        let decode = |bytes| String::from_utf8(bytes).map_err(|_| invalid());
        let saved = Rope::from_str(&decode(read(header.base)?)?);
        let session = Session::new("standalone".into(), &decode(read(header.text)?)?);
        let mut entries = Vec::new();
        for (path, len) in header.files {
            entries.push((path, Arc::from(read(len)?)));
        }
        let mut checksum = [0u8; 32];
        input.read_exact(&mut checksum)?;
        if digest.finalize()[..] != checksum {
            return Err(invalid());
        }
        let attachments = StagedAttachments::recover(entries)?;
        let recovery = Some(header.detached.map_or(Recovery::Draft, Recovery::Detached));
        Ok(Self {
            task_layout: task_layout
                .and_then(|value| serde_json::from_value::<PendingLayout>(value).ok())
                .filter(PendingLayout::valid)
                .map(|layout| (header.workspace, Arc::new(layout))),
            file: Document {
                id,
                path: header.path,
                pdf: None,
                preview: None,
                empty_day: None,
                parent_id: header.parent,
                draft_root: header.draft_root,
                saved,
                recovery,
                sample: header.sample,
                existed: false,
            },
            session,
            attachments,
            pdf_comment: header.pdf_comment,
        })
    }

    // Only attach a recovered document to an independently verified file.
    // The saved baseline remains the original one even after repeated restarts.
    pub(super) fn reconcile(
        mut self,
        disk: Option<(Document, Session)>,
        mut view: Position,
    ) -> Reopened {
        if self.pdf_comment.is_some() {
            view.mode = Mode::Plain;
            view.pdf = None;
        }
        if let Some((mut file, session)) = disk.filter(|(file, _)| {
            file.path == self.file.path && file.parent_id == self.file.parent_id
        }) {
            self.file.existed = true;
            let local = self.session.snapshot();
            if file.saved == *local.text() {
                if !file.pending_attachments(&self.attachments, &local) {
                    // A successful explicit Save can precede a crash during cleanup.
                    file.id = self.file.id;
                    return Reopened::clean(file, session, view);
                }
                self.file.saved = local.text().clone();
                self.file.recovery = Some(Recovery::Attachments);
            } else if file.saved != self.file.saved {
                self.file.recovery = Some(Recovery::Conflict);
            }
        } else if self.file.path.is_some() {
            self.detach();
        }
        Reopened {
            task_layout: self.task_layout.filter(|(_, layout)| {
                self.file.recovery == Some(Recovery::Draft)
                    && layout.matches(&self.session.snapshot().text().to_string())
            }),
            history: History::default(),
            file: self.file,
            session: self.session,
            attachments: self.attachments,
            view,
            pdf_comment: None,
        }
    }

    pub(super) fn detach(&mut self) {
        self.file.recovery = Some(Recovery::Detached(self.file.name()));
        self.file.path = None;
        self.file.parent_id = None;
        self.file.existed = false;
    }
}

pub(super) fn list(store: &Store) -> io::Result<Vec<Uuid>> {
    let directory = match directory(store, false) {
        Ok(dir) => dir,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut ids = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_suffix(".draft"))
            .and_then(|s| s.parse().ok())
        {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    Ok(ids)
}
