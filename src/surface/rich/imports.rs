//! Paste and drop use the same bounded worker queue. Workers own bytes and
//! file paths only. The foreground owns targets, document changes and history.
use super::*;
use images::{Imported, Input};
use std::{io, path::Path};

struct Pending {
    owner: LifetimeToken,
    revision: Revision,
    target: Range<usize>,
    // A drop never takes over the current selection.
    drop: bool,
    cell: bool,
    edge: Option<bool>,
    inputs: Option<Vec<Input>>,
    result: Option<io::Result<Vec<Imported>>>,
    reserved: usize,
    id: Rc<()>,
}

#[derive(Default)]
pub(super) struct Queue {
    pending: VecDeque<Pending>,
}

impl State {
    pub(in crate::surface) fn map_imports(
        &mut self,
        before: &Snapshot,
        commit: &Commit,
        after: &Snapshot,
        list: &ListState,
    ) {
        if self.imports.pending.is_empty() {
            return;
        }
        let grids = if self.imports.pending.iter().any(|p| p.cell) {
            let previous = self.doc.clone().filter(|d| d.matches(before));
            previous.zip(self.synchronize(after, list))
        } else {
            None
        };
        self.imports.pending.retain_mut(|job| {
            if job.revision != commit.before_revision {
                return false;
            }
            job.revision = commit.after_revision;
            let mapped = if job.cell {
                grids
                    .as_ref()
                    .and_then(|(old, new)| map_cell(old, new, &commit.change_map, &job.target))
            } else {
                commit.change_map.map_intact(job.target.clone())
            };
            let Some(mut range) = mapped else {
                return false;
            };
            if let Some(below) = job.edge
                && commit
                    .change_map
                    .map(TextPoint::new(job.target.start, Affinity::Left))
                    .offset
                    .0
                    != range.start
            {
                // A sibling insert may have materialized the virtual paragraph.
                // Keep subsequent images together, on its side of the gap.
                if !below {
                    let line = after.text().byte_to_line(range.start);
                    if line >= 2 && after.text().line_to_byte(line) == range.start {
                        let at = after.text().line_to_byte(line - 2)
                            + after
                                .text()
                                .line(line - 2)
                                .to_string()
                                .trim_end_matches(['\r', '\n'])
                                .len();
                        range = at..at;
                    }
                }
                job.edge = None;
            }
            job.target = range;
            true
        });
    }
}

// Repadding can rewrite a whole table for a one-cell change. Follow the
// logical cell only while dimensions and every other cell stay unambiguous.
fn map_cell(
    before: &Markdown,
    after: &Markdown,
    changes: &ChangeMap,
    target: &Range<usize>,
) -> Option<Range<usize>> {
    let (old, row, col) = before.table_at(target.start)?;
    let start = before.lines[old.lines.start].range.start;
    let end = before.lines[old.lines.end - 1].range.end;
    let end = changes.map(TextPoint::new(end, Affinity::Left)).offset.0;
    let new = [Affinity::Right, Affinity::Left]
        .into_iter()
        .find_map(|bias| {
            let at = changes.map(TextPoint::new(start, bias)).offset.0;
            if at >= end || at >= after.source.len() {
                return None;
            }
            let line = after.line_at(at);
            let Block::Table(id) = after.lines[line].block else {
                return None;
            };
            let table = &after.tables[id];
            (table.lines.start == line
                && after.lines[line].range.start == at
                && after.lines[table.lines.end - 1].range.end == end)
                .then_some(table)
        })?;
    if old.lines.len() != new.lines.len() || old.alignments.len() != new.alignments.len() {
        return None;
    }
    let mut changed = false;
    for (a, b) in old.lines.clone().zip(new.lines.clone()) {
        if a == old.delimiter() {
            continue;
        }
        for i in 0..old.alignments.len() {
            if before.source[old.content(before, a, i)] != after.source[new.content(after, b, i)] {
                if changed {
                    return None;
                }
                changed = true;
            }
        }
    }
    let a = old.content(before, row, col);
    let b = new.content(after, new.lines.start + (row - old.lines.start), col);
    let old_text = &before.source[a.clone()];
    let new_text = &after.source[b.clone()];
    let offset = target.start.checked_sub(a.start)?;
    let offset = if old_text == new_text {
        offset
    } else if target.is_empty() {
        follow_insert(old_text, new_text, offset)?
    } else {
        return None;
    };
    let start = b.start + offset;
    let to = start + target.len();
    (to <= b.end).then_some(start..to)
}

fn follow_insert(before: &str, after: &str, at: usize) -> Option<usize> {
    let added = after.len().checked_sub(before.len())?;
    if added == 0 || at > before.len() {
        return None;
    }
    // At repeated image links the longest common prefix is ambiguous.
    if after.starts_with(&before[..at]) && after.ends_with(&before[at..]) {
        return Some(at + added);
    }
    let prefix = before.floor_char_boundary(
        before
            .bytes()
            .zip(after.bytes())
            .take_while(|(a, b)| a == b)
            .count(),
    );
    after
        .ends_with(&before[prefix..])
        .then_some(if prefix <= at { at + added } else { at })
}

impl PlainTextEditor {
    pub fn staged_attachments(&self) -> images::Staged {
        self.markdown
            .as_ref()
            .map(|s| s.cache.borrow().assets.staged.clone())
            .unwrap_or_default()
    }

    pub fn set_staged_attachments(&mut self, staged: images::Staged) {
        if let Some(state) = &self.markdown {
            let assets = &mut state.cache.borrow_mut().assets;
            for path in staged.paths() {
                if assets.staged.share(path).is_none() {
                    assets.forget_image(path);
                }
            }
            assets.staged = staged;
        }
    }

    /// Compatibility with image-only hosts. They must still wait for every
    /// attachment in a mixed drop before writing the document.
    pub fn importing_images(&self) -> bool {
        self.importing_files()
    }

    pub fn save_images(&self, note: &Path) -> io::Result<()> {
        self.save_attachments(note)
    }

    pub fn importing_files(&self) -> bool {
        self.markdown
            .as_ref()
            .is_some_and(|s| !s.imports.pending.is_empty())
    }

    /// The caller has already checked the note's destination and external
    /// changes. A failed attachment save leaves the note untouched.
    pub fn save_attachments(&self, note: &Path) -> io::Result<()> {
        if self.importing_files() {
            return Err(io::Error::other(
                "A file is still being imported. Save again when it appears.",
            ));
        }
        if let Some(state) = &self.markdown {
            state
                .cache
                .borrow()
                .assets
                .staged
                .save(note, &self.input.session.snapshot())?;
        }
        Ok(())
    }

    pub(super) fn accepts_files(&self) -> bool {
        !self.host_handles_files
            && self.mode() != EditorMode::PlainText
            && !self.input.held()
            && !self.input.session.is_disposed()
            && !self.input.session.is_read_only()
    }

    pub(super) fn import_files(
        &mut self,
        inputs: Vec<Input>,
        location: Option<file_drop::Location>,
        cx: &mut Context<Self>,
    ) {
        if inputs.is_empty() || !self.accepts_files() {
            return;
        }
        let (target, edge) = match location {
            Some(site) => (site.range(), site.edge),
            None => (
                self.input.range(),
                self.markdown.as_ref().and_then(|s| s.edge),
            ),
        };
        let cell = !self.is_source_mode() && edge.is_none() && self.in_cell(&target);
        let pending = &mut self.markdown.as_mut().unwrap().imports.pending;
        let reserved = inputs.iter().map(Input::bytes).sum::<usize>();
        if inputs.len() > images::MAX_FILES
            || pending.len() >= 16
            || reserved + pending.iter().map(|job| job.reserved).sum::<usize>() > images::MAX_BATCH
        {
            self.error = "Import up to 32 files and 64 MiB at a time.".into();
            cx.notify();
            return;
        }
        pending.push_back(Pending {
            owner: self.input.session.lifetime_token(),
            revision: self.input.session.snapshot().revision,
            target,
            drop: location.is_some(),
            cell,
            edge,
            inputs: Some(inputs),
            result: None,
            reserved,
            id: Rc::new(()),
        });
        self.poll_imports(cx);
        cx.notify();
    }

    pub(super) fn in_cell(&mut self, target: &Range<usize>) -> bool {
        self.structure().is_some_and(|doc| {
            doc.table_at(target.start)
                .is_some_and(|(t, r, c)| target.end <= t.cells(r).unwrap()[c].end)
        })
    }

    pub(in crate::surface) fn poll_imports(&mut self, cx: &mut Context<Self>) {
        if !self.importing_files() || self.input.held() || self.gripping() {
            return;
        }
        if !self.accepts_files() {
            self.markdown.as_mut().unwrap().imports = Queue::default();
            return;
        }
        let queue = &mut self.markdown.as_mut().unwrap().imports.pending;
        let session = &self.input.session;
        let revision = session.snapshot().revision;
        queue.retain(|job| session.accepts(&job.owner) && job.revision == revision);
        if let Some(result) = queue.front_mut().and_then(|job| job.result.take()) {
            let ready = queue.pop_front().unwrap();
            let source = if ready.drop { "files" } else { "image" };
            let applied = result.and_then(|data| self.insert_import(ready, data, cx));
            cx.notify();
            self.poll_imports(cx);
            if let Err(e) = applied {
                self.error = format!("Couldn’t import {source}. {e}");
            }
            return;
        }
        // Limit both concurrent decoders and retained results behind a
        // slow first job. Only the front entry can publish a transaction.
        for job in queue.iter_mut().take(2) {
            let Some(files) = job.inputs.take() else {
                continue;
            };
            let id = job.id.clone();
            let task = cx.background_executor().spawn(async move {
                std::panic::catch_unwind(|| images::prepare(files))
                    .unwrap_or_else(|_| Err(io::Error::other("Couldn’t decode the image.")))
            });
            cx.spawn(async move |entity, cx| {
                let result = task.await;
                let _ = entity.update(cx, |editor, cx| editor.import_ready(id, result, cx));
            })
            .detach();
        }
    }

    fn import_ready(
        &mut self,
        id: Rc<()>,
        result: io::Result<Vec<Imported>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(next) = self.markdown.as_mut().and_then(|s| {
            s.imports
                .pending
                .iter_mut()
                .find(|job| Rc::ptr_eq(&job.id, &id))
        }) && next.result.is_none()
        {
            next.result = Some(result);
            self.poll_imports(cx);
        }
    }

    // Complete a specific in-flight worker synchronously in the offscreen
    // harness. The real worker's later callback must be harmless.
    #[cfg(feature = "markdown-check")]
    pub(in crate::surface) fn complete_image(
        &mut self,
        index: usize,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) {
        let job = &self.markdown.as_ref().unwrap().imports.pending[index];
        assert!(job.inputs.is_none() && job.result.is_none());
        let id = job.id.clone();
        self.import_ready(id, images::prepare(vec![Input::Bytes(bytes)]), cx);
    }

    fn insert_import(
        &mut self,
        job: Pending,
        data: Vec<Imported>,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let target = job.target;
        let before = self.input.session.snapshot();
        if target.end > before.len_bytes() || job.cell && !self.in_cell(&target) {
            return Ok(());
        }
        let text = {
            let mut cache = self.markdown.as_ref().unwrap().cache.borrow_mut();
            cache.assets.stage(data)?
        };
        let advance = !job.drop
            && self.input.range() == target
            && !self.input.session.selections().is_multiple();
        if advance && job.cell && !self.is_source_mode() {
            self.markdown_command(Command::PastePlain(text), cx);
            return Ok(());
        }
        self.insert_file_text(target, job.cell, job.edge, text, advance, cx)
    }

    pub(super) fn insert_file_text(
        &mut self,
        target: Range<usize>,
        cell: bool,
        edge: Option<bool>,
        mut text: String,
        advance: bool,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let before = self.input.session.snapshot();
        let eol = paste::literal_eol(&before, before.text().byte_to_line(target.start));
        text = if cell {
            crate::markdown::table::encode(&text)
        } else {
            text.replace('\n', eol)
        };
        let mut caret = target.start + text.len();
        if let Some(below) = edge {
            let gap = eol.repeat(2);
            if below {
                text.insert_str(0, &gap);
                caret += gap.len();
            } else {
                text.push_str(&gap);
            }
        }
        let edit = Edit::new(target.clone(), text);
        let change = ChangedRange {
            before: edit.range.clone(),
            after: edit.range.start..ByteOffset(target.start + edit.insert.len()),
        };
        let selection_after = if advance {
            Selection::caret(caret).into()
        } else {
            let map = |p: TextPoint| ChangeMap::map_batch(p, std::slice::from_ref(&change));
            self.input
                .session
                .selections()
                .map(|s| {
                    Ok(Selection {
                        anchor: map(s.anchor),
                        head: map(s.head),
                    })
                })
                .map_err(io::Error::other)?
        };
        let result = self.input.session.apply_many(Transaction {
            expected_revision: before.revision,
            edits: vec![edit],
            selection_after,
            origin: Origin::Input,
            history_group: HistoryGroup::Isolated,
        });
        self.changed(before, result.map(Some), cx);
        // A delayed import must not scroll away from the user's current view.
        self.reveal = advance;
        Ok(())
    }
}
