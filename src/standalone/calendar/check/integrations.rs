//! Drive the Settings surface without opening the inspector. This exercises
//! catalog-only permission checks and the shared preferences of both routes.
use super::*;

fn check_picker(h: &mut Check, picker: Picker) -> Bounds<Pixels> {
    let button = h.update(|app, w, _| {
        assert!(app.calendar.picker_open(picker));
        assert!(app.calendar.focus.is_focused(w));
        let label = CalendarSetting::Pick(picker).label();
        app.calendar
            .popover
            .rect(&label.into())
            .expect("visible Settings trigger")
    });
    let menu = popover_bounds(h);
    assert!(menu.top() >= button.bottom() || menu.bottom() <= button.top());
    if button.right() - menu.size.width >= px(8.) {
        assert_eq!(menu.right(), button.right());
    } else {
        // The narrow Settings fixture stacks the trigger at the left.
        assert_eq!(menu.left(), button.left());
    }
    button
}

pub(super) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let store = explorer::Store::at(&dir.path().join("Preferences"));
    let provider = Arc::new(Fake::default());
    let mut h = Check::new(output.clone(), 1160., 800.);
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Plan.md"), "Clear skies").unwrap();
    h.choose(&root);
    h.row("Plan.md");
    h.update(|app, _, _| {
        app.explorer.store = store.clone();
        app.calendar.provider = Arc::new(Apple(provider.clone()));
    });
    h.key("cmd-,");
    h.key("alt-down");
    h.key("alt-down");
    let parent = h.update(|app, _, _| {
        assert!(app.integrations_open() && !app.calendar.enabled());
        app.provider_settings_id().unwrap()
    });
    assert!(provider.requests.lock().unwrap().is_empty());
    *provider.fail_catalog.lock().unwrap() = true;
    h.key("enter");
    h.draw();
    h.update(|app, w, cx| {
        assert_eq!(app.calendar.data.status, Access::Unchecked);
        let rows = app.calendar.integration_rows();
        assert!(
            rows.iter()
                .any(|(s, _, enabled)| *s == CalendarSetting::Retry && *enabled)
        );
        assert!(!rows.iter().any(|(s, _, _)| *s == CalendarSetting::Connect));
        // A stale Connect click must not prompt when a passive read failed.
        app.change_calendar_setting(CalendarSetting::Connect, w, cx);
        assert!(!app.calendar.connecting);
    });
    h.capture("integrations-access-unknown.png");
    h.key("down");
    h.key("enter");
    h.draw();
    h.update(|app, _, _| {
        assert!(app.calendar.enabled());
        assert_eq!(app.calendar.data.status, Access::NotDetermined);
        assert!(app.calendar.watch.is_none());
    });
    // Retry became Connect. The user must deliberately select it.
    h.key("enter");
    h.draw();
    assert_eq!(provider.requests.lock().unwrap().len(), 2);
    assert!(!*provider.granted.lock().unwrap());
    h.capture("integrations-permission.png");
    h.key("home");
    h.key("down");
    h.key("enter");
    h.draw();
    h.update(|app, _, _| {
        assert_eq!(app.calendar.data.status, Access::Authorized);
        assert_eq!(app.calendar.data.calendars.len(), 3);
        assert!(app.calendar.watch.is_none());
    });
    h.key("home");
    h.key("down");
    h.key("enter");
    h.update(|app, _, _| assert!(app.calendar.picker_open(Picker::Visible)));
    h.key("end");
    h.key("space");
    h.update(|app, _, _| {
        assert!(!app.calendar.prefs.visible("work"));
        assert!(app.calendar.prefs.visible("holidays"));
        assert_eq!(app.calendar.picker_label(Picker::Visible), "2 selected");
    });
    #[cfg(test)]
    h.update(|app, _, cx| {
        let (label, _, detail, _, _) = app.selected_command_details(cx).unwrap();
        assert_eq!(label, "Visible calendars");
        assert_eq!(detail, "Home, Holidays");
    });
    h.capture("integrations-calendars.png");
    let button = check_picker(&mut h, Picker::Visible);
    // Toggle the same button shut without dismissing the parent sheet.
    click(&mut h, button);
    h.update(|app, _, _| {
        assert!(!app.calendar.modal());
        assert_eq!(app.provider_settings_id(), Some(parent));
    });
    click(&mut h, button);
    check_picker(&mut h, Picker::Visible);
    h.key("escape");
    h.update(|app, _, _| assert_eq!(app.provider_settings_id(), Some(parent)));
    h.key("down");
    h.key("enter");
    h.key("down");
    h.key("enter");
    h.update(|app, _, _| {
        assert!(!app.calendar.prefs.show_month_dots);
        assert!(app.calendar.prefs.allow_editing);
        assert!(app.calendar.destination().is_none());
        assert!(
            app.calendar
                .integration_rows()
                .iter()
                .any(|(setting, hint, _)| {
                    *setting == CalendarSetting::Pick(Picker::Destination)
                        && hint.contains("Observatory is hidden")
                })
        );
    });
    h.key("down");
    h.capture("integrations-default-hidden.png");
    h.key("enter");
    h.update(|app, _, _| assert!(app.calendar.picker_open(Picker::Destination)));
    h.key("end");
    h.capture("integrations-destination.png");
    check_picker(&mut h, Picker::Destination);
    let home = h.update(|app, _, cx| {
        let home = Arc::make_mut(&mut app.calendar.data).calendars.remove(0);
        assert_eq!(home.id, "home");
        cx.notify();
        home
    });
    h.draw();
    h.key("enter");
    h.update(|app, _, cx| {
        // The row for Home vanished. Do not select Apple default instead.
        assert!(app.calendar.picker_open(Picker::Destination));
        assert!(app.calendar.prefs.default_calendar_id.is_none());
        Arc::make_mut(&mut app.calendar.data).calendars.push(home);
        cx.notify();
    });
    h.draw();
    h.key("end");
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(!app.calendar.modal());
        assert_eq!(app.calendar.destination().as_deref(), Some("home"));
        assert_eq!(app.provider_settings_id(), Some(parent));
        app.reminders.preview_paused_list(true);
        app.tasks.linked_reminders = true;
        app.refresh_provider_settings(cx);
    });
    h.draw();
    h.key("home");
    h.capture("integrations-connected.png");
    h.key("escape");
    h.update(|app, w, cx| {
        assert!(app.editor.read(cx).has_focus(w));
        assert!(app.calendar.data.calendars.is_empty());
        assert!(app.calendar.key.is_none());
    });
    {
        let requests = provider.requests.lock().unwrap();
        let types: Vec<_> = requests
            .iter()
            .map(|r| r["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["calendars", "calendars", "connect", "calendars"]);
    }

    let mut narrow = Check::new(output, 390., 600.);
    narrow.choose(&root);
    narrow.update(|app, _, cx| {
        app.explorer.store = store.clone();
        app.calendar.load(&store);
        app.calendar.provider = Arc::new(Apple(provider.clone()));
        app.appearance(Some(true), cx);
    });
    narrow.key("cmd-,");
    narrow.key("alt-down");
    narrow.key("alt-down");
    narrow.draw();
    narrow.update(|app, _, _| {
        assert_eq!(app.calendar.destination().as_deref(), Some("home"));
        assert!(!app.calendar.prefs.show_month_dots);
    });
    narrow.capture("integrations-connected-compact.png");
    narrow.key("down");
    narrow.key("enter");
    narrow.capture("integrations-calendars-compact.png");
    check_picker(&mut narrow, Picker::Visible);
    *provider.granted.lock().unwrap() = false;
    narrow.update(|app, _, cx| app.refresh_calendar(cx));
    narrow.draw();
    narrow.draw();
    narrow.update(|app, _, _| {
        assert!(app.calendar.data.calendars.is_empty());
        assert_eq!(app.calendar.data.status, Access::NotDetermined);
    });
    for key in ["down", "enter", "space"] {
        narrow.key(key);
        narrow.update(|app, _, _| {
            assert!(app.calendar.picker_open(Picker::Visible));
            assert!(!app.calendar.prefs.visible("work"));
        });
    }
    narrow.capture("integrations-calendars-revoked.png");
    narrow.key("escape");
    // A refresh replaced Visible calendars with Connect. Return alone
    // must not request access now, even after the child panel closes.
    narrow.key("enter");
    narrow.draw();
    assert!(!*provider.granted.lock().unwrap());
    narrow.key("home");
    narrow.key("enter");
    narrow.update(|app, _, _| {
        assert!(!app.calendar.enabled());
        assert!(!app.calendar.modal() && app.integrations_open());
        assert!(app.calendar.key.is_none() && app.calendar.watch.is_none());
    });
    let requests = provider.requests.lock().unwrap();
    assert_eq!(
        requests.iter().filter(|r| r["type"] == "connect").count(),
        1
    );
    assert!(
        requests
            .iter()
            .all(|r| matches!(r["type"].as_str(), Some("calendars" | "connect")))
    );
}
