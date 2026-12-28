//! Exercise workspace-wide rules independently of the desktop board.
use obim_tasks::{
    board::{AgendaBucket, DueBucket, Layout, Preferences, Projection, Review},
    note::{self, TaskNote},
};
use std::{path::Path, sync::Arc, time::UNIX_EPOCH};

fn task(name: &str, fields: &str) -> Arc<TaskNote> {
    let source = format!("---\ntype: task\ntask-title: {name}\n{fields}\n---\nBody\n");
    Arc::new(note::parse(Path::new(&format!("{name}.md")).into(), &source, UNIX_EPOCH).unwrap())
}

#[test]
fn filters_do_not_hide_deadlines_pins_or_blockers_from_the_agenda() {
    let today = note::date("2028-02-29").unwrap();
    let target_id = "28a6acdb-9f22-4bdb-b7a5-38b7620c4461";
    let notes = vec![
        task(
            "Review",
            &format!("task-depends-on: {target_id}\ntask-due: 2028-02-29"),
        ),
        task(
            "Prepare",
            &format!(
                "task-project: Team\nobim-task-id: {target_id}\ntask-due: 2028-02-29\ntask-priority: high"
            ),
        ),
        task("Finished", "task-due: 2028-02-29\ntask-status: done"),
        task("Waiting", "task-blocked-by: Customer"),
        task("Broken", "task-due: invalid"),
        task("Soon", "task-due: 2028-03-07"),
        task("Later", "task-due: 2028-03-08"),
    ];
    let layout = Layout::decode(Some(
        br#"{"projects":[],"pinnedTasks":["Prepare.md","Finished.md"]}"#,
    ))
    .unwrap();
    let mut prefs = Preferences::default();
    prefs.filters.search = "No matches".into();
    let view = Projection::build(notes, &layout, &mut prefs, today);
    assert!(view.groups.iter().all(|group| group.tasks.is_empty()));
    assert_eq!(view.calendar_counts[&today], 2);
    let titles = |items: Vec<&Arc<TaskNote>>| {
        items
            .iter()
            .map(|t| t.fields.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(view.due_on(today)), ["Prepare", "Review"]);
    assert_eq!(titles(view.pinned(&layout)), ["Prepare"]);
    let agenda = |review| {
        view.agenda(today, review)
            .into_iter()
            .map(|group| (group.bucket, titles(group.tasks)))
            .collect::<Vec<_>>()
    };
    use AgendaBucket::{Blocked, Due, Undated};
    assert_eq!(
        agenda(Review::All),
        [
            (
                Due(DueBucket::Today),
                vec!["Prepare".to_owned(), "Review".to_owned()]
            ),
            (Due(DueBucket::Week), vec!["Soon".to_owned()]),
            (Due(DueBucket::Later), vec!["Later".to_owned()]),
            (Undated, vec!["Broken".to_owned()]),
            (Blocked, vec!["Waiting".to_owned()]),
        ]
    );
    assert_eq!(
        agenda(Review::Blocked),
        [
            (Due(DueBucket::Today), vec!["Review".to_owned()]),
            (Blocked, vec!["Waiting".to_owned()]),
        ]
    );
    assert_eq!(
        agenda(Review::Ready)
            .into_iter()
            .flat_map(|(_, tasks)| tasks)
            .collect::<Vec<_>>(),
        ["Prepare", "Soon", "Later"]
    );
    assert_eq!(
        agenda(Review::Undated),
        [
            (Undated, vec!["Broken".to_owned()]),
            (Blocked, vec!["Waiting".to_owned()]),
        ]
    );
}
