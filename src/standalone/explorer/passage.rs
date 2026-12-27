//! Passage visits belong to the requesting tab, even when a different
//! pane already displays the source. Resolve on the worker before replacing
//! the view so an obsolete hit can't consume a history entry or a draft.
use super::{AppView, Backlink, Folder, Item, Next, property::PropertyQuery, search::OpenMode};
use crate::standalone::{Document, disk::Stamp, media::TEXT_LIMIT};
use gpui::{Context, Window};
use obim_native_editor::{Session, Snapshot};
use regex::Regex;
use std::{io, ops::Range, path::Path, sync::Arc};

#[derive(Clone)]
pub(super) enum TextHit {
    Beginning,
    Header(Regex),
    Body(Regex),
}

#[derive(Clone)]
enum Match {
    Search {
        text: Option<TextHit>,
        scope: Option<PropertyQuery>,
    },
    Link(Backlink),
    Extracted {
        text: Arc<str>,
        body: usize,
    },
}

impl Match {
    fn resolve(&self, source: &str) -> Option<Range<usize>> {
        match self {
            Self::Link(link) => link.resolve(source),
            Self::Extracted { text, body } => {
                (source == text.as_ref() && source.is_char_boundary(*body)).then_some(*body..*body)
            }
            Self::Search { text, scope } => {
                if let Some(scope) = scope {
                    let parsed = obim_native_editor::frontmatter::parse(source);
                    let key = scope.field_offset(&parsed)?;
                    if text.is_none() {
                        return Some(key..key);
                    }
                }
                // Recheck the same region and literal pattern as the excerpt.
                // A scoped YAML result can point to a different field from
                // the one that admitted this note.
                let start = super::search::body_start(source);
                match text.as_ref()? {
                    TextHit::Beginning => {
                        let at = source.len() - source[start..].trim_start().len();
                        Some(at..at)
                    }
                    TextHit::Header(pattern) => Some(pattern.find(&source[..start])?.range()),
                    TextHit::Body(pattern) => {
                        let found = pattern.find(&source[start..])?;
                        Some(start + found.start()..start + found.end())
                    }
                }
            }
        }
    }

    fn current(&self) -> bool {
        !matches!(self, Self::Link(link) if !link.current())
    }
}

#[derive(Clone)]
pub(in crate::standalone) struct Passage {
    folder: Arc<Folder>,
    path: Arc<Path>,
    inode: Option<u64>,
    hit: Match,
    mode: OpenMode,
}

struct Located {
    parent: (u64, u64),
    note: Option<(Document, Session)>,
    range: Range<usize>,
}

fn moved() -> io::Error {
    io::Error::other("The passage changed or moved. Check the results and try again.")
}

impl Passage {
    fn locate(&self, draft: Option<Snapshot>) -> io::Result<Located> {
        let dir = self.path.parent().ok_or_else(moved)?;
        let parent = self.folder.directory_identity(dir)?;
        let stamp = || {
            self.folder
                .regular(&self.path)?
                .metadata()
                .map(|m| Stamp::of(&m))
        };
        let before = stamp()?;
        if self
            .inode
            .is_some_and(|expected| expected != before.inode())
        {
            return Err(moved());
        }
        let (note, snapshot) = if let Some(snapshot) = draft {
            (None, snapshot)
        } else {
            let note = self
                .folder
                .read_bounded_note(&self.path, self.inode, TEXT_LIMIT)?;
            let snapshot = note.1.snapshot();
            (Some(note), snapshot)
        };
        if snapshot.len_bytes() as u64 > TEXT_LIMIT || !self.hit.current() {
            return Err(moved());
        }
        let range = self
            .hit
            .resolve(&snapshot.text().to_string())
            .ok_or_else(moved)?;
        if stamp()? != before
            || self.folder.directory_identity(dir)? != parent
            || note
                .as_ref()
                .is_some_and(|(file, _)| file.parent_id != Some(parent))
        {
            return Err(moved());
        }
        Ok(Located {
            note,
            range,
            parent,
        })
    }
}

impl AppView {
    pub(super) fn open_search_passage(
        &mut self,
        item: Item,
        text: Option<TextHit>,
        scope: Option<PropertyQuery>,
        mode: OpenMode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        self.visit_passage(
            Passage {
                folder,
                path: item.physical(),
                inode: item.inode,
                hit: Match::Search { text, scope },
                mode,
            },
            w,
            cx,
        );
    }

    pub(in crate::standalone) fn open_extracted(
        &mut self,
        path: Arc<Path>,
        inode: u64,
        text: String,
        body: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        self.visit_passage(
            Passage {
                folder,
                path,
                inode: Some(inode),
                hit: Match::Extracted {
                    text: text.into(),
                    body,
                },
                mode: OpenMode::PreferExisting,
            },
            w,
            cx,
        );
    }

    pub(in crate::standalone) fn open_backlink(
        &mut self,
        link: Backlink,
        new_tab: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        self.visit_passage(
            Passage {
                folder,
                path: link.note.clone(),
                inode: link.inode,
                // A save would replace the very inode this backlink was checked
                // against. As with PDF references, keep a changed origin open.
                hit: Match::Link(link),
                mode: if new_tab || self.changed(cx) {
                    OpenMode::NewTab
                } else {
                    OpenMode::Current
                },
            },
            w,
            cx,
        );
    }

    fn visit_passage(&mut self, passage: Passage, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) || self.explorer.opening.is_some() {
            return;
        }
        if !matches!(passage.mode, OpenMode::Current)
            || self.explorer.current.as_deref() == Some(passage.path.as_ref())
        {
            self.explorer.cancel_open();
            self.read_passage(passage, w, cx);
        } else {
            self.transition(Next::Passage(Box::new(passage)), w, cx);
        }
    }

    pub(in crate::standalone) fn read_passage(
        &mut self,
        passage: Passage,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = self.begin_tab_read(cx);
        let serial = self.explorer.note_id;
        // A newly focused control (for example Find) owns the next input.
        // A slow read must never dismiss it, even with no change to the caret.
        let focus = w.focused(cx);
        let links = self.link_navigation_context(w, cx);
        let backlinks = if matches!(passage.hit, Match::Link(_)) {
            self.backlink_page().cloned()
        } else {
            None
        };
        let selection = self.editor.read(cx).input.session.selections().clone();
        let live = self.open_note_id(&passage.path);
        let draft = live.map(|id| self.tab_editor(id).read(cx).input.session.snapshot());
        let version = live
            .zip(draft.as_ref())
            .map(|(id, s)| (self.tab_file(id).id, s.revision));
        self.explorer.pending = Some(passage.path.clone());
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let result = passage.locate(draft);
            (passage, result)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (passage, result) = work.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let origin = request.origin;
                if app.explorer.note_id == serial {
                    app.explorer.pending = None;
                    cx.notify();
                }
                if !app.finish_tab_read(request, cx)
                    || app.explorer.note_id != serial
                    || app.editor.entity_id() != origin
                    || app.editor.read(cx).input.session.selections() != &selection
                    || app.editor.read(cx).input.held()
                    || app.chrome.sheet_open()
                    || w.focused(cx) != focus
                    || app.link_navigation_context(w, cx) != links
                    || backlinks.as_ref().is_some_and(|page| {
                        app.backlink_page()
                            .is_none_or(|now| !Arc::ptr_eq(now, page))
                    })
                    || !app
                        .explorer
                        .folder
                        .as_ref()
                        .is_some_and(|f| Arc::ptr_eq(f, &passage.folder))
                {
                    return;
                }
                let current = app.open_note_id(&passage.path);
                let now = current.map(|id| {
                    let s = app.tab_editor(id).read(cx).input.session.snapshot();
                    (app.tab_file(id).id, s.revision)
                });
                let result = result.and_then(|found| {
                    if live != current
                        || now != version
                        || !passage.hit.current()
                        || current.is_some_and(|id| {
                            app.tab_file(id).parent_id != Some(found.parent)
                                || app.tab_editor(id).read(cx).input.held()
                        })
                    {
                        return Err(moved());
                    }
                    Ok(found)
                });
                let Located {
                    note,
                    range,
                    parent,
                } = match result {
                    Ok(found) => found,
                    Err(error) => {
                        Self::error("Couldn’t open the passage", &error.to_string(), w, cx);
                        app.refresh_files(w, cx);
                        return;
                    }
                };
                match (live, note) {
                    (Some(id), _) if matches!(passage.mode, OpenMode::NewTab) => {
                        app.append_live_tab(id, w, cx)
                    }
                    (Some(id), _)
                        if id == origin || matches!(passage.mode, OpenMode::PreferExisting) =>
                    {
                        app.select_tab(id, true, w, cx)
                    }
                    (Some(_), _) => {
                        let path = passage.folder.path.join(&passage.path);
                        let Some(doc) = app.live_destination(origin, &path, Some(parent), cx)
                        else {
                            return;
                        };
                        app.replace_tab(origin, doc, None, true, w, cx);
                    }
                    (None, Some(doc)) if !matches!(passage.mode, OpenMode::Current) => {
                        app.add_tab(doc, true, w, cx)
                    }
                    (None, Some(doc)) => app.replace_tab(origin, doc, None, true, w, cx),
                    _ => return,
                }
                if app.explorer.current.as_deref() != Some(passage.path.as_ref()) {
                    return;
                }
                Self::reveal_note_offset(&app.editor, range.start, cx);
                if !range.is_empty() {
                    app.editor.update(cx, |ed, cx| {
                        let _ = ed.input.select(range.end, true);
                        cx.notify();
                    });
                }
                app.leave_inspector(w, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knowledge_extracted_receipt_rechecks_body_even_if_origin_stayed_the_same() {
        let source = "From [Log](./Log.md)\n\n🌒 moonrise";
        let body = source.find('🌒').unwrap();
        let hit = Match::Extracted {
            text: source.into(),
            body,
        };
        assert_eq!(hit.resolve(source), Some(body..body));
        assert!(hit.resolve("From [Log](./Log.md)\n\nother").is_none());
    }

    #[test]
    fn body_hit_skips_yaml_and_rechecks_unicode_in_the_actual_source() {
        let hit = Match::Search {
            text: Some(TextHit::Body(Regex::new("(?i)άστρο").unwrap())),
            scope: None,
        };
        let text = "---\r\ntopic: άστρο\r\n---\r\n\n🌘 second ΆΣΤΡΟ here.";
        let range = hit.resolve(text).unwrap();
        assert_eq!(&text[range], "ΆΣΤΡΟ");
        assert!(hit.resolve("---\ntopic: άστρο\n---\nbody").is_none());
    }

    #[test]
    fn stale_passage_does_not_open_a_replacement_or_ignore_an_unsaved_removal() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let path = Path::new("Draft.md");
        std::fs::write(root.join(path), "original phrase").unwrap();
        let folder = Arc::new(Folder::open(root).unwrap());
        let action = Passage {
            inode: folder.file_inode(path),
            folder,
            path: path.into(),
            mode: OpenMode::Current,
            hit: Match::Search {
                text: Some(TextHit::Body(Regex::new("phrase").unwrap())),
                scope: None,
            },
        };
        assert_eq!(action.locate(None).unwrap().range, 9..15);
        let draft = Session::new("Draft".into(), "Gone");
        assert!(action.locate(Some(draft.snapshot())).is_err());
        std::fs::rename(root.join(path), root.join("old.md")).unwrap();
        std::fs::write(root.join(path), "replacement phrase").unwrap();
        assert!(action.locate(None).is_err());
    }
}
