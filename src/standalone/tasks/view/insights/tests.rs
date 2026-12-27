use super::{
    Bucket, Due, DueBucket, Insights, Layout, Preferences, Projection, Review, Row, Target,
    TaskNote, TaskPanel, note,
};
use std::{path::Path, sync::Arc, time::SystemTime};

fn task(name: &str, fields: &str) -> Arc<TaskNote> {
    let source = format!("---\ntype: task\n{fields}\n---\n");
    Arc::new(
        note::parse(
            Path::new(&format!("{name}.md")).into(),
            &source,
            SystemTime::UNIX_EPOCH,
        )
        .unwrap(),
    )
}

fn paths(insights: &Insights, group: Bucket) -> Vec<&str> {
    insights
        .rows
        .iter()
        .skip_while(|row| !matches!(row, Row::Heading(bucket, _) if *bucket == group))
        .skip(1)
        .map_while(|row| match row {
            Row::Task(task) => task.path.to_str(),
            _ => None,
        })
        .collect()
}

#[test]
fn agenda_partitions_civil_days_once_and_keeps_dated_blockers_by_deadline() {
    let today = note::date("2024-02-29").unwrap();
    let notes = vec![
        task("Yesterday", "task-due: 2024-02-28"),
        task("Today", "task-due: 2024-02-29"),
        task("Later", "task-due: 2024-03-08"),
        task("Seven", "task-due: 2024-03-07\ntask-blocked-by: Approval"),
        task("Six", "task-due: 2024-03-06"),
        task("Closed", "task-due: 2024-02-29\ntask-status: done"),
    ];
    let layout = Layout::default();
    let view = Projection::workspace(notes, &layout);
    let mut list = Insights::default();
    list.refresh(&view, &layout, TaskPanel::Agenda, today);
    let due = |bucket| paths(&list, Bucket::Due(bucket));
    assert_eq!(due(DueBucket::Overdue), ["Yesterday.md"]);
    assert_eq!(due(DueBucket::Today), ["Today.md"]);
    assert_eq!(due(DueBucket::Week), ["Six.md", "Seven.md"]);
    assert_eq!(due(DueBucket::Later), ["Later.md"]);
    assert!(
        !list
            .rows
            .iter()
            .any(|row| matches!(row, Row::Heading(Bucket::Blocked, _)))
    );
    assert_eq!(view.calendar_counts[&today], 1);
    list.refresh(&view, &layout, TaskPanel::Agenda, today.succ_opt().unwrap());
    assert_eq!(
        paths(&list, Bucket::Due(DueBucket::Week)),
        ["Six.md", "Seven.md", "Later.md"]
    );
}

#[test]
fn review_filters_cross_dates_but_never_narrow_calendar_or_pinned() {
    let today = note::date("2026-12-28").unwrap();
    let layout = Layout::decode(Some(br#"{"projects":[],"pinnedTasks":["Next.md"]}"#)).unwrap();
    let view = Projection::workspace(
        vec![
            task("Next", "task-due: 2026-12-28"),
            task("Overdue", "task-due: 2026-12-22\ntask-blocked-by: Review"),
            task("Any", "task-priority: high"),
            task("Wait", "task-blocked-by: Tests"),
            task("Broken", "task-due: 2026-12-29\ntask-blocked-by: [Tests]"),
            task("Done", "task-blocked-by: Review\ntask-status: done"),
        ],
        &layout,
    );
    let mut list = Insights::default();
    for (review, expected) in [
        (Review::Ready, ["Next.md", "Any.md"]),
        (Review::Undated, ["Any.md", "Wait.md"]),
        (Review::Blocked, ["Overdue.md", "Wait.md"]),
    ] {
        list.review = review;
        list.refresh(&view, &layout, TaskPanel::Agenda, today);
        let tasks = list
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Task(task) => task.path.to_str(),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(tasks, expected);
    }
    list.refresh(&view, &layout, TaskPanel::Pinned, today);
    assert_eq!(paths(&list, Bucket::Pinned), ["Next.md"]);
    assert_eq!(view.calendar_counts.len(), 3);
}

#[test]
fn undated_review_includes_hidden_projects_and_sorts_without_rewriting_manual_order() {
    let today = note::date("2026-12-28").unwrap();
    let layout = Layout::decode(Some(
        br#"{"projects":[{"name":"Private","colorId":"amber","hidden":true}],"taskOrder":["Z.md","A.md"],"pinnedTasks":["Waiting.md"]}"#,
    ))
    .unwrap();
    let notes = vec![
        task(
            "A",
            "task-title: Ship\ntask-priority: high\ntask-stage: doing",
        ),
        task("Review", "task-priority: high\ntask-stage: review"),
        task(
            "Z",
            "task-title: Ship\ntask-project: Private\ntask-priority: high\ntask-stage: doing",
        ),
        task("Backlog", "task-priority: high"),
        task("Unranked", "task-stage: doing"),
        task("Low", "task-priority: low"),
        task("Waiting", "task-priority: high\ntask-blocked-by: Contract"),
        task("Dropped", "task-status: cancelled"),
        task("Closed", "task-status: done"),
    ];
    let mut prefs = Preferences::default();
    prefs.filters.due = Due::Today;
    let mut view = Projection::build(notes, &layout, &mut prefs, today);
    assert!(view.groups.iter().all(|group| group.tasks.is_empty()));
    assert!(view.calendar_counts.is_empty());
    let mut list = Insights::default();
    list.refresh(&view, &layout, TaskPanel::Agenda, today);
    assert_eq!(paths(&list, Bucket::Undated), ["Z.md", "A.md", "Review.md"]);
    assert_eq!(paths(&list, Bucket::Blocked), ["Waiting.md"]);
    assert!(
        list.rows
            .iter()
            .any(|row| matches!(row, Row::More(Bucket::Undated, 6)))
    );
    list.expanded.insert(Bucket::Undated);
    list.refresh(&view, &layout, TaskPanel::Agenda, today);
    assert_eq!(
        paths(&list, Bucket::Undated),
        [
            "Z.md",
            "A.md",
            "Review.md",
            "Backlog.md",
            "Low.md",
            "Unranked.md"
        ]
    );
    list.refresh(&view, &layout, TaskPanel::Pinned, today);
    assert_eq!(paths(&list, Bucket::Pinned), ["Waiting.md"]);
    list.cursor = Some(Target::Task(Path::new("Waiting.md").into()));
    view.ordered.retain(|task| task.fields.blocked_by.is_none());
    list.refresh(&view, &layout, TaskPanel::Pinned, today);
    assert!(list.cursor.is_none());
    assert_eq!(prefs.filters.due, Due::Today);
}
