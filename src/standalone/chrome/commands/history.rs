//! Only persist symbolic command IDs. Resolve each one against the current
//! catalog, never an old document, selection, shortcut or search string.
use super::{Entry, NoteAction, Run, explorer::Store, menus::*};
use gpui::Action;
use std::{collections::HashSet, io, sync::LazyLock};

const FILE: &str = "recent-commands.json";
const LIMIT: usize = 6;

const FILE_IDS: &[(NoteAction, &str)] = &[
    (NoteAction::Reveal, "files::Reveal"),
    (NoteAction::Finder, "files::Finder"),
    (NoteAction::Relative, "files::Relative"),
    (NoteAction::Absolute, "files::Absolute"),
];

// A recent command can become the default Return action. New commands must
// opt in before they can take that place, including when reading an old file.
static ELIGIBLE: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    macro_rules! menu_ids {
        ($($action:ident),+ $(,)?) => { [$($action.name()),+] };
    }
    menu_ids![
        QuickOpen,
        InsertTemplate,
        NewFromTemplate,
        ShortcutHelp,
        ShowSettings,
        ToggleFocus,
        FocusAllPanes,
        FocusActivePane,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        SwapSidebars,
        FocusTabs,
        FocusDividers,
        SwitchWorkspace,
        OpenInNewPane,
        OpenToday,
        ReviewDailyNotes,
        ExtractSelection,
        DailyFolder,
        PreviousDay,
        NextDay,
        NewTask,
        ToggleTasks,
        OpenFolder,
        OpenNote,
        BlankNote,
        ToggleExplorer,
        FocusExplorer,
        RefreshExplorer,
        NewTab,
        NextTab,
        PreviousTab,
        ReopenTab,
        ToggleInspector,
        FocusInspector,
        ShowBacklinks,
        GoBack,
        GoForward,
        SystemAppearance,
        LightAppearance,
        DarkAppearance,
        Find,
        FindNext,
        FindPrevious,
        SelectAll,
        Copy,
        CopyCode,
        SelectNextMatch,
        SelectAllMatches,
        AddAbove,
        AddBelow,
        SelectLine,
        PreviousHeading,
        NextHeading,
        Source,
        PreviewFocus,
        PreviewMenu,
        H1,
        H2,
        H3,
        H4,
        H5,
        H6,
        Bullet,
        Numbered,
        Task,
        Quote,
        CodeBlock,
        Bold,
        Italic,
        InlineCode,
        Link,
    ]
    .into_iter()
    .chain(FILE_IDS.iter().map(|&(_, name)| name))
    .collect()
});

fn id(run: Run) -> Option<&'static str> {
    match run {
        Run::Menu(action) => Some(action().name()),
        Run::File(action) => FILE_IDS
            .iter()
            .find(|(file, _)| *file == action)
            .map(|&(_, name)| name),
        _ => None,
    }
}

#[derive(Default)]
pub(in crate::standalone::chrome) struct History(Vec<&'static str>);

impl History {
    pub(in crate::standalone::chrome) fn load(store: &Store) -> Self {
        let mut ids = Vec::new();
        for name in store.load::<Vec<String>>(FILE) {
            if let Some(&id) = ELIGIBLE.get(name.as_str())
                && !ids.contains(&id)
            {
                ids.push(id);
                if ids.len() == LIMIT {
                    break;
                }
            }
        }
        Self(ids)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn record(&mut self, run: Run, store: &Store) {
        let Some(id) = id(run).filter(|name| ELIGIBLE.contains(name)) else {
            return;
        };
        if self.0.first() == Some(&id) {
            return;
        }
        self.0.retain(|&old| old != id);
        self.0.insert(0, id);
        self.0.truncate(LIMIT);
        // Keep the new order in this window even if preferences are unavailable.
        let _ = store.save(FILE, &self.0);
    }

    pub(super) fn clear(&mut self, store: &Store) -> io::Result<()> {
        store.save(FILE, &Self::default().0)?;
        self.0.clear();
        Ok(())
    }

    pub(super) fn ordered(&self, entries: &[Entry]) -> (Vec<usize>, usize) {
        let mut hits = Vec::with_capacity(entries.len());
        for &name in &self.0 {
            if let Some(i) = entries
                .iter()
                .position(|e| e.enabled && id(e.run) == Some(name))
            {
                hits.push(i);
            }
        }
        let count = hits.len();
        for index in 0..entries.len() {
            if !hits[..count].contains(&index) {
                hits.push(index);
            }
        }
        (hits, count)
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests {
    use super::*;

    fn entry(run: Run, enabled: bool) -> Entry {
        Entry::new(
            "Label",
            "Group",
            "/Private/Journal.md",
            "",
            "⌘P".into(),
            enabled,
            run,
        )
    }

    #[test]
    fn recent_ids_survive_restart_and_resolve_only_enabled_current_commands() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let search = Run::Menu(|| Box::new(QuickOpen));
        let reveal = Run::File(NoteAction::Reveal);
        let heading = Run::Menu(|| Box::new(H2));
        let mut history = History::load(&store);
        for run in [
            reveal,
            heading,
            search,
            heading,
            Run::Menu(|| Box::new(CloseNote)),
            Run::File(NoteAction::Trash),
            Run::Menu(|| Box::new(DeleteLine)),
        ] {
            history.record(run, &store);
        }
        assert_eq!(
            store.load::<Vec<String>>(FILE),
            [H2.name(), QuickOpen.name(), "files::Reveal"]
        );
        let mut history = History::load(&store);
        let mut entries = [
            entry(Run::Menu(|| Box::new(NewTab)), true),
            entry(search, true),
            entry(Run::Menu(|| Box::new(Find)), true),
            entry(heading, false),
        ];
        assert_eq!(history.ordered(&entries), (vec![1, 0, 2, 3], 1));
        entries[3].enabled = true;
        assert_eq!(history.ordered(&entries), (vec![3, 1, 0, 2], 2));
        assert_eq!(history.ordered(&[entry(reveal, true)]), (vec![0], 1));
        history.clear(&store).unwrap();
        assert_eq!(history.ordered(&entries), (vec![0, 1, 2, 3], 0));
        assert!(History::load(&store).is_empty());
    }

    #[test]
    fn load_rejects_malformed_and_unsafe_ids_and_limits_distinct_recents() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        std::fs::write(dir.path().join(FILE), "[").unwrap();
        assert!(History::load(&store).is_empty());
        store
            .save(
                FILE,
                &[
                    "unknown",
                    CloseNote.name(),
                    "files::Trash",
                    H1.name(),
                    H1.name(),
                    H2.name(),
                    H3.name(),
                    H4.name(),
                    H5.name(),
                    H6.name(),
                    QuickOpen.name(),
                ],
            )
            .unwrap();
        let mut history = History::load(&store);
        assert_eq!(
            history.0,
            [
                H1.name(),
                H2.name(),
                H3.name(),
                H4.name(),
                H5.name(),
                H6.name()
            ]
        );
        history.record(Run::Menu(|| Box::new(NewTab)), &store);
        assert_eq!(
            History::load(&store).0,
            [
                NewTab.name(),
                H1.name(),
                H2.name(),
                H3.name(),
                H4.name(),
                H5.name()
            ]
        );
    }

    #[test]
    fn failed_write_keeps_local_order_and_clear_reports_the_error() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let store = Store::at(file.path());
        let mut history = History::load(&store);
        history.record(Run::Menu(|| Box::new(Find)), &store);
        assert!(history.clear(&store).is_err());
        assert_eq!(history.0, [Find.name()]);
        assert!(History::load(&store).is_empty());
    }
}
