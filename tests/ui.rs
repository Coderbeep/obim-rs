//! Exercise the public API from outside the library, including with only
//! the `ui` feature enabled. No window, editor, workspace or extra services.
#![cfg(feature = "ui")]

use obim_native_editor::ui::prelude::{
    ActionExt, Button, NaiveDate, Palette,
    accesskit::{Action, Node, Role, Toggled},
    gpui::{Bounds, Element, WindowAppearance, point, size},
};
use obim_native_editor::ui::{
    self,
    context_menu::{ContextMenu, MenuItem},
    date_picker, icons, metrics,
    zoom::{self, px},
};

fn node(element: &impl Element) -> Node {
    let mut node = Node::new(element.a11y_role().expect("missing control role"));
    element.write_a11y_info(&mut node);
    node
}

#[test]
fn explicit_preference_overrides_both_platform_appearances() {
    use WindowAppearance::*;
    for (appearance, dark) in [
        (Light, false),
        (VibrantLight, false),
        (Dark, true),
        (VibrantDark, true),
    ] {
        let p = Palette::resolve(None, appearance);
        assert_eq!(p.dark(), dark);
        assert_eq!(p.document().dark, dark);
        assert_eq!(Palette::resolve(Some(true), appearance), Palette::DARK);
        assert_eq!(Palette::resolve(Some(false), appearance), Palette::LIGHT);
    }
    // A caller can override a role without accidentally changing modes.
    let mut p = Palette::LIGHT;
    p.text = Palette::DARK.text;
    assert!(!p.dark());
    assert!(!p.document().dark);
}

#[test]
fn controls_keep_their_names_and_advertise_only_available_actions() {
    for p in [Palette::LIGHT, Palette::DARK] {
        for enabled in [false, true] {
            for kind in [
                Button::Primary,
                Button::Outline,
                Button::Ghost,
                Button::Danger,
            ] {
                let button = kind.action("save", "Save changes", enabled, p, |_, _, _| {});
                let info = node(&button);
                assert_eq!(info.role(), Role::Button);
                assert_eq!(info.label(), Some("Save changes"));
                assert_eq!(info.supports_action(Action::Click), enabled);
            }
            let icon = ui::icon_action("close", "Close", icons::CLOSE, enabled, p, |_, _, _| {});
            assert_eq!(node(&icon).supports_action(Action::Click), enabled);
            let next = ui::arrow_button("forward", "Next day", true, enabled, p, |_, _, _| {});
            assert_eq!(node(&next).supports_action(Action::Click), enabled);
            let tool = ui::tool_button(
                "next",
                "Next page",
                size(px(26.), px(28.)),
                p.line,
                enabled,
                |_, _, _| {},
            );
            assert_eq!(node(&tool).supports_action(Action::Click), enabled);
            for on in [false, true] {
                let toggle =
                    ui::switch("auto", "Autosave", on, true, p).on_click_if(enabled, |_, _, _| {});
                let check = ui::checkbox_action("all-day", "All day", on, enabled, p, |_, _, _| {});
                for (control, role, label) in [
                    (toggle, Role::Switch, "Autosave"),
                    (
                        ui::compact_switch("compact", "Full day", on, p)
                            .on_click_if(enabled, |_, _, _| {}),
                        Role::Switch,
                        "Full day",
                    ),
                    (check, Role::CheckBox, "All day"),
                    (
                        ui::segment_action("type", "One column", on, enabled, p, |_, _, _| {}),
                        Role::RadioButton,
                        "One column",
                    ),
                ] {
                    let info = node(&control);
                    assert_eq!(info.role(), role);
                    assert_eq!(info.label(), Some(label));
                    assert_eq!(info.toggled(), Some(Toggled::from(on)));
                    assert_eq!(info.supports_action(Action::Click), enabled);
                }
            }
        }
        let group = ui::segments("layout", "Layout", p);
        assert_eq!(node(&group).role(), Role::RadioGroup);
        for checked in [true, false] {
            let checkbox = node(&ui::checkbox_row("filter", "Hide completed", checked, p));
            assert_eq!(checkbox.role(), Role::CheckBox);
            assert_eq!(checkbox.label(), Some("Hide completed"));
            assert_eq!(checkbox.toggled(), Some(Toggled::from(checked)));
            let item = ui::segment(("layout", 0usize), "Compact", checked, p);
            assert_eq!(node(&item).role(), Role::RadioButton);
            assert_eq!(node(&item).toggled(), Some(Toggled::from(checked)));
        }
        assert_eq!(
            node(&ui::dialog("options", "Options", p)).role(),
            Role::Dialog
        );
        assert_eq!(node(&ui::notice("saved", "Saved", p)).role(), Role::Status);
        let alert = node(&ui::error_message("invalid", "Choose a date", p));
        assert_eq!(alert.role(), Role::Alert);
        assert_eq!(alert.label(), Some("Choose a date"));
        let field = node(&ui::labeled_field("title", "Task name", true, true, p));
        assert_eq!(field.role(), Role::Group);
        assert_eq!(field.label(), Some("Task name"));
        for expanded in [false, true] {
            for right in [true, false] {
                let button = node(&ui::sidebar_toggle("toggle", "Sidebar", right, expanded, p));
                assert_eq!(button.role(), Role::Button);
                assert_eq!(button.label(), Some("Sidebar"));
                assert_eq!(button.is_expanded(), Some(expanded));
            }
            let trigger = node(&ui::picker_button(
                "folder", "Folder", "Projects", expanded, p,
            ));
            assert_eq!(trigger.role(), Role::Button);
            assert_eq!(trigger.label(), Some("Folder"));
            assert_eq!(trigger.description(), Some("Projects"));
            assert_eq!(trigger.is_expanded(), Some(expanded));
        }
        let date = date_picker::trigger("start", "Start date", None, true, p);
        assert_eq!(node(&date).is_expanded(), Some(true));
    }
}

#[test]
fn segment_navigation_wraps_and_leaves_host_keys_alone() {
    assert_eq!(ui::segment_index(0, 0, "home"), None);
    assert_eq!(ui::segment_index(4, 3, "right"), None);
    assert_eq!(ui::segment_index(0, 3, "up"), Some(2));
    assert_eq!(ui::segment_index(2, 3, "right"), Some(0));
    assert_eq!(ui::segment_index(0, 1, "left"), Some(0));
    for key in ["tab", "escape", "enter", "space"] {
        assert_eq!(ui::segment_index(1, 3, key), None);
    }
}

#[test]
fn menus_and_icons_interoperate_with_existing_imports() {
    #[derive(Clone)]
    enum Edit {
        Copy,
    }
    let item: obim_native_editor::context_menu::MenuItem<Edit> =
        MenuItem::action("Copy", Edit::Copy).icon(icons::COPY);
    let at = point(px(40.), px(48.));
    let menu: ContextMenu<Edit> =
        obim_native_editor::context_menu::ContextMenu::new("Edit", at, vec![item]);
    assert_eq!(menu.position(), at);
    let icon = ui::icon_button(
        "copy",
        "Copy selection",
        obim_native_editor::icons::COPY,
        Palette::DARK,
    );
    assert_eq!(node(&icon).label(), Some("Copy selection"));
    assert_eq!(obim_native_editor::zoom::factor(), zoom::factor());
}

#[test]
fn dropdowns_flip_align_and_fit_the_current_viewport_at_every_zoom() {
    for factor in [0.5, 1., 1.5, 2.] {
        zoom::set(factor);
        let viewport = size(px(800.), px(600.));
        let desired = size(px(352.), px(220.));
        let popup = |y| {
            let anchor = Bounds::new(point(px(500.), px(y)), size(px(80.), px(32.)));
            ui::dropdown_bounds(viewport, anchor, desired, px(108.))
        };
        let below = popup(20.);
        assert_eq!(below.top(), px(52. + metrics::POPOVER_GAP));
        assert_eq!(below.right(), px(580.));
        let above = popup(520.);
        assert_eq!(above.bottom(), px(520. - metrics::POPOVER_GAP));
        assert_eq!(above.size, desired);
        for (width, height) in [
            (0., 0.),
            (6., 12.),
            (112., 102.),
            (360., 240.),
            (630., 456.),
        ] {
            let view = size(px(width), px(height));
            for (x, y) in [(-15., -10.), (20., 60.), (480., 420.), (860., 870.)] {
                let anchor = Bounds::new(point(px(x), px(y)), size(px(100.), px(32.)));
                let card = ui::dropdown_bounds(view, anchor, desired, px(108.));
                assert!(card.left() >= px(0.) && card.top() >= px(0.));
                assert!(card.right() <= view.width && card.bottom() <= view.height);
                assert!(card.size.width >= px(0.) && card.size.height >= px(0.));
                if width > 0. && height > 0. {
                    assert!(card.size.width > px(0.) && card.size.height > px(0.));
                }
            }
        }
    }
    zoom::reset();
}

#[test]
fn command_and_path_results_share_accessible_names_and_utf8_highlights() {
    let text = "🌿 Déjà vu/資料.md";
    let spans = ui::search::ranges(text, "déjà 資料");
    let matches: Vec<_> = spans.iter().map(|range| &text[range.clone()]).collect();
    assert_eq!(matches, ["Déjà", "資料"]);
    let p = Palette::DARK;
    let _row = ui::search::highlighted(text, spans, p);
    let list = ui::search::results("results", "Notes", px(140.), px(ui::search::LIST_INSET));
    assert_eq!(node(&list).role(), Role::ListBox);
    assert_eq!(node(&list).label(), Some("Notes"));
}

#[test]
fn civil_date_controls_browse_without_committing_the_display_format() {
    use ui::date_input::{display_date, input_date};
    let date: NaiveDate = input_date("2024-01-31").unwrap();
    let next = date_picker::moved_day(date, "pagedown").unwrap();
    assert_eq!(display_date(next), "29-02-2024");
    assert_eq!(input_date("29022024"), Some(next));
    assert_eq!(input_date("29-02-2023"), None);
    assert_eq!(date_picker::moved_day(date, "enter"), None);
    assert_eq!(display_date(date), "31-01-2024");
    let min = input_date("0001-01-01").unwrap();
    let max = input_date("9999-12-31").unwrap();
    assert_eq!(date_picker::adjacent_month(min, false), None);
    assert_eq!(date_picker::adjacent_month(max, true), None);
    assert_eq!(date_picker::moved_day(min, "pageup"), Some(min));
    assert_eq!(date_picker::moved_day(max, "pagedown"), Some(max));
}

#[test]
fn command_picker_reserves_the_same_anchor_as_quick_open() {
    for factor in [0.5, 1., 1.5, 2.] {
        zoom::set(factor);
        for (width, height, card, top, short) in [
            (1024., 1200., 672., 112., false),
            (760., 600., 744., 72., false),
            (390., 360., 374., 48., false),
            (228., 192., 216., 4., true),
        ] {
            let surface = ui::CommandSurface::new(zoom::base(px(width)), zoom::base(px(height)));
            assert_eq!(surface.width, card);
            assert_eq!(surface.short, short);
            let name = "Open a file";
            let panel = node(&surface.card("quick-open", name, Palette::DARK));
            assert_eq!(panel.role(), Role::Dialog);
            assert_eq!(panel.label(), Some(name));
            let room = height - top - if short { 4. } else { 16. };
            assert_eq!(surface.room(height), room);
            let chrome = surface.query_height + 10.;
            let bounded = surface.results_height(height, chrome, 2000., 36.);
            assert!(bounded <= ui::search::MAX_RESULTS_HEIGHT);
            assert!(bounded <= height * 0.55 && bounded <= room - chrome);
            assert_eq!(surface.results_height(height, chrome, 36., 36.), 36.);
            assert_eq!(surface.results_height(height, height, 180., 36.), 36.);
        }
    }
    zoom::reset();
}

#[test]
fn search_accepts_locale_folding_without_changing_original_byte_offsets() {
    let lower = |text: &str| text.replace("I\u{307}", "i").to_lowercase();
    let text = "I\u{307}zmir · 👩‍💻";
    let spans = obim_native_editor::context_menu::search::ranges_with(text, "iz 👩", lower);
    assert_eq!(spans, ui::search::ranges_with(text, "iz 👩", lower));
    assert_eq!(&text[spans[0].clone()], "I\u{307}z");
    assert_eq!(&text[spans[1].clone()], "👩‍💻");
    let _legacy = obim_native_editor::context_menu::search::highlighted(text, spans, 0x111111);
}

#[test]
fn mask_catalog_has_one_name_per_asset_and_no_feature_local_copies() {
    use std::{collections::BTreeSet, fs, path::Path};
    fn collect(dir: &Path, icons: &Path, data: &mut BTreeSet<Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, icons, data);
            } else if path.extension().is_some_and(|ext| ext == "svg") {
                assert_eq!(
                    path.parent(),
                    Some(icons),
                    "move {} into ui/icons",
                    path.display()
                );
                assert!(
                    data.insert(fs::read(&path).unwrap()),
                    "duplicate {}",
                    path.display()
                );
            }
        }
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut assets = BTreeSet::new();
    collect(&source, &source.join("ui/icons"), &mut assets);
    for &(name, mask) in icons::ALL {
        assert!(
            assets.remove(mask),
            "{name} is missing or already registered"
        );
    }
    assert!(assets.is_empty(), "register all masks in ui::icons");
    assert_eq!(icons::language_icon("RS ignore").1, icons::LANGUAGE_RUST);
    assert_eq!(icons::language_icon("tsx").1, icons::LANGUAGE_TYPESCRIPT);
    assert_eq!(icons::language_icon("").1, icons::LANGUAGE_DEFAULT);
}

#[test]
fn panels_can_share_scroll_and_image_geometry_without_an_editor() {
    use obim_native_editor::ui::prelude::gpui::{ScrollHandle, UniformListScrollHandle};
    let monitor = ui::ScrollbarMonitor::default();
    let bar =
        ui::VerticalScrollbar::scroll("scroll", &ScrollHandle::new(), false).in_gutter(&monitor);
    let _uniform = ui::VerticalScrollbar::uniform("uniform", &UniformListScrollHandle::new(), true);
    assert!(!monitor.dragging());
    monitor.release();
    let mut image = ui::ImageViewport::actual();
    let viewport = Bounds::new(point(px(10.), px(20.)), size(px(420.), px(240.)));
    image.pan_to(size(px(500.), px(240.)), viewport, point(px(85.), px(-50.)));
    assert!(image.is_actual());
    let shown = image.layout(size(px(500.), px(240.)), viewport);
    assert_eq!(shown.origin, viewport.origin);
    #[cfg(feature = "markdown-editor")]
    {
        let _: obim_native_editor::surface::VerticalScrollbar = bar;
        let _: obim_native_editor::surface::ImageViewport = image;
    }
    #[cfg(not(feature = "markdown-editor"))]
    drop(bar);
}

#[test]
fn live_status_keeps_the_action_and_announces_only_the_changing_value() {
    use obim_native_editor::ui::prelude::accesskit::Live;
    for value in ["Syncing…", "Waiting for saved changes", "Synced"] {
        let button = Button::Ghost.action(
            "sync",
            "Open sync settings",
            true,
            Palette::LIGHT,
            |_, _, _| {},
        );
        let before = button.id();
        let control = ui::live_status(button, value);
        let info = node(&control);
        assert!(before.is_some() && control.id() == before);
        assert_eq!(info.role(), Role::Button);
        assert_eq!(info.label(), Some("Open sync settings"));
        assert!(info.supports_action(Action::Click));
        assert_eq!(info.live(), Some(Live::Polite));
        assert_eq!(info.value(), Some(value));
    }
}
