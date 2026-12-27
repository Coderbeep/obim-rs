//! A second GPUI host for the public UI module. Rendered in virtual windows
//! with no workspace, document, user preferences or native input services.
#[path = "ui_catalog/masks.rs"]
mod masks;

use obim_native_editor::ui::prelude::gpui::{self, prelude::*, *};
use obim_native_editor::ui::{
    self, Button, HitBox, Palette, icons, metrics,
    zoom::{self, px},
};
use std::{path::Path, sync::Arc};

const LAYOUTS: [&str; 3] = ["List", "Board", "Calendar"];

struct Catalog {
    focus: FocusHandle,
    action_focus: FocusHandle,
    action: HitBox,
    dark: bool,
    choice: usize,
    checked: bool,
    saved: (bool, usize, bool),
    actions: usize,
    parent_clicks: usize,
    check: HitBox,
    option: HitBox,
    save: HitBox,
    toggle: HitBox,
    card: HitBox,
    glyphs: HitBox,
}

impl Catalog {
    fn preferences(&self) -> (bool, usize, bool) {
        (self.dark, self.choice, self.checked)
    }

    fn assert_layout(&self, view: Size<Pixels>) {
        let card = self.card.get();
        let glyphs = self.glyphs.get();
        assert!(glyphs.size.height >= px(metrics::CONTROL) - gpui::px(1.));
        assert!(
            glyphs.bottom() + px(12.) <= card.bottom(),
            "last row clipped: {glyphs:?} in {card:?}"
        );
        assert!(
            glyphs.right() + px(12.) <= card.right(),
            "icons overflow: {glyphs:?}"
        );
        assert!(
            card.bottom() < self.save.get().top(),
            "notice overlaps dialog"
        );
        for hit in [
            &self.save,
            &self.check,
            &self.option,
            &self.toggle,
            &self.card,
        ] {
            let b = hit.get();
            assert!(b.size.width > px(0.) && b.size.height > px(0.));
            assert!(b.left() >= px(0.) && b.right() <= view.width, "{b:?}");
            assert!(b.top() >= px(0.) && b.bottom() <= view.height, "{b:?}");
        }
    }
}

impl Render for Catalog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_dark(self.dark);
        let compact = zoom::base(w.viewport_size().width) < 510.;
        let section = |label| {
            ui::row()
                .w_full()
                .gap(px(12.))
                .when(compact, |el| el.flex_col().items_start().gap(px(6.)))
                .child(
                    ui::muted(label, p)
                        .w(px(100.))
                        .font_weight(FontWeight::MEDIUM),
                )
        };
        let buttons = ui::row()
            .gap(px(6.))
            .child(
                Button::Primary.text("add", "New note", p).child(
                    ui::keycap("⌘ N", p)
                        .text_color(rgb(p.page))
                        .border_color(rgb(p.muted)),
                ),
            )
            .child(Button::Outline.text("open", "Open", p))
            .child(
                ui::focus_button(
                    Button::Ghost.text("cancel", "Cancel", p),
                    &self.action_focus,
                    p,
                    w,
                )
                .child(self.action.measure()),
            )
            .child(Button::Danger.text("remove", "Delete", p));
        let focused = self.focus.is_focused(w);
        let choices = ui::segments("layout", "Layout", p)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                let key = &event.keystroke;
                if key.modifiers == Modifiers::default()
                    && let Some(i) = ui::segment_index(view.choice, LAYOUTS.len(), &key.key)
                {
                    view.choice = i;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .children(LAYOUTS.into_iter().enumerate().map(|(i, label)| {
                ui::segment(("view", i), label, i == self.choice, p)
                    .px(px(12.))
                    .border_1()
                    .border_color(transparent_black())
                    .when(focused && i == self.choice, |el| {
                        el.aria_active_descendant().border_color(rgb(p.ring))
                    })
                    .child(label)
                    .when(i == 1, |el| el.relative().child(self.option.measure()))
                    .on_click(cx.listener(move |view, _, w, cx| {
                        w.focus(&view.focus, cx);
                        view.choice = i;
                        cx.notify();
                    }))
            }));
        let search = ui::query_field("filter", "Search files", true, p)
            .flex_1()
            .when(compact, |el| el.w_full().flex_none())
            .child(ui::muted("Search files…", p).flex_1())
            .child(ui::keycap("⌘ P", p));
        let checks = ui::row()
            .gap(px(8.))
            .child(
                ui::checkbox("include", "Include archived", self.checked, p)
                    .relative()
                    .child(self.check.measure())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.checked = !view.checked;
                        cx.notify();
                    })),
            )
            .child("Include archived")
            .child(div().w(px(10.)))
            .child(
                ui::switch("dark", "Dark mode", self.dark, false, p)
                    .relative()
                    .child(self.toggle.measure())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.dark = !view.dark;
                        cx.notify();
                    })),
            )
            .child("Dark mode");
        let glyphs = ui::row()
            .relative()
            .child(self.glyphs.measure())
            .gap(px(6.))
            .children(
                [
                    ("Create", icons::PLUS),
                    ("Folder", icons::FOLDER),
                    ("Find", icons::SEARCH),
                    ("Edit", icons::PENCIL),
                    ("Calendar", icons::CALENDAR),
                    ("Settings", icons::SETTINGS),
                ]
                .into_iter()
                .map(|(name, icon)| ui::icon_button(name, name, icon, p)),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(rgb(p.line)))
            .child(icons::pdf_icon(px(metrics::ICON)));
        let card = ui::dialog("components", "Controls", p)
            .relative()
            .flex_shrink_0()
            .child(self.card.measure())
            .w_full()
            .p(px(20.))
            .gap(px(if compact { 16. } else { 22. }))
            .text_size(px(metrics::BODY))
            .child(section("Actions").child(buttons))
            .child(section("Search").child(search))
            .child(section("Options").child(choices))
            .child(section("Preferences").child(checks))
            .child(section("Icons").child(glyphs));
        let changed = self.preferences() != self.saved;
        let (status, ink) = if changed {
            ("Unsaved changes", p.archive)
        } else {
            ("Preferences saved", p.success)
        };
        let notice = ui::notice("notice", status, p)
            .relative()
            .w_full()
            .child(ui::dot(ink))
            .child(ui::notice_message(
                status,
                ui::muted("Workspace settings", p),
            ))
            .child(
                Button::Outline
                    .action(
                        "save",
                        "Save changes",
                        changed,
                        p,
                        cx.listener(|view, _, _, cx| {
                            cx.stop_propagation();
                            view.saved = view.preferences();
                            view.actions += 1;
                            cx.notify();
                        }),
                    )
                    .child("Save")
                    .relative()
                    .child(self.save.measure()),
            )
            .on_click(cx.listener(|view, _, _, _| view.parent_clicks += 1));

        ui::body(p)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(px(if compact { 16. } else { 28. }))
            .bg(rgb(p.outside))
            .child(
                ui::row()
                    .child(
                        div()
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Obim UI"),
                    )
                    .child(div().flex_1())
                    .child(ui::muted(if self.dark { "Dark" } else { "Light" }, p)),
            )
            .child(card)
            .child(notice)
    }
}

fn context(render: bool) -> HeadlessAppContext {
    let text = Arc::new(gpui_apple::AppleTextSystem::new());
    if render {
        HeadlessAppContext::with_platform(
            text,
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        )
    } else {
        HeadlessAppContext::new(text)
    }
}

fn check(width: f32, scale: f32, output: Option<&Path>) {
    zoom::set(scale);
    let mut cx = context(output.is_some());
    let compact = width < 510.;
    let view = size(px(width), px(if compact { 538. } else { 464. }));
    let window = cx
        .open_window(view, |w, cx| {
            w.set_scale_factor(2.);
            cx.new(|cx| Catalog {
                focus: cx.focus_handle(),
                action_focus: cx.focus_handle(),
                action: HitBox::default(),
                dark: false,
                choice: 0,
                checked: false,
                saved: (false, 0, false),
                actions: 0,
                parent_clicks: 0,
                check: HitBox::default(),
                option: HitBox::default(),
                save: HitBox::default(),
                toggle: HitBox::default(),
                card: HitBox::default(),
                glyphs: HitBox::default(),
            })
        })
        .unwrap();
    let draw = |cx: &mut HeadlessAppContext| {
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        cx.run_until_parked();
    };
    draw(&mut cx);
    let [save, check, option, toggle] = window
        .update(&mut cx, |c, _, _| {
            c.assert_layout(view);
            [&c.save, &c.check, &c.option, &c.toggle].map(|hit| hit.get().center())
        })
        .unwrap();
    let capture = |cx: &mut HeadlessAppContext, mode: &str| {
        if let Some(dir) = output {
            let name = format!("ui-{mode}-{}-{}.png", width, scale * 100.);
            cx.capture_screenshot(window.into())
                .unwrap()
                .save(dir.join(name))
                .unwrap();
        }
    };
    let click = |cx: &mut HeadlessAppContext, position| {
        cx.update_window(window.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
        draw(cx);
    };
    capture(&mut cx, "light");
    let before = window
        .update(&mut cx, |c, w, cx| {
            let bounds = c.action.get();
            w.focus(&c.action_focus, cx);
            cx.notify();
            bounds
        })
        .unwrap();
    draw(&mut cx);
    window
        .update(&mut cx, |c, w, _| {
            assert!(c.action_focus.is_focused(w));
            assert_eq!(before, c.action.get(), "focus shifted the button");
        })
        .unwrap();
    click(&mut cx, save);
    window
        .update(&mut cx, |c, _, _| {
            assert_eq!((c.actions, c.parent_clicks), (0, 0))
        })
        .unwrap();
    click(&mut cx, check);
    click(&mut cx, option);
    for (key, expected) in [("right", 2), ("right", 0), ("left", 2), ("up", 1)] {
        cx.update_window(window.into(), |_, w, cx| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        })
        .unwrap();
        draw(&mut cx);
        window
            .update(&mut cx, |c, _, _| assert_eq!(c.choice, expected))
            .unwrap();
    }
    click(&mut cx, save);
    click(&mut cx, save); // The first save disabled the action.
    click(&mut cx, toggle);
    window
        .update(&mut cx, |c, _, _| {
            c.assert_layout(view);
            assert!(c.dark && c.checked);
            assert_eq!(c.saved, (false, 1, true));
            assert_eq!((c.choice, c.actions, c.parent_clicks), (1, 1, 0));
            assert_eq!(c.save.get().center(), save, "theme changed geometry");
        })
        .unwrap();
    capture(&mut cx, "dark");
    // Make sure the enclosing action was reachable during the disabled checks.
    click(&mut cx, point(save.x - px(48.), save.y));
    window
        .update(&mut cx, |c, _, _| assert_eq!(c.parent_clicks, 1))
        .unwrap();
    zoom::reset();
}

#[::core::prelude::v1::test]
fn controls_and_icons_across_appearances_and_zoom_levels() {
    let output = std::env::var_os("OBIM_UI_CATALOG_OUTPUT")
        .filter(|path| !path.is_empty())
        .map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }
    for (width, scale) in [(592., 1.), (390., 1.), (390., 1.5), (592., 0.5)] {
        check(width, scale, output.as_deref());
    }
    masks::check(output.as_deref());
    println!(
        "Passed UI controls, focus, nested disabled actions, compact layout, appearance, zoom and {} masks.",
        icons::ALL.len()
    );
}
