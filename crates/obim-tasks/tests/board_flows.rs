//! Exercise workspace-wide rules independently of the desktop board.
use obim_tasks::{
    board::{
        AgendaBucket, Dependencies, DueBucket, Insertion, Layout, Preferences, Prerequisite,
        Projection, Review,
    },
    note::{self, Stage, TaskNote},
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

#[test]
fn retry_only_edits_unfinished_notes_and_checks_membership_before_the_manifest() {
    let layout = Layout::decode(Some(
        br#"{"projects":[{"name":"Old","colorId":"blue","custom":3}]}"#,
    ))
    .unwrap();
    let first = task("A", "task-project: Old");
    let last = task("B", "task-project: old\ntask-status: cancelled");
    let unrelated = task("C", "task-project: Other");
    let notes = vec![first.clone(), last.clone(), unrelated];
    let view = Projection::build(
        notes.clone(),
        &layout,
        &mut Preferences::default(),
        note::date("2028-02-29").unwrap(),
    );
    assert!(
        view.plan_project(&layout, "Old".into(), Some("OTHER".into()))
            .is_err()
    );
    let mut plan = view
        .plan_project(&layout, "Old".into(), Some("New".into()))
        .unwrap();
    assert_eq!(plan.pending().len(), 2);
    assert!(plan.layout_change().is_none());
    assert!(
        plan.prepare(notes.clone(), |path| path != last.path.as_ref())
            .is_err()
    );
    assert_eq!(plan.pending().len(), 2);
    assert_eq!(plan.prepare(notes, |_| true).unwrap().len(), 2);
    plan.applied(&first);
    assert!(plan.layout_change().is_none());
    let renamed = task("A", "task-project: New");
    for project in ["Old", "new"] {
        let added = task("Unrelated", &format!("task-project: {project}"));
        assert!(
            plan.prepare(vec![renamed.clone(), last.clone(), added], |_| true)
                .is_err()
        );
        assert_eq!(plan.pending().len(), 1);
    }
    let retry = plan
        .prepare(vec![renamed.clone(), last.clone()], |_| true)
        .unwrap();
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].path, last.path);
    plan.applied(&retry[0]);
    let completed = vec![
        renamed,
        task("B", "task-project: New\ntask-status: cancelled"),
    ];
    assert!(plan.prepare(completed, |_| true).unwrap().is_empty());
    let bytes = layout
        .edited(plan.layout_change().unwrap())
        .unwrap()
        .unwrap();
    let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(data["projects"][0]["custom"], 3);
    assert_eq!(data["projects"][0]["name"], "New");
}

#[test]
fn a_link_retry_accepts_the_assigned_id_but_rejects_replaced_or_cyclic_targets() {
    let source_id = "28a6acdb-9f22-4bdb-b7a5-38b7620c4461";
    let target_id = "bdda1a37-9f76-46cb-8847-216758bba1d9";
    let source = task("Release", &format!("obim-task-id: {source_id}"));
    let selected = Prerequisite {
        id: target_id.parse().unwrap(),
        task: task("Review", "task-project: Team"),
    };
    let allowed = |notes: &[Arc<TaskNote>]| {
        selected
            .check(&Dependencies::new(notes), notes, Some(&source))
            .is_ok()
    };
    assert!(allowed(std::slice::from_ref(&selected.task)));
    let assigned = task(
        "Review",
        &format!("obim-task-id: {target_id}\ntask-project: Team"),
    );
    assert!(allowed(std::slice::from_ref(&assigned)));
    assert!(!allowed(&[]));
    assert!(!allowed(&[task("Review", "task-project: Changed")]));
    assert!(!allowed(&[task(
        "Review",
        &format!("obim-task-id: {target_id}\ntask-status: done")
    )]));
    assert!(!allowed(&[
        assigned,
        task("Copy", &format!("obim-task-id: {target_id}"))
    ]));
    assert!(!allowed(&[task(
        "Review",
        &format!("obim-task-id: {target_id}\ntask-depends-on: {source_id}")
    )]));
}

#[test]
fn no_op_drops_keep_hidden_slots_and_stale_or_ambiguous_orders_are_declined() {
    let a = task("A", "task-project: Inbox");
    let b = task("B", "task-project: Inbox");
    let hidden = task("Hidden", "task-project: Other");
    let layout = Layout::default();
    let mut prefs = Preferences {
        project: "Inbox".into(),
        ..Default::default()
    };
    let view = Projection::build(
        vec![a.clone(), hidden.clone(), b.clone()],
        &layout,
        &mut prefs,
        note::date("2028-02-29").unwrap(),
    );
    assert!(!view.can_move(&a, Stage::Backlog, Insertion::Before(&a.path)));
    assert!(!view.can_move(&a, Stage::Backlog, Insertion::Before(&b.path)));
    assert!(view.can_move(&a, Stage::Backlog, Insertion::Last));
    assert!(!view.can_move(
        &task("A", "task-priority: high"),
        Stage::Doing,
        Insertion::First
    ));
    let created = task("A 1", "task-project: Inbox");
    let added = view
        .new_task_placement(&layout)
        .unwrap()
        .first(&created)
        .unwrap();
    assert_eq!(
        added.next,
        [
            created.path.clone(),
            a.path.clone(),
            hidden.path.clone(),
            b.path.clone()
        ]
    );
    let bad = Projection::workspace(vec![a.clone(), a.clone(), b], &layout);
    assert!(
        bad.order_edit(&layout, &a, "Inbox", Stage::Backlog, Insertion::Last)
            .is_none()
    );
}
