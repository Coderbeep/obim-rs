//! Only explicit file payloads can create files. Path text alone is ordinary
//! text. Internal selections stay bound to the root and rows that supplied them.
use super::{
    AppView, Explorer, Item, Kind, Row,
    directory::{self, Destination, Transfer},
};
use gpui::{prelude::*, *};
use std::{os::unix::fs::MetadataExt, path::Path};

const FILES: &str = "com.obim.explorer.selection.v1";

pub(super) struct Copied {
    text: String,
    items: Vec<Item>,
}

#[derive(Clone, Copy)]
pub(super) enum CopyMode {
    Files,
    Relative,
    Absolute,
}

impl Explorer {
    pub(in crate::standalone) fn is_mutating(&self) -> bool {
        self.mutating.is_some()
    }

    pub(super) fn parent_destination(&self, path: &Path) -> Destination {
        let parent = path.parent().unwrap_or(Path::new(""));
        if let Some(item) = self
            .tree
            .position(parent)
            .and_then(|i| self.tree.rows[i].item())
            .filter(|item| item.kind == Kind::PdfNotes)
        {
            return Destination::Attach(item.clone());
        }
        let inode = if parent.as_os_str().is_empty() {
            self.folder.as_ref().map(|root| root.inode())
        } else {
            self.tree
                .position(parent)
                .and_then(|i| self.tree.rows[i].item())
                .filter(|item| item.kind == Kind::Folder)
                .and_then(|item| item.inode)
        };
        Destination::Into {
            parent: parent.to_owned(),
            inode,
        }
    }

    fn paste_target(&self, item: Option<&Item>) -> Destination {
        match item {
            Some(item) if item.kind == Kind::Folder => Destination::Into {
                parent: item.path.to_path_buf(),
                inode: item.inode,
            },
            Some(item) if matches!(item.kind, Kind::PdfNotes | Kind::Pdf) => {
                Destination::Attach(item.clone())
            }
            Some(item) => self.parent_destination(&item.path),
            None => self.parent_destination(Path::new("")),
        }
    }

    fn transfer(&mut self, data: ClipboardItem) -> Option<Transfer> {
        if data.metadata().is_some_and(|id| id == FILES)
            && let Some(copied) = &self.copied
            && data.text().as_ref() == Some(&copied.text)
        {
            return Some(Transfer::Internal(copied.items.clone()));
        }
        self.copied = None;
        let mut files = Vec::new();
        let mut images = Vec::new();
        for entry in data.into_entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => files.extend(paths.0),
                ClipboardEntry::Image(img) => {
                    images.push((format!("clipboard.{}", img.format.extension()), img.bytes))
                }
                ClipboardEntry::String(_) => (),
            }
        }
        if !files.is_empty() {
            Some(Transfer::External(files))
        } else if !images.is_empty() {
            Some(Transfer::Images(images))
        } else {
            None
        }
    }

    pub(in crate::standalone) fn saved_identity(&mut self, path: &Path) {
        let Some(relative) = self.root().and_then(|root| path.strip_prefix(root).ok()) else {
            return;
        };
        let Ok(meta) = path.symlink_metadata() else {
            return;
        };
        if let Some(copy) = &mut self.copied {
            for item in &mut copy.items {
                if item.path.as_ref() == relative {
                    item.inode = Some(meta.ino());
                }
            }
        }
    }
}

impl AppView {
    pub(in crate::standalone) fn files_menu_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy
            || !self.explorer.tree_has_focus(w)
            || self.explorer.folder.is_none()
            || self.explorer.opening.is_some()
        {
            return;
        }
        self.explorer.menu = None;
        let tree = &mut self.explorer.tree;
        let selected = tree.selected_item().cloned();
        match key {
            "cmd-a" => {
                let Some(first) = tree.destination("home") else {
                    return;
                };
                tree.select(first, false, false);
                tree.selected.extend(
                    tree.rows
                        .iter()
                        .filter_map(Row::item)
                        .map(|item| item.path.clone()),
                );
            }
            "cmd-v" => self.paste_files(selected.as_ref(), w, cx),
            "cmd-c" | "cmd-d" => {
                let Some(item) = selected else {
                    return;
                };
                let items = tree.group(&item);
                if key == "cmd-c" {
                    self.copy_selection(items, CopyMode::Files, cx);
                } else {
                    self.duplicate(items, w, cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn copy_selection(
        &mut self,
        items: Vec<Item>,
        mode: CopyMode,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.explorer.root() else {
            return;
        };
        let items = if matches!(mode, CopyMode::Files) {
            directory::roots(&items)
        } else {
            items
        };
        if items.is_empty() {
            return;
        }
        let text = items
            .iter()
            .map(|item| {
                let path = item.physical();
                if matches!(mode, CopyMode::Relative) {
                    path.display().to_string()
                } else if path.as_os_str().is_empty() {
                    root.display().to_string()
                } else {
                    root.join(path).display().to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        if matches!(mode, CopyMode::Files) {
            self.explorer.copied = Some(Copied {
                text: text.clone(),
                items,
            });
            cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(text, FILES.into()));
        } else {
            self.explorer.copied = None;
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn paste_files(
        &mut self,
        item: Option<&Item>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.explorer.paste_target(item);
        let Some(source) = cx
            .read_from_clipboard()
            .and_then(|data| self.explorer.transfer(data))
        else {
            Self::error(
                "No files to paste",
                "Copy files in Files or Finder, or copy an image.",
                w,
                cx,
            );
            return;
        };
        self.copy_or_save(source, target, w, cx);
    }

    pub(super) fn duplicate(&mut self, items: Vec<Item>, w: &mut Window, cx: &mut Context<Self>) {
        let items = directory::roots(&items);
        let Some(first) = items.first() else {
            return;
        };
        if items
            .iter()
            .any(|item| item.path.parent() != first.path.parent())
        {
            Self::error(
                "Select items in one folder",
                "Duplicate keeps copies beside the originals.",
                w,
                cx,
            );
            return;
        }
        let target = self.explorer.parent_destination(&first.path);
        self.copy_or_save(Transfer::Internal(items), target, w, cx);
    }

    fn copy_or_save(
        &mut self,
        mut input: Transfer,
        target: Destination,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() {
            return;
        }
        let affected = match &input {
            Transfer::Internal(items) => self.workspace_notes().find(|(path, id)| {
                items.iter().any(|item| path.starts_with(item.physical()))
                    && self.tab_changed(*id, cx)
            }),
            _ => None,
        };
        let Some((_, id)) = affected else {
            self.copy_files(input, target, w, cx);
            return;
        };
        if id != self.editor.entity_id() {
            self.select_tab(id, false, w, cx);
        }
        let revision = self.editor.read(cx).input.session.snapshot().revision;
        self.busy = true;
        let answer = w.prompt(
            PromptLevel::Info,
            &format!("Save “{}” before copying?", self.save_label()),
            Some("The copy will include your latest edits."),
            &[
                PromptButton::ok("Save and Copy"),
                PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(w, async move |app, cx| {
            let choice = answer.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                if !matches!(choice, Ok(0))
                    || app.editor.entity_id() != id
                    || app.editor.read(cx).input.session.snapshot().revision != revision
                {
                    return;
                }
                app.write(None, None, w, cx);
                if app.changed(cx) {
                    return;
                }
                if let Transfer::Internal(items) = &mut input
                    && let Some(path) = &app.file.path
                    && let Ok(meta) = path.symlink_metadata()
                {
                    for item in items {
                        if app.explorer.current.as_ref() == Some(&item.path) {
                            item.inode = Some(meta.ino());
                        }
                    }
                }
                // A copied folder can contain several open, unsaved notes.
                app.copy_or_save(input, target, w, cx);
            });
        })
        .detach();
    }

    pub(super) fn show_in_finder(&self, item: &Item, cx: &App) {
        if let Some(folder) = &self.explorer.folder {
            let path = item.physical();
            if path.as_os_str().is_empty() && folder.check().is_ok() {
                cx.reveal_path(&folder.path);
            } else if folder.can_reveal(item) {
                cx.reveal_path(&folder.path.join(path));
            }
        }
    }
}
