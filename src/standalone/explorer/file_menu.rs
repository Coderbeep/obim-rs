//! Shared presentation for Files, tab context menus and the note header.
//! Callers supply their own captured actions, never the current selection.
use super::{Explorer, Kind};
use obim_native_editor::ui::{context_menu::MenuItem, icons};

pub(in crate::standalone) const MIN_WIDTH: f32 = 200.;

pub(in crate::standalone) fn groups<A>(
    sections: impl IntoIterator<Item = Vec<MenuItem<A>>>,
) -> Vec<MenuItem<A>> {
    let mut rows = Vec::new();
    for section in sections.into_iter().filter(|s| !s.is_empty()) {
        if !rows.is_empty() {
            rows.push(MenuItem::separator());
        }
        rows.extend(section);
    }
    rows
}

/// A paired PDF is one selectable item, but renaming, moving and trashing
/// affect both the document and its notes directory.
#[derive(Clone, Copy)]
pub(in crate::standalone) enum Selection {
    Single,
    Paired,
    Many(usize),
}

impl Selection {
    pub(in crate::standalone) fn new(kind: Kind, count: usize) -> Self {
        if count > 1 {
            Self::Many(count)
        } else if kind == Kind::PdfNotes {
            Self::Paired
        } else {
            Self::Single
        }
    }

    pub(in crate::standalone) fn copy<A>(
        self,
        item: A,
        absolute: A,
        relative: A,
        in_files: bool,
    ) -> MenuItem<A> {
        let name = |one: &str, many: &str| match self {
            Self::Many(count) => format!("{count} {many}"),
            _ => one.to_owned(),
        };
        let mut file = MenuItem::action(name("Item", "items"), item).icon(icons::COPY);
        if in_files {
            file = file.shortcut("⌘C");
        }
        MenuItem::submenu(
            "Copy",
            vec![
                file,
                MenuItem::action(name("Absolute path", "absolute paths"), absolute)
                    .icon(icons::SIGNPOST),
                MenuItem::action(name("Relative path", "relative paths"), relative)
                    .icon(icons::LINK),
            ],
        )
        .icon(icons::COPY)
    }

    pub(in crate::standalone) fn rename<A>(self, action: A) -> MenuItem<A> {
        let label = if matches!(self, Self::Paired) {
            "Rename PDF and notes"
        } else {
            "Rename"
        };
        MenuItem::action(label, action)
            .icon(icons::PENCIL)
            .shortcut("F2")
    }

    pub(in crate::standalone) fn move_to<A>(self, action: A) -> MenuItem<A> {
        let label = match self {
            Self::Many(count) => format!("Move {count} items to folder…"),
            Self::Paired => "Move PDF and notes…".into(),
            Self::Single => "Move to folder…".into(),
        };
        MenuItem::action(label, action).icon(icons::FOLDER)
    }

    pub(in crate::standalone) fn trash<A>(self, action: A) -> MenuItem<A> {
        let label = match self {
            Self::Many(count) => format!("Move {count} items to Trash…"),
            Self::Paired => "Move PDF and notes to Trash…".into(),
            Self::Single => "Move to Trash…".into(),
        };
        MenuItem::action(label, action).icon(icons::TRASH).danger()
    }
}

pub(in crate::standalone) fn duplicate<A>(action: A) -> MenuItem<A> {
    MenuItem::action("Duplicate", action).icon(icons::COPY_FILL)
}

pub(in crate::standalone) fn finder<A>(action: A) -> MenuItem<A> {
    MenuItem::action("Show in Finder", action).icon(icons::FOLDER_OPEN)
}

impl Explorer {
    pub(in crate::standalone) fn bookmark_item<A>(
        &self,
        action: A,
        add: bool,
        count: usize,
    ) -> MenuItem<A> {
        let label = match (add, count) {
            (true, 1) => "Add bookmark".into(),
            (false, 1) => "Remove bookmark".into(),
            (true, _) => format!("Add bookmarks ({count})"),
            (false, _) => format!("Remove bookmarks ({count})"),
        };
        let icon: &[u8] = if add {
            icons::BOOKMARK
        } else {
            icons::REMOVE_BOOKMARK
        };
        MenuItem::action(label, action)
            .icon(icon)
            .disabled(self.bookmark_busy)
    }
}
