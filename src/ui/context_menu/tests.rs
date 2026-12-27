use super::{ContextMenu, Decision, MenuItem};
use gpui::{KeyDownEvent, Keystroke, Point};

fn key(key: &'static str) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke::parse(key).unwrap(),
        is_held: false,
        prefer_character_input: false,
    }
}

fn menu() -> ContextMenu<usize> {
    use MenuItem as I;
    ContextMenu::new(
        "Commands",
        Point::default(),
        vec![
            I::action("Disabled", 0).disabled(true),
            I::action("Open", 1),
            I::separator(),
            I::message("Unavailable"),
            I::submenu("Empty", vec![]),
            I::submenu(
                "Choose",
                vec![
                    I::action("Disabled", 2).disabled(true),
                    I::action("First", 3).checked(true),
                    I::submenu(
                        "Colors",
                        vec![
                            I::action("Red", 4).radio(false).color(0xff0000),
                            I::action("Blue", 5).radio(true).color(0x0000ff),
                        ],
                    ),
                ],
            ),
            I::separator(),
            I::action("Remove", 6).danger(),
        ],
    )
}

#[test]
fn enabled_commands_wrap_and_skip_separators_empty_submenus_and_disabled_items() {
    let mut m = menu();
    assert_eq!(m.levels[0].selected, Some(1));
    for (name, selected) in [
        ("up", 7),
        ("down", 1),
        ("down", 5),
        ("down", 7),
        ("home", 1),
        ("end", 7),
        ("up", 5),
        ("up", 1),
    ] {
        assert!(matches!(m.navigate(&key(name)), Decision::Stay));
        assert_eq!(m.levels[0].selected, Some(selected));
    }
    for i in [0, 2, 3, 4] {
        assert!(matches!(m.activate(0, i, false), Decision::Stay));
    }
    assert!(matches!(
        m.navigate(&key("enter")),
        Decision::Close(Some(1))
    ));
}

#[test]
fn nested_menus_keep_parent_selections_and_close_one_at_a_time() {
    let mut m = menu();
    for k in ["down", "right", "end", "enter", "end"] {
        m.navigate(&key(k));
    }
    assert_eq!(m.levels.len(), 3);
    assert!(matches!(
        m.navigate(&key("space")),
        Decision::Close(Some(5))
    ));
    assert!(matches!(m.navigate(&key("escape")), Decision::Stay));
    assert_eq!(m.levels.len(), 2);
    assert_eq!(m.levels[1].selected, Some(2));
    m.navigate(&key("left"));
    assert_eq!(m.levels[0].selected, Some(5));
    assert_eq!(m.levels.len(), 1);
    assert!(matches!(m.navigate(&key("escape")), Decision::Close(None)));
}

#[test]
fn hover_opens_children_without_firing_leaf_actions_and_no_op_rows_never_execute() {
    let mut m = menu();
    m.hover(0, 5);
    assert_eq!(m.levels.len(), 2);
    assert_eq!(m.levels[1].selected, None);
    m.navigate(&key("right"));
    assert_eq!(m.levels[1].selected, Some(1));
    m.hover(1, 2);
    m.hover(2, 0);
    assert!(matches!(
        m.navigate(&key("enter")),
        Decision::Close(Some(4))
    ));
    m.hover(0, 0);
    assert_eq!(m.levels.len(), 1);
    assert!(matches!(m.navigate(&key("enter")), Decision::Stay));
    m.navigate(&key("up"));
    assert_eq!(m.levels[0].selected, Some(7));
    let held = KeyDownEvent {
        is_held: true,
        ..key("enter")
    };
    assert!(matches!(m.navigate(&held), Decision::Stay));
    assert!(matches!(m.navigate(&key("tab")), Decision::Close(None)));
}

#[test]
fn empty_and_all_disabled_menus_are_safe_to_navigate() {
    for rows in [vec![], vec![MenuItem::<usize>::message("No matches")]] {
        let mut m = ContextMenu::new("Empty", Point::default(), rows);
        for k in ["home", "end", "up", "down", "right", "enter", "space"] {
            assert!(matches!(m.navigate(&key(k)), Decision::Stay));
        }
        assert!(matches!(m.navigate(&key("escape")), Decision::Close(None)));
    }
}

#[test]
fn only_completions_pass_typing_through_and_accept_tab() {
    let mut m = menu();
    assert!(matches!(m.navigate(&key("x")), Decision::Stay));
    let mut picker = m.picker();
    assert!(matches!(picker.navigate(&key("x")), Decision::PassThrough));
    assert!(matches!(
        picker.navigate(&key("tab")),
        Decision::Close(Some(1))
    ));
    let mut refreshed = ContextMenu::new(
        "Next",
        Point::default(),
        vec![MenuItem::action("Other", 2), MenuItem::action("Open", 1)],
    )
    .picker();
    refreshed.retain_selection(&picker);
    assert_eq!(refreshed.levels[0].selected, Some(1));
}

#[test]
fn heading_is_skipped_and_matching_titles_retain_the_correct_path() {
    fn choose(a: &str, b: &str) -> ContextMenu<usize> {
        ContextMenu::new(
            "Open tabs",
            Point::default(),
            vec![
                MenuItem::heading("Open tabs"),
                MenuItem::action("Atlas", 1).detail(a.to_owned()),
                MenuItem::action("Atlas", 2).detail(b.to_owned()),
                MenuItem::action("Current file options", 3).compact_label("File options"),
            ],
        )
    }
    let mut before = choose("A/Atlas.md", "B/Atlas.md");
    assert_eq!(before.levels[0].selected, Some(1));
    before.navigate(&key("down"));
    let mut after = choose("B/Atlas.md", "A/Atlas.md");
    after.retain_selection(&before);
    assert_eq!(after.levels[0].selected, Some(1));
    assert_eq!(after.items[1].full_label().as_ref(), "Atlas, B/Atlas.md");
    assert_eq!(after.items[3].full_label().as_ref(), "Current file options");
    assert!(matches!(
        after.navigate(&key("enter")),
        Decision::Close(Some(1))
    ));
}

#[test]
fn suggestion_refresh_tracks_the_file_extension_even_with_the_same_title_and_folder() {
    fn suggestions(a: &'static str, b: &'static str) -> ContextMenu<usize> {
        ContextMenu::new(
            "Links",
            Point::default(),
            vec![
                MenuItem::action("Atlas", 1)
                    .detail("Maps")
                    .suggestion(a, Some("Note")),
                MenuItem::action("Atlas", 2)
                    .detail("Maps")
                    .suggestion(b, Some("Note")),
            ],
        )
        .picker()
        .picker_query("at", Some("Type # to find a section"))
    }
    let mut before = suggestions("md", "MD");
    before.navigate(&key("down"));
    let mut after = suggestions("MD", "md");
    after.retain_selection(&before);
    assert_eq!(after.levels[0].selected, Some(0));
    assert!(matches!(
        after.navigate(&key("tab")),
        Decision::Close(Some(1))
    ));
}
