use super::super::note::{date, parse};
use super::*;
use serde_json::{Value, json};
use std::time::SystemTime;
use uuid::Uuid;

fn sample(title: &str, fields: &str) -> Arc<TaskNote> {
    let source = format!("---\ntype: task\n{fields}\n---\nBody\n- [ ] Follow up\n");
    Arc::new(
        parse(
            Path::new(&format!("{title}.md")).into(),
            &source,
            SystemTime::UNIX_EPOCH,
        )
        .unwrap(),
    )
}

fn layout(config: Value) -> Layout {
    Layout::decode(Some(&serde_json::to_vec(&config).unwrap())).unwrap()
}

fn project(notes: &[Arc<TaskNote>], layout: &Layout, prefs: &mut Preferences) -> Projection {
    Projection::build(notes.to_vec(), layout, prefs, date("2024-02-29").unwrap())
}

fn titles(group: &Group) -> Vec<&str> {
    group
        .tasks
        .iter()
        .map(|t| t.fields.title.as_str())
        .collect()
}

#[test]
fn dependency_resolution_follows_unique_healthy_completion_across_projects() {
    let id = Uuid::new_v4();
    let source = sample("Ship", &format!("task-stage: doing\ntask-depends-on: {id}"));
    let prerequisite = |path: &str, status: &str| {
        sample(
            path,
            &format!("obim-task-id: {id}\ntask-project: Other\ntask-status: {status}"),
        )
    };
    let missing = Dependencies::new(std::slice::from_ref(&source));
    assert!(missing.blocked(&source));
    assert!(!missing.satisfied(id));
    assert!(!missing.ambiguous(id));
    for status in ["open", "cancelled", "done\ntask-due: broken"] {
        let index = Dependencies::new(&[source.clone(), prerequisite("Review", status)]);
        assert!(index.blocked(&source), "{status}");
        assert!(!index.ready(&source));
    }
    let done = prerequisite("Renamed", "done");
    let view = project(
        &[source.clone(), done.clone()],
        &Layout::default(),
        &mut Preferences::default(),
    );
    assert_eq!(titles(&view.groups[1]), ["Ship"]);
    assert!(view.groups[3].tasks.is_empty());
    assert!(view.dependencies.ready(&source));
    assert!(view.dependencies.satisfied(id));
    assert_eq!(view.dependencies.get(id).unwrap().path, done.path);
    assert_eq!(view.dependencies.dependents(&done)[0].path, source.path);
    let duplicate =
        Dependencies::new(&[source.clone(), done.clone(), prerequisite("Copy", "done")]);
    assert!(duplicate.ambiguous(id));
    assert!(duplicate.get(id).is_none());
    assert!(duplicate.blocked(&source));
    assert!(duplicate.dependents(&done).is_empty());
    assert_eq!(source.status, Status::Open);
    assert_eq!(source.fields.stage, Stage::Doing);
}

#[test]
fn dependency_links_require_every_target_and_keep_manual_reasons_independent() {
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let links = format!("task-depends-on: [{a}, {b}]");
    let source = sample("Release", &links);
    let manual = sample("QA", &format!("{links}\ntask-blocked-by: Vendor sign-off"));
    let first = sample("A", &format!("obim-task-id: {a}\ntask-status: done"));
    let second = sample("B", &format!("obim-task-id: {b}\ntask-status: done"));
    let partial = Dependencies::new(&[manual.clone(), first.clone(), source.clone()]);
    assert!(partial.blocked(&source));
    let all = Dependencies::new(&[manual.clone(), first.clone(), source.clone(), second]);
    assert!(all.ready(&source));
    assert!(all.blocked(&manual));
    assert!(!all.ready(&sample("Invalid", "task-due: broken")));
    assert_eq!(
        all.dependents(&first)
            .iter()
            .map(|task| task.fields.title.as_str())
            .collect::<Vec<_>>(),
        ["QA", "Release"]
    );
}

#[test]
fn dependency_cycle_checks_handle_unassigned_ids_chains_and_existing_loops() {
    let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let link = |name, id, target| {
        sample(
            name,
            &format!("obim-task-id: {id}\ntask-depends-on: {target}"),
        )
    };
    let start = sample("Start", &format!("obim-task-id: {a}"));
    let middle = link("Middle", b, a);
    let end = link("End", c, b);
    let index = Dependencies::new(&[start.clone(), middle.clone(), end.clone()]);
    assert!(index.would_cycle(&start, &end));
    assert!(!index.would_cycle(&end, &start));
    let plain = sample("Plain", "");
    assert!(index.would_cycle(&plain, &plain));
    assert!(!index.would_cycle(&plain, &end));
    let cycle = Dependencies::new(&[start.clone(), link("Middle", b, c), end.clone()]);
    assert!(!cycle.would_cycle(&start, &end));
}

#[test]
fn configured_and_discovered_projects_are_deduplicated_and_keep_inbox_first() {
    let config = layout(json!({"projects":[
        {"name":" Hidden  Board ","hidden":true,"colorId":"blue"},
        {"name":"Empty","colorId":"violet"},{"name":"EMPTY","colorId":"gray"}
    ]}));
    let tasks = [
        sample("A", "task-project: Hidden Board"),
        sample("B", "task-project: hidden board"),
        sample("C", "task-project: Fieldwork"),
        sample("D", "task-project: iNbOx"),
    ];
    let mut prefs = Preferences {
        project: "hidden board".into(),
        ..Default::default()
    };
    let view = project(&tasks, &config, &mut prefs);
    assert_eq!(
        view.projects
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["iNbOx", "Hidden Board", "Empty", "Fieldwork"]
    );
    assert_eq!(prefs.project, "iNbOx");
    assert_eq!(titles(&view.groups[0]), ["D"]);
    assert_eq!(view.ordered.len(), tasks.len());
}

#[test]
fn workflow_keeps_closed_dates_and_last_stage_independent() {
    let tasks = [
        sample("A", "task-stage: doing"),
        sample(
            "B",
            "task-stage: review\ntask-status: done\ntask-closed: 2024-02-29",
        ),
        sample("C", "task-status: done\ntask-closed: 2024-02-22"),
        sample("D", "task-status: done"),
        sample("E", "task-status: cancelled"),
        sample("F", "task-status: done\ntask-closed: 2024-02-23"),
    ];
    let mut prefs = Preferences {
        hide_days: 7,
        ..Default::default()
    };
    let view = project(&tasks, &Layout::default(), &mut prefs);
    assert_eq!(titles(&view.groups[1]), ["A"]);
    assert!(view.groups[2].tasks.is_empty());
    assert_eq!(titles(&view.groups[3]), ["B", "F", "D"]);
    assert_eq!(view.groups[3].tasks[0].fields.stage, Stage::Review);
}

#[test]
fn board_keeps_pins_first_and_filters_due_dates_without_showing_cancelled_tasks() {
    let tasks = [
        sample("Yesterday", "task-due: 2024-02-28"),
        sample("Today", "task-due: 2024-02-29"),
        sample("Next", "task-due: 2024-03-07"),
        sample("Later", "task-due: 2024-03-08"),
        sample("Anytime", ""),
        sample("Pinned", "task-due: 2024-02-29"),
        sample("Cancelled", "task-status: cancelled"),
        sample("Done", "task-status: done\ntask-due: 2024-02-29"),
    ];
    let config = layout(json!({"projects":[],"pinnedTasks":["Pinned.md","Done.md"]}));
    let mut prefs = Preferences::default();
    let view = project(&tasks, &config, &mut prefs);
    assert_eq!(
        view.groups.iter().flat_map(titles).collect::<Vec<_>>(),
        [
            "Pinned",
            "Yesterday",
            "Today",
            "Next",
            "Later",
            "Anytime",
            "Done"
        ]
    );
    assert_eq!(view.ordered.len(), tasks.len());
    prefs.filters.due = Due::Week;
    let week = project(&tasks, &config, &mut prefs);
    assert_eq!(
        week.groups.iter().flat_map(titles).collect::<Vec<_>>(),
        ["Pinned", "Today", "Next", "Done"]
    );
}

#[test]
fn saved_week_covers_today_and_seven_following_civil_days_across_boundaries() {
    use DueBucket::*;
    let saved: Filters = serde_json::from_value(json!({"due":"Week"})).unwrap();
    assert_eq!(saved.due.label(), "Today + next 7 days");
    assert_eq!(serde_json::to_value(&saved).unwrap()["due"], "Week");
    for start in ["2024-02-23", "2024-02-29", "2026-12-26"] {
        let today = date(start).unwrap();
        for (offset, expected, included) in [
            (-1, Overdue, false),
            (0, Today, true),
            (1, Week, true),
            (6, Week, true),
            (7, Week, true),
            (8, Later, false),
        ] {
            let due = today + chrono::TimeDelta::days(offset);
            let task = sample("Ship", &format!("task-due: {due}"));
            assert_eq!(DueBucket::for_day(due, today), expected);
            assert_eq!(saved.matches(&task, today), included, "{today} -> {due}");
        }
        assert!(!saved.matches(&sample("No deadline", ""), today));
    }
}

#[test]
fn midnight_and_travel_reclassify_deadlines_without_changing_the_due_day() {
    use super::super::day_check;
    use chrono::{DateTime, FixedOffset};
    use std::time::Duration;

    let late = DateTime::parse_from_rfc3339("2024-02-29T23:59:59.600-11:00").unwrap();
    let moved = late.with_timezone(&FixedOffset::east_opt(2 * 3600).unwrap());
    let midnight = late + chrono::TimeDelta::milliseconds(400);
    let due = date("2024-03-01").unwrap();
    let (here, delay) = day_check(late);
    assert_eq!(delay, Duration::from_millis(400));
    assert_eq!(DueBucket::for_day(due, here), DueBucket::Week);
    for now in [midnight, moved] {
        let (there, delay) = day_check(now);
        assert_eq!(there, due);
        assert_eq!(delay, Duration::from_secs(60));
        assert_eq!(DueBucket::for_day(due, there), DueBucket::Today);
    }
}

#[test]
fn filters_intersect_properties_while_values_are_alternatives() {
    let tasks = [
        sample(
            "A",
            "task-due: 2024-02-29\ntags: [Scope, Blue]\ntask-priority: urgent\nowner: Me",
        ),
        sample(
            "B",
            "task-due: 2024-02-29\ntags: [scope]\ntask-priority: high",
        ),
        sample("C", "task-due: 2024-02-29\ntask-priority: low\nowner: You"),
    ];
    let mut prefs = Preferences {
        filters: Filters {
            due: Due::Today,
            search: "fOLLow UP".into(),
            priority: vec![Some(Priority::High), None],
            tags: vec!["scope".into(), "Orange".into()],
            property: Some(("owner".into(), true)),
        },
        ..Default::default()
    };
    assert!(!prefs.manual());
    assert_eq!(
        titles(&project(&tasks, &Layout::default(), &mut prefs).groups[0]),
        ["A"]
    );
    prefs.filters.property = Some(("owner".into(), false));
    assert_eq!(
        titles(&project(&tasks, &Layout::default(), &mut prefs).groups[0]),
        ["B"]
    );
    prefs.filters = Filters {
        tags: vec![String::new()],
        ..Default::default()
    };
    assert_eq!(
        titles(&project(&tasks, &Layout::default(), &mut prefs).groups[0]),
        ["C"]
    );
}

#[test]
fn order_sort_and_reverse_keep_pins_first_and_missing_values_last() {
    let tasks = [
        sample("A", "task-priority: low"),
        sample("B", "task-priority: high"),
        sample("C", ""),
        sample("D", ""),
    ];
    let config =
        layout(json!({"projects":[],"taskOrder":["D.md","C.md","A.md"],"pinnedTasks":["C.md"]}));
    let mut prefs = Preferences::default();
    assert_eq!(
        titles(&project(&tasks, &config, &mut prefs).groups[0]),
        ["C", "B", "D", "A"]
    );
    prefs.sorting.select(0, Sort::Priority);
    assert_eq!(
        titles(&project(&tasks, &config, &mut prefs).groups[0]),
        ["C", "B", "A", "D"]
    );
    prefs.sorting.set_order(0, Direction::Descending);
    assert_eq!(
        titles(&project(&tasks, &config, &mut prefs).groups[0]),
        ["C", "A", "B", "D"]
    );
}

#[test]
fn drag_before_a_column_anchor_keeps_unseen_rows_and_detects_a_second_reorder() {
    let tasks = [
        sample("A", ""),
        sample("B", "task-stage: doing"),
        sample("C", "task-project: Other"),
        sample("D", "task-stage: doing"),
    ];
    let config =
        layout(json!({"projects":[],"taskOrder":["A.md","B.md","C.md","D.md","Unavailable.md"]}));
    let view = project(&tasks, &config, &mut Preferences::default());
    let edit = || LayoutChange {
        order: Some(OrderEdit {
            original: config.order.clone(),
            next: view.order_after(
                &tasks[0],
                "Inbox",
                Stage::Doing,
                Insertion::Before(Path::new("D.md")),
            ),
        }),
        ..Default::default()
    };
    let bytes = config.edited(edit()).unwrap().unwrap();
    let next = Layout::decode(Some(&bytes)).unwrap();
    assert_eq!(
        next.raw["taskOrder"],
        json!(["B.md", "C.md", "A.md", "D.md", "Unavailable.md"])
    );
    assert!(next.edited(edit()).is_err());
}

#[test]
fn cancelled_and_unreadable_slots_survive_reordering() {
    let tasks = [
        sample("A", ""),
        sample("Cancelled", "task-status: cancelled"),
        sample("Next", ""),
        sample("Last", ""),
    ];
    let config = layout(
        json!({"projects":[],"taskOrder":["A.md","Missing.md","Cancelled.md","Next.md","Last.md"]}),
    );
    let view = project(&tasks, &config, &mut Preferences::default());
    let change = LayoutChange {
        order: Some(OrderEdit {
            original: config.order.clone(),
            next: view.order_after(
                &tasks[3],
                "Inbox",
                Stage::Backlog,
                Insertion::Before(Path::new("Cancelled.md")),
            ),
        }),
        ..Default::default()
    };
    let next = Layout::decode(config.edited(change).unwrap().as_deref()).unwrap();
    assert_eq!(
        next.raw["taskOrder"],
        json!(["A.md", "Missing.md", "Cancelled.md", "Last.md", "Next.md"])
    );
}

#[test]
fn project_changes_round_trip_unknown_metadata_and_filter_unsafe_paths() {
    let config = layout(
        json!({"projects":[{"name":"Book","colorId":"blue","extra":"remote"}],
        "pinnedTasks":["../bad","/tmp/n","n.md","n.md"],"extra":42}),
    );
    assert_eq!(config.pins.len(), 1);
    let apply = |s: &Layout, p| {
        s.edited(LayoutChange {
            project: Some(p),
            ..Default::default()
        })
    };
    assert!(
        apply(
            &config,
            ProjectEdit::Create {
                name: "book".into(),
                color: COLORS[0].1
            }
        )
        .is_err()
    );
    let mut next = config;
    for edit in [
        ProjectEdit::Color {
            name: "Book".into(),
            color: COLORS[1].1,
        },
        ProjectEdit::Hidden {
            name: "Book".into(),
            hidden: true,
        },
        ProjectEdit::Create {
            name: "New   project".into(),
            color: COLORS[0].1,
        },
    ] {
        next = Layout::decode(apply(&next, edit).unwrap().as_deref()).unwrap();
    }
    assert!(next.projects[0].hidden);
    assert_eq!(next.projects[1].name, "New project");
    assert_eq!(
        next.raw["projects"][0],
        json!({"name":"Book","colorId":"amber","extra":"remote","hidden":true})
    );
    assert_eq!(next.raw["extra"], 42);
}

#[test]
fn retired_views_restore_the_project_columns_and_keep_independent_sidebar_preferences() {
    let tasks = [
        sample("Sky", "task-project: Research\ntask-stage: doing"),
        sample("Other sky", "task-project: Inbox"),
        sample("Sea", "task-project: Research"),
    ];
    for (field, legacy) in [
        ("view", json!("Agenda")),
        ("view", json!("Board")),
        ("view", json!("Calendar")),
        ("view", json!("calendar")),
        ("agenda", json!(true)),
        ("agenda", json!(false)),
    ] {
        let saved = json!({
            (field): legacy,
            "project": "Research",
            "filters": {"search":"sky"},
            "task_panel": "Agenda",
            "calendar_day": "2024-02-29",
            "sort": "Title",
            "collapsed": ["Review"]
        });
        let mut prefs: Preferences = serde_json::from_value(saved).unwrap();
        let view = project(&tasks, &Layout::default(), &mut prefs);
        assert!(view.groups.iter().map(|g| g.stage).eq(Stage::COLUMNS));
        assert_eq!(
            view.groups.iter().flat_map(titles).collect::<Vec<_>>(),
            ["Sky"]
        );
        assert_eq!(prefs.calendar_day, date("2024-02-29"));
        assert_eq!(prefs.task_panel, TaskPanel::Agenda);
        assert_eq!(prefs.project, "Research");
        assert_eq!(prefs.filters.search, "sky");
        assert_eq!(prefs.sorting.rules(), &[Sort::Title.rule()]);
        assert!(prefs.collapsed.contains(&Stage::Review));
        let current = serde_json::to_value(&prefs).unwrap();
        assert!(current.get("view").is_none() && current.get("agenda").is_none());
    }
}

#[test]
fn sidebar_counts_open_tasks_across_projects_independently_of_board_filters() {
    let tasks = [
        sample("A", "task-due: 2024-02-29\ntags: [sky]"),
        sample("B", "task-due: 2024-02-29\ntask-project: Research"),
        sample("C", "task-due: 2024-03-01\ntags: [sky]"),
        sample("D", "task-due: 2024-02-29\ntask-status: done"),
        sample("E", "task-due: 2024-02-29\ntask-status: cancelled"),
        sample("F", ""),
    ];
    let config = layout(json!({
        "projects": [{"name": "Research", "colorId": "blue", "hidden": true}],
        "pinnedTasks": ["B.md"],
        "taskOrder": ["F.md", "C.md", "B.md", "A.md", "D.md", "E.md"]
    }));
    let sidebar = Projection::workspace(tasks.to_vec(), &config);
    assert!(sidebar.groups.is_empty());
    assert_eq!(sidebar.calendar_counts.len(), 2);
    assert_eq!(sidebar.calendar_counts[&date("2024-02-29").unwrap()], 2);
    assert_eq!(sidebar.calendar_counts[&date("2024-03-01").unwrap()], 1);
    let mut prefs = Preferences {
        calendar_day: date("2024-03-02"),
        ..Default::default()
    };
    let board = project(&tasks, &config, &mut prefs);
    assert!(prefs.manual());
    assert!(
        board
            .projects
            .iter()
            .any(|p| p.name == "Research" && p.hidden)
    );
    assert_eq!(titles(&board.groups[0]), ["F", "C", "A"]);
    assert_eq!(board.calendar_counts, sidebar.calendar_counts);
    prefs.filters.tags.push("sky".into());
    let filtered = project(&tasks, &config, &mut prefs);
    assert_eq!(titles(&filtered.groups[0]), ["C", "A"]);
    assert_eq!(filtered.calendar_counts, sidebar.calendar_counts);
    prefs.filters.due = Due::None;
    let empty = project(&tasks, &config, &mut prefs);
    assert_eq!(empty.groups.len(), Stage::COLUMNS.len());
    assert!(empty.groups.iter().all(|group| group.tasks.is_empty()));
    assert_eq!(empty.calendar_counts, sidebar.calendar_counts);
    assert_eq!(empty.ordered.len(), tasks.len());
    assert_eq!(prefs.calendar_day, date("2024-03-02"));
}

#[test]
fn changing_the_due_date_or_closing_a_draft_replaces_its_calendar_marker() {
    let before = sample("Same", "task-due: 2024-02-29");
    let after = sample("Same", "task-due: 2024-03-04");
    let closed = sample("Same", "task-due: 2024-03-04\ntask-status: done");
    let markers = |task| Projection::workspace(vec![task], &Layout::default()).calendar_counts;
    assert_eq!(
        markers(before),
        HashMap::from([(date("2024-02-29").unwrap(), 1)])
    );
    assert_eq!(
        markers(after),
        HashMap::from([(date("2024-03-04").unwrap(), 1)])
    );
    assert!(markers(closed).is_empty());
}

#[test]
fn sort_rules_migrate_old_native_preferences_and_validate_unique_fields() {
    for (field, old) in [
        (Sort::Due, "Due"),
        (Sort::Priority, "Priority"),
        (Sort::Title, "Title"),
        (Sort::Created, "Created"),
        (Sort::Modified, "Modified"),
        (Sort::Tag, "Tag"),
    ] {
        for reverse in [false, true] {
            let prefs: Preferences = serde_json::from_value(json!({
                "sort": old, "reverse":reverse, "filters":{"search":"sky"}, "project":"A"
            }))
            .unwrap();
            let rule = &prefs.sorting.rules()[0];
            assert_eq!(rule.field, field);
            assert_eq!(
                rule.direction,
                if reverse {
                    Direction::Descending
                } else {
                    Direction::Ascending
                }
            );
            let saved = serde_json::to_value(&prefs).unwrap();
            assert!(saved.get("sort").is_none() && saved.get("reverse").is_none());
            assert_eq!(saved["sortRules"][0]["field"], old.to_lowercase());
            let restored: Preferences = serde_json::from_value(saved).unwrap();
            assert_eq!(restored.sorting, prefs.sorting);
            assert_eq!(restored.filters.search, "sky");
            assert_eq!(restored.project, "A");
        }
    }
    for source in [
        json!({"sort":"Manual","reverse":true}),
        json!({"sort":"custom"}),
        json!({"sort":"Due","sortRules":[]}),
    ] {
        assert!(
            serde_json::from_value::<Preferences>(source)
                .unwrap()
                .manual()
        );
    }
    let rule = json!({"field":"due","direction":"descending"});
    assert!(serde_json::from_value::<Preferences>(json!({"sortRules":[rule,rule]})).is_err());
    let mut prefs = Preferences::default();
    for field in Sort::ALL {
        let n = prefs.sorting.rules().len();
        prefs.sorting.select(n, field);
        prefs.sorting.select(n + 1, field);
        assert_eq!(prefs.sorting.rules().len(), n + 1);
        assert!(!prefs.manual());
    }
    let restored: Preferences =
        serde_json::from_value(serde_json::to_value(&prefs).unwrap()).unwrap();
    assert_eq!(restored.sorting, prefs.sorting);
    assert_eq!(restored.sorting.rules()[3].direction, Direction::Descending);
    assert_eq!(restored.sorting.rules()[4].direction, Direction::Descending);
}

#[test]
fn ordered_rules_break_ties_and_preserve_missing_values_pins_and_manual_slots() {
    let tasks = [
        sample(
            "A",
            "task-priority: high\ntask-due: 2024-02-25\ntags: [Sky, blue]",
        ),
        sample(
            "B",
            "task-priority: high\ntask-due: 2024-02-26\ntags: [Beta]",
        ),
        sample("C", "task-priority: low\ntask-due: 2024-02-25"),
        sample(
            "D",
            "task-priority: high\ntask-due: 2024-02-25\ntags: [Sky, alpha]",
        ),
        sample("E", "task-priority: low"),
        sample("Pinned", ""),
    ];
    let config = layout(
        json!({"projects":[],"taskOrder":["D.md","A.md","B.md","C.md","E.md"],"pinnedTasks":["Pinned.md"]}),
    );
    let mut prefs = Preferences::default();
    let order = |prefs: &mut Preferences| {
        let view = project(&tasks, &config, prefs);
        assert_eq!(
            view.ordered
                .iter()
                .map(|t| t.fields.title.as_str())
                .collect::<Vec<_>>(),
            ["Pinned", "D", "A", "B", "C", "E"]
        );
        titles(&view.groups[0])
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    prefs.sorting.select(0, Sort::Due);
    prefs.sorting.select(1, Sort::Priority);
    assert_eq!(order(&mut prefs), ["Pinned", "D", "A", "C", "B", "E"]);
    prefs.sorting.swap(0, 1);
    assert_eq!(order(&mut prefs), ["Pinned", "D", "A", "B", "C", "E"]);
    prefs.sorting.set_order(0, Direction::Descending);
    prefs.sorting.set_order(1, Direction::Descending);
    assert_eq!(order(&mut prefs), ["Pinned", "C", "E", "B", "D", "A"]);
    prefs.sorting.remove(0);
    prefs.sorting.select(0, Sort::Tag);
    assert_eq!(order(&mut prefs), ["Pinned", "B", "D", "A", "C", "E"]);
    prefs.sorting.set_order(0, Direction::Descending);
    prefs.sorting.select(1, Sort::Title);
    assert_eq!(order(&mut prefs), ["Pinned", "A", "D", "B", "C", "E"]);
}

#[test]
fn completed_tasks_keep_their_own_order_when_open_tasks_are_sorted() {
    let tasks = [
        sample("A", "task-due: 2024-02-29"),
        sample("B", "task-due: 2024-02-29"),
        sample("C", "task-status: done\ntask-closed: 2024-02-29"),
        sample("D", "task-status: done\ntask-closed: 2024-02-23"),
        sample("E", "task-status: done"),
    ];
    let mut prefs = Preferences::default();
    prefs.sorting.select(0, Sort::Title);
    prefs.sorting.set_order(0, Direction::Descending);
    let groups = project(&tasks, &Layout::default(), &mut prefs).groups;
    assert_eq!(titles(&groups[0]), ["B", "A"]);
    assert_eq!(titles(&groups[Stage::Done as usize]), ["C", "D", "E"]);
}

#[test]
fn filters_clear_independently_and_saved_names_keep_distinct_identity() {
    let mut prefs = Preferences::default();
    prefs.filters.search = "  \t ".into();
    assert!(prefs.manual());
    prefs.filters.due = Due::Today;
    prefs.filters.tags = vec!["Night   Sky".into()];
    prefs.filters.priority = vec![Some(Priority::High), None];
    prefs.filters.property = Some(("owner".to_owned(), true));
    let note = sample("A", "task-due: 2024-02-29\ntags: [night sky]\nowner: Me");
    assert!(prefs.filters.matches(&note, date("2024-02-29").unwrap()));
    assert_eq!(prefs.filters.chips().len(), 4);
    prefs.filters.toggle_tag("Night sky".into());
    assert!(prefs.filters.tags.is_empty());
    prefs.filters.toggle_tag("NIGHT SKY".into());
    assert!(prefs.filters.has_tag("night   sky"));
    prefs.save_filter("First").unwrap();
    prefs.save_filter("Second").unwrap();
    assert_eq!(prefs.active_filter.as_deref(), Some("Second"));
    prefs.apply_saved(0, false);
    assert_eq!(prefs.active_filter.as_deref(), Some("First"));
    prefs.apply_saved(1, true);
    assert_eq!(prefs.active_filter.as_deref(), Some("First"));
    prefs.apply_saved(0, true);
    assert!(prefs.active_filter.is_none());
    for part in [
        FilterPart::Tags,
        FilterPart::Priority,
        FilterPart::Due,
        FilterPart::Property,
    ] {
        assert!(!prefs.manual());
        prefs.filters.remove(part);
    }
    assert!(prefs.manual());
}

#[test]
fn creation_uses_the_extra_active_slot_and_keeps_cancelled_slots_in_place() {
    let tasks = [
        sample("Cancelled", "task-status: cancelled"),
        sample("Elsewhere", "task-stage: doing"),
        sample("Plan", ""),
        sample("Finished", "task-status: done"),
    ];
    let config = layout(json!({"projects":[],"taskOrder":[
        "Cancelled.md","Elsewhere.md","Plan.md","Finished.md","Missing.md"
    ]}));
    let view = project(&tasks, &config, &mut Preferences::default());
    let created = sample("Added", "");
    let placed = |stage| {
        let change = LayoutChange {
            order: Some(OrderEdit {
                original: config.order.clone(),
                next: view.order_after(&created, "Inbox", stage, Insertion::First),
            }),
            ..Default::default()
        };
        let next = Layout::decode(config.edited(change).unwrap().as_deref()).unwrap();
        next.raw["taskOrder"].clone()
    };
    assert_eq!(
        placed(Stage::Backlog),
        json!([
            "Elsewhere.md",
            "Cancelled.md",
            "Added.md",
            "Plan.md",
            "Finished.md",
            "Missing.md"
        ])
    );
    assert_eq!(
        placed(Stage::Done),
        json!([
            "Elsewhere.md",
            "Cancelled.md",
            "Plan.md",
            "Added.md",
            "Finished.md",
            "Missing.md"
        ])
    );
    assert_eq!(
        placed(Stage::Review),
        json!([
            "Added.md",
            "Cancelled.md",
            "Elsewhere.md",
            "Plan.md",
            "Finished.md",
            "Missing.md"
        ])
    );
}
