//! Markdown tools and the checked read/save boundary shared by task tools.
//! Reads take a live draft only while its saved baseline still matches disk.
mod input;
pub(super) use input::{parse, tools};

use super::{AppView, Failure, Folder, Result, TaskIndex, digest, note};
use crate::standalone::disk::{Document, Recovery, Stamp, Version};
use gpui::{App, Context, EntityId, Window};
use note::Key;
use obim_native_editor::Session;
use serde_json::{Value, json};
use std::{io, path::Path, sync::Arc};

const MISSING: Failure = Failure::Message(
    "Note unavailable. Check the workspace-relative Markdown path and the 2 MiB limit.",
);
const UNSAFE: Failure = Failure::Message(
    "Finish editing and resolve any pending attachments or conflicts before saving the note.",
);
const TASK: Failure = Failure::Message("Use create_task or update_task to write a task.");

pub(super) enum NoteCommand {
    Get {
        path: Key,
        offset: usize,
        limit: usize,
    },
    Create {
        path: Key,
        content: String,
    },
    Update {
        path: Key,
        version: String,
        edit: Edit,
    },
}

impl NoteCommand {
    pub(super) fn path(&self) -> Option<&Path> {
        match self {
            Self::Get { path, .. } | Self::Update { path, .. } => Some(path),
            Self::Create { .. } => None,
        }
    }
}

pub(super) enum Edit {
    Replace(String),
    Append(String),
    Exact(Vec<(String, String)>),
}

impl Edit {
    fn apply(self, source: &str) -> Result<String> {
        match self {
            Self::Replace(next) => Ok(next),
            Self::Append(text) => Ok(format!("{source}{text}")),
            Self::Exact(edits) => {
                // All positions refer to the same revision. An earlier
                // replacement must never become another edit's target.
                let mut spans = Vec::with_capacity(edits.len());
                for (old, new) in edits {
                    let Some(start) = source.find(&old) else {
                        return Err(Failure::Message(
                            "oldText was not found. Read the note again.",
                        ));
                    };
                    // Searching from both ends catches overlapping duplicates.
                    if source.rfind(&old) != Some(start) {
                        return Err(Failure::Message(
                            "oldText occurs more than once. Include more context.",
                        ));
                    }
                    spans.push((start, start + old.len(), new));
                }
                spans.sort_unstable_by_key(|s| s.0);
                let mut cursor = 0;
                let mut next = String::with_capacity(source.len());
                for (start, end, new) in spans {
                    if start < cursor {
                        return Err(Failure::Message(
                            "Edits overlap. Combine them into one replacement.",
                        ));
                    }
                    next.push_str(&source[cursor..start]);
                    next.push_str(&new);
                    cursor = end;
                }
                next.push_str(&source[cursor..]);
                Ok(next)
            }
        }
    }
}

fn managed(path: &Path, source: &str) -> bool {
    !crate::standalone::knap::is_template(path) && note::status(source).is_some()
}

fn ordinary(path: &Path, source: &str) -> Result<()> {
    if source.len() > note::MAX_BYTES {
        return Err(Failure::Message(
            "Keep the complete note within 2 MiB of UTF-8.",
        ));
    }
    if managed(path, source) {
        return Err(TASK);
    }
    Ok(())
}

fn page(path: &Key, source: &str, dirty: bool, offset: usize, limit: usize) -> Result<Value> {
    let total = source.chars().count();
    if offset > total {
        return Err(Failure::Message("Offset is past the end of the note."));
    }
    let end = (offset + limit).min(total);
    Ok(json!({"note":{
        "path":path,"version":digest(source.as_bytes()),"hasUnsavedEdits":dirty,
        "isTask":managed(path, source),"totalChars":total,
        "content":source.chars().skip(offset).take(limit).collect::<String>(),
        "offset":offset,"nextOffset":(end < total).then_some(end)
    }}))
}

pub(super) fn read_version(folder: &Folder, path: &Key) -> Result<(Document, Version)> {
    let metadata = folder
        .regular(path)
        .and_then(|file| file.metadata())
        .map_err(|_| MISSING)?;
    let stamp = Stamp::of(&metadata);
    let (doc, input) = folder
        .read_bounded_note(path, Some(stamp.inode()), note::MAX_BYTES as u64)
        .map_err(|_| MISSING)?;
    if Stamp::current(&folder.path.join(path)) != Some(stamp) {
        return Err(Failure::Stale);
    }
    let text = input.snapshot().text().to_string();
    Ok((doc, Version { stamp, text }))
}

pub(super) struct CurrentNote {
    file: Document,
    pub disk: Version,
    editor: Option<EntityId>,
    pub dirty: bool,
    pub source: String,
}

fn write_error(error: io::Error) -> Failure {
    if error.kind() == io::ErrorKind::AlreadyExists {
        Failure::Stale
    } else {
        Failure::Message("Couldn’t save the note. Review it in Obim and check file permissions.")
    }
}

impl AppView {
    pub(super) fn read_agent_note(
        &self,
        folder: &Folder,
        path: &Key,
        cx: &App,
    ) -> Result<CurrentNote> {
        let (file, disk) = read_version(folder, path)?;
        let editor = self.open_note_id(path);
        let dirty = editor.is_some_and(|id| self.tab_changed(id, cx));
        let source = if let Some(id) = editor.filter(|_| dirty) {
            let open = self.tab_file(id);
            if open.path != file.path
                || open.saved != disk.text.as_str()
                || !matches!(open.recovery, None | Some(Recovery::Draft))
            {
                return Err(Failure::Stale);
            }
            let input = &self.tab_editor(id).read(cx).input;
            if input.session.snapshot().len_bytes() > note::MAX_BYTES {
                return Err(MISSING);
            }
            input.text()
        } else {
            disk.text.clone()
        };
        Ok(CurrentNote {
            file,
            disk,
            editor,
            dirty,
            source,
        })
    }

    pub(super) fn save_agent_note(
        &mut self,
        folder: &Folder,
        path: &Key,
        mut current: CurrentNote,
        next: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if let Some(id) = current.editor {
            let file = self.tab_file(id);
            if file.path != current.file.path || file.saved != current.disk.text.as_str() {
                return Err(Failure::Stale);
            }
            if !matches!(file.recovery, None | Some(Recovery::Draft))
                || self.doc_views(id).any(|view| {
                    let editor = self.tab_editor(view).read(cx);
                    let input = &editor.input;
                    input.marked().is_some()
                        || input.held()
                        || input.session.is_read_only()
                        || file.pending_attachments(
                            &editor.staged_attachments(),
                            &input.session.snapshot(),
                        )
                })
            {
                return Err(UNSAFE);
            }
            self.change_open_note(id, &current.source, next, Some(&current.disk), cx)
                .map_err(write_error)?;
            self.publish_file(id, w, cx);
            self.finish_task_save(id, Some(path.clone()), false, w, cx);
            self.flush_workspace(&self.workspace_focus(), cx);
        } else if next != current.source {
            let snapshot = Session::new("note".into(), next).snapshot();
            current
                .file
                .save_reviewed(&snapshot, &current.disk, |_| folder.check())
                .map_err(write_error)?;
        }
        Ok(())
    }

    pub(super) fn agent_note(
        &mut self,
        command: NoteCommand,
        folder: &Arc<Folder>,
        index: &TaskIndex,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value> {
        if command
            .path()
            .is_some_and(|path| !index.contains_note(path))
        {
            return Err(MISSING);
        }
        let (path, saved) =
            match command {
                NoteCommand::Get {
                    path,
                    offset,
                    limit,
                } => {
                    let current = self.read_agent_note(folder, &path, cx)?;
                    return page(&path, &current.source, current.dirty, offset, limit);
                }
                NoteCommand::Create { path, content } => {
                    ordinary(&path, &content)?;
                    if self.open_note_id(&path).is_some() {
                        return Err(Failure::Message(
                            "That note is open. Check get_note before writing.",
                        ));
                    }
                    folder.create_markdown_at(&path, &content).map_err(|error| {
                    if error.kind() == io::ErrorKind::AlreadyExists {
                        Failure::Message("That path already exists. Check get_note before writing.")
                    } else {
                        Failure::Message(
                            "Couldn’t create the note. Check its folder and file permissions.",
                        )
                    }
                })?;
                    (path, content)
                }
                NoteCommand::Update {
                    path,
                    version,
                    edit,
                } => {
                    let current = self.read_agent_note(folder, &path, cx)?;
                    if digest(current.source.as_bytes()) != version {
                        return Err(Failure::Stale);
                    }
                    // A dirty draft may be converting a task into a regular note
                    // or vice versa. Never commit that conversion via this tool.
                    ordinary(&path, &current.source)?;
                    if current.dirty {
                        ordinary(&path, &current.disk.text)?;
                    }
                    let next = edit.apply(&current.source)?;
                    ordinary(&path, &next)?;
                    self.save_agent_note(folder, &path, current, &next, w, cx)?;
                    (path, next)
                }
            };
        self.refresh_files(w, cx);
        cx.notify();
        Ok(json!({"note":{
            "path":path,"version":digest(saved.as_bytes()),"hasUnsavedEdits":false,
            "isTask":false,"totalChars":saved.chars().count()
        }}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_edits_are_simultaneous_and_preserve_unmatched_source() {
        let edit = |a: &str, b: &str| (a.to_string(), b.to_string());
        let next = Edit::Exact(vec![edit("β", "α"), edit("α", "β")])
            .apply("\u{feff}α\r\n# β\n")
            .unwrap();
        assert_eq!(next, "\u{feff}β\r\n# α\n");
        for edits in [
            vec![edit("abc", "1"), edit("bcd", "2")],
            vec![edit("a", "1"), edit("a", "2")],
            vec![edit("a", "1"), edit("unmatched", "2")],
            vec![edit("éé", "1")],
        ] {
            assert!(Edit::Exact(edits).apply("abcdééé").is_err());
        }
    }

    #[test]
    fn pages_measure_unicode_characters_and_version_the_complete_source() {
        let path: Key = Path::new("N.md").into();
        let first = page(&path, "a🪐β", true, 0, 2).unwrap();
        let last = page(&path, "a🪐β", true, 2, 2).unwrap();
        assert_eq!(first["note"]["content"], "a🪐");
        assert_eq!(first["note"]["nextOffset"], 2);
        assert_eq!(first["note"]["totalChars"], 3);
        assert_eq!(last["note"]["content"], "β");
        assert!(last["note"]["nextOffset"].is_null());
        assert_eq!(first["note"]["version"], last["note"]["version"]);
        assert!(page(&path, "a🪐β", true, 4, 1).is_err());
    }

    #[test]
    fn markdown_writes_cannot_bypass_task_handling_or_the_byte_limit() {
        let template: Key = Path::new("Seed.Knap.md").into();
        let source = "---\ntype: task\n---\n";
        assert!(ordinary(&template, source).is_ok());
        assert_eq!(
            page(&template, source, false, 0, 100).unwrap()["note"]["isTask"],
            false
        );
        let ordinary = |source: &str| ordinary(Path::new("Task.md"), source);
        assert!(ordinary("---\ntype: task\n---\n").is_err());
        assert!(ordinary("---\ntype: task\ninvalid: [\n---\n").is_err());
        assert!(ordinary("---\ntype: note\n---\n- [ ] Task\n").is_ok());
        assert!(ordinary(&"é".repeat(note::MAX_BYTES / 2 + 1)).is_err());
    }
}
