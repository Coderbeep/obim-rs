//! Settings owns presentation and consent. The model job belongs to AppView,
//! so closing this sheet leaves work in progress and reopening it shows it.
use super::*;
use decisions::{Installation, Manage, Status};

const SPACE: &str = "Download about 2–3 GB. Allow 6 GB of free space.";
const MODEL: &str = "Recognize tasks and suggest related tags privately on this Mac.";
const TERMS: &str = "kev|decision model|system one|inference";

pub(super) fn add_entries(list: &mut Vec<Entry>, app: &AppView) {
    use Installation::*;
    let setup = &app.kev_setup;
    let mut add = |setting, label, detail: &str, terms: &str, enabled| {
        list.push(Entry::new(
            label,
            "Suggestions",
            detail,
            terms,
            String::new(),
            enabled,
            Run::Setting(setting),
        ));
    };
    if setup.progress.is_some() {
        add(
            Setting::Kev(Manage::Cancel),
            "Use local Kev",
            "You can keep working or close Settings while Obim finishes.",
            &format!("{TERMS}|download|install|update|remove|cancel|repair"),
            true,
        );
        return;
    }
    let supported = decisions::supported();
    if setup.installation == Missing {
        add(
            Setting::Kev(Manage::Download),
            "Use local Kev",
            if supported {
                "Kev 0.8B recognizes tasks and suggests related tags offline."
            } else {
                "Kev requires Apple silicon and macOS 14 or later."
            },
            &format!("{TERMS}|install|download|enable"),
            supported,
        );
        add(
            Setting::KevServer,
            "Connect to 127.0.0.1:8009",
            "Share selections, note titles, excerpts and tags with a Kev server you run on this Mac.",
            "advanced|external|loopback",
            true,
        );
        return;
    }
    if setup.installation != Broken || app.decisions.kev {
        add(Setting::LocalKev, "Use local Kev", MODEL, TERMS, supported);
        if setup.installation != Broken
            && app.decisions.kev
            && decisions::status() == Status::Unavailable
        {
            add(
                Setting::Kev(Manage::Restart),
                "Restart Kev",
                "Try starting the model again without downloading it.",
                "retry|initialize",
                supported,
            );
        }
    }
    let (label, detail) = match setup.installation {
        Current => (
            "Installed version",
            format!(
                "{} is up to date for this version of Obim.",
                decisions::VERSION
            ),
        ),
        Outdated => (
            "Update Kev",
            format!("{} is available. {SPACE}", decisions::VERSION),
        ),
        Legacy => (
            "Update Kev",
            format!("Let Obim manage Kev. Keep the existing source and shared cache. {SPACE}"),
        ),
        Broken => ("Repair Kev", format!("Download a fresh copy. {SPACE}")),
        Missing => unreachable!(),
    };
    add(
        Setting::Kev(Manage::Update),
        label,
        &detail,
        "kev|update|version|repair|reinstall",
        supported,
    );
    add(
        Setting::Kev(Manage::Remove),
        "Remove Kev",
        "Keep your notes, tags and built-in suggestions.",
        "uninstall|delete|free space",
        true,
    );
}

pub(super) fn button(
    app: &AppView,
    action: Manage,
    p: Palette,
    cx: &Context<AppView>,
) -> Stateful<Div> {
    let setup = &app.kev_setup;
    let (id, label, style) = match action {
        Manage::Download => (
            "download-kev",
            if setup.error.is_some() {
                "Retry download"
            } else {
                "Download and enable"
            },
            Button::Primary,
        ),
        Manage::Update => match setup.installation {
            Installation::Current => ("reinstall-kev", "Reinstall…", Button::Outline),
            Installation::Broken => ("repair-kev", "Repair", Button::Primary),
            _ => ("update-kev", "Update", Button::Primary),
        },
        Manage::Cancel => ("cancel-kev", "Cancel", Button::Outline),
        Manage::Restart => ("restart-kev", "Retry", Button::Outline),
        Manage::Remove => ("remove-kev", "Remove…", Button::Danger),
    };
    let enabled = match &setup.progress {
        Some(progress) => action == Manage::Cancel && progress.cancellable,
        None => action != Manage::Cancel && (action == Manage::Remove || decisions::supported()),
    };
    let owner = app.provider_settings_id();
    style
        .action(
            id,
            format!("{} Kev", label.trim_end_matches('…')),
            enabled,
            p,
            cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                if owner.is_some() && app.provider_settings_id() == owner {
                    app.apply_setting(Setting::Kev(action), None, w, cx);
                }
            }),
        )
        .text_size(px(metrics::DETAIL))
        .whitespace_nowrap()
        .child(label)
}

fn status(id: &'static str, message: String, color: u32, narrow: bool, p: Palette) -> Div {
    column()
        .gap(px(7.))
        .pb(px(12.))
        .pl(px(if narrow { 0. } else { 28. }))
        .child(live_status(
            row()
                .id(id)
                .role(Role::Status)
                .aria_label("Kev status")
                .items_start()
                .gap(px(7.))
                .text_size(px(metrics::DETAIL))
                .line_height(px(17.))
                .text_color(rgb(if color == p.error { color } else { p.muted }))
                .child(dot(color).mt(px(4.)))
                .child(div().min_w_0().flex_1().child(message.clone())),
            message,
        ))
}

pub(super) fn runtime_status(app: &AppView, p: Palette, narrow: bool) -> Option<Div> {
    if !app.decisions.kev {
        return None;
    }
    let (color, message) = match decisions::status() {
        Status::Starting => (p.muted, "Starting Kev 0.8B on this Mac…".to_owned()),
        Status::Ready => (p.success, "Kev 0.8B is ready on this Mac.".to_owned()),
        Status::Answered(ms) => (
            p.success,
            format!("Kev answered the last request in {ms} ms."),
        ),
        Status::Unavailable if app.decisions.server => (
            p.error,
            "Using built-in rules. Check the Kev server on port 8009.".to_owned(),
        ),
        Status::Unavailable => (
            p.error,
            "Kev is unavailable. Built-in rules are active.".to_owned(),
        ),
        Status::Idle if !app.decisions.tags && !app.decisions.selection => {
            (p.muted, "Enable a suggestion type to use Kev.".to_owned())
        }
        Status::Idle => (
            p.muted,
            "Waiting for a selection or note to rank.".to_owned(),
        ),
    };
    Some(status("kev-runtime-status", message, color, narrow, p))
}

pub(super) fn summary(app: &AppView, p: Palette, narrow: bool) -> Option<Div> {
    let setup = &app.kev_setup;
    if let Some(progress) = &setup.progress {
        let fraction = progress
            .fraction
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0., 1.));
        let message = match fraction {
            Some(part) => format!("{}  {:.0}%", progress.message, 100. * part),
            None => progress.message.clone(),
        };
        return Some(
            status("kev-progress", message, p.accent, narrow, p).when_some(fraction, |el, part| {
                el.child(
                    div().h(px(4.)).rounded_full().bg(rgb(p.hover)).child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative(part))
                            .bg(rgb(p.accent)),
                    ),
                )
            }),
        );
    }
    if let Some(error) = &setup.error {
        return Some(status("kev-error", error.clone(), p.error, narrow, p));
    }
    if setup.installation == Installation::Missing {
        return decisions::supported().then(|| {
            let text = setup
                .notice
                .as_ref()
                .map_or_else(|| SPACE.to_owned(), |message| format!("{message} {SPACE}"));
            status("kev-space", text, p.muted, narrow, p)
        });
    }
    let runtime = runtime_status(app, p, narrow);
    if let Some(message) = &setup.notice {
        return Some(column().children(runtime).child(status(
            "kev-notice",
            message.clone(),
            p.muted,
            narrow,
            p,
        )));
    }
    runtime
}

impl AppView {
    pub(super) fn set_suggestion(
        &mut self,
        setting: Setting,
        enabled: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.decisions;
        match setting {
            Setting::SelectionActions => next.selection = enabled,
            Setting::TagSuggestions => next.tags = enabled,
            Setting::LocalKev | Setting::KevServer => {
                let external = setting == Setting::KevServer;
                if self.kev_setup.progress.is_some()
                    || external != (self.kev_setup.installation == Installation::Missing)
                {
                    return;
                }
                next.kev = enabled;
                next.server = external && enabled;
            }
            _ => return,
        }
        if let Err(error) = self.explorer.store.save("suggestions.json", &next) {
            Self::error("Couldn’t save suggestions", &error.to_string(), w, cx);
            return;
        }
        let active = |p: decisions::Preferences| p.kev && (p.selection || p.tags);
        let changed = active(next) != active(self.decisions);
        self.decisions = next;
        if changed && self.kev_setup.progress.is_none() {
            self.configure_decisions(cx);
        }
        if setting != Setting::SelectionActions {
            self.refresh_tag_suggestions(cx);
        }
        cx.notify();
    }

    pub(super) fn kev_action(
        &mut self,
        action: Manage,
        field: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(progress) = &self.kev_setup.progress {
            if action == Manage::Cancel && progress.cancellable {
                self.manage_kev(action, cx);
            }
            return;
        }
        match action {
            Manage::Remove => self.confirm_kev(field, Setting::Kev(action), w, cx),
            Manage::Update if self.kev_setup.installation == Installation::Current => {
                self.confirm_kev(field, Setting::Kev(action), w, cx)
            }
            Manage::Cancel => {}
            _ => self.begin_kev(action, w, cx),
        }
    }

    // A package operation can replace the matching search result entirely.
    // Show its progress in the owning section, preserving keyboard access to Cancel.
    fn begin_kev(&mut self, action: Manage, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .chrome
            .sheet
            .as_ref()
            .is_some_and(Sheet::searching_settings)
        {
            self.select_settings_section("Suggestions", w, cx);
        }
        if let Some(sheet) = self.chrome.sheet.as_mut()
            && let Some(i) = sheet.hits.iter().position(|&i| {
                matches!(
                    sheet.entries[i].run,
                    Run::Setting(Setting::LocalKev | Setting::Kev(_))
                )
            })
        {
            sheet.select(i);
        }
        self.manage_kev(action, cx);
    }

    pub(super) fn confirm_kev(
        &mut self,
        field: EntityId,
        setting: Setting,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let installation = self.kev_setup.installation;
        let (title, detail, button) = match setting {
            Setting::KevServer => (
                "Use a separate Kev server?",
                "Obim will send selected text, note titles, excerpts and tag choices to 127.0.0.1:8009. Continue only if you trust the process running there.",
                "Connect",
            ),
            Setting::Kev(Manage::Remove) => (
                "Remove Kev from this Mac?",
                if installation == Installation::Legacy {
                    "This turns off Kev and removes its Obim runtime. The original source and shared model cache stay on this Mac. Your notes and tags are unchanged."
                } else {
                    "This turns off Kev and removes its private model and runtime. Built-in suggestions remain available. Your notes, tags and shared caches are unchanged."
                },
                "Remove",
            ),
            Setting::Kev(Manage::Update) => (
                "Reinstall Kev?",
                "Obim will download a fresh runtime and test it before replacing the current version. Allow 6 GB of free space.",
                "Reinstall",
            ),
            _ => return,
        };
        let answer = w.prompt(
            PromptLevel::Warning,
            title,
            Some(detail),
            &[PromptButton::cancel("Cancel"), PromptButton::new(button)],
            cx,
        );
        cx.spawn_in(w, async move |app, cx| {
            if !matches!(answer.await, Ok(1)) {
                return;
            }
            let _ = app.update_in(cx, |app, w, cx| {
                if app.provider_settings_id() != Some(field)
                    || !app.chrome.sheet.as_ref().is_some_and(|sheet| {
                        sheet.hits.iter().any(
                            |&i| matches!(sheet.entries[i].run, Run::Setting(s) if s == setting),
                        )
                    })
                    || app.kev_setup.installation != installation
                    || app.kev_setup.progress.is_some()
                    || !app.can_change_tab(cx)
                {
                    return;
                }
                match setting {
                    Setting::Kev(action) => app.begin_kev(action, w, cx),
                    Setting::KevServer => app.set_suggestion(setting, true, w, cx),
                    _ => {}
                }
            });
        })
        .detach();
    }
}

// Synthetic state only. The virtual window never starts the installer.
#[cfg(feature = "markdown-check")]
pub(in crate::standalone::chrome::commands) fn check(output: Option<PathBuf>) {
    use crate::standalone::explorer::check::Check;
    for (width, dark) in [(1060., false), (390., true)] {
        let mut h = Check::new(output.clone(), width, 730.);
        h.update(|app, _, cx| app.appearance(Some(dark), cx));
        h.key("cmd-,");
        h.update(|app, w, cx| app.select_settings_section("Suggestions", w, cx));
        h.advance(160);
        let mode = if dark { "narrow-dark" } else { "light" };
        h.capture(&format!("kev-download-{mode}.png"));
        for state in [
            Installation::Legacy,
            Installation::Current,
            Installation::Broken,
        ] {
            h.update(|app, _, cx| {
                app.kev_setup.installation = state;
                app.refresh_provider_settings(cx);
                let sheet = app.chrome.sheet.as_ref().unwrap();
                for action in [Manage::Update, Manage::Remove] {
                    assert!(sheet.hits.iter().any(|&i| matches!(sheet.entries[i].run, Run::Setting(Setting::Kev(a)) if a == action)));
                }
                assert!(sheet.hits.iter().all(|&i| !matches!(sheet.entries[i].run, Run::Setting(Setting::KevServer))));
            });
            let screen = match state {
                Installation::Legacy => "update",
                Installation::Current => "installed",
                _ => "repair",
            };
            h.capture(&format!("kev-{screen}-{mode}.png"));
        }
        h.update(|app, _, cx| {
            app.kev_setup.progress = Some(decisions::Progress {
                message: "Preparing model files (904 of 1815 MB)".to_owned(),
                fraction: Some(0.498),
                cancellable: true,
            });
            app.refresh_provider_settings(cx);
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert!(sheet.hits.iter().any(|&i| matches!(
                sheet.entries[i].run,
                Run::Setting(Setting::Kev(Manage::Cancel))
            )));
            assert!(sheet.hits.iter().all(|&i| !matches!(
                sheet.entries[i].run,
                Run::Setting(Setting::Kev(Manage::Remove | Manage::Update))
            )));
        });
        h.capture(&format!("kev-progress-{mode}.png"));
        h.key("escape");
        h.update(|app, _, _| assert!(app.kev_setup.progress.is_some()));
    }
}
