//! List names can coincide across accounts. Keep the provider identity and
//! the owning workspace until the user actually chooses or creates a list.
use super::*;
use provider::Choices;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(in crate::standalone) struct ListPicker {
    choices: Arc<Choices>,
    reserved: Arc<BTreeSet<(String, String)>>,
    account: Option<usize>,
    // Only the active setup session retains a cancelled name. It never
    // becomes part of the list filter or the saved workspace connection.
    pub new_list_title: String,
    generation: Arc<()>,
}

impl ListPicker {
    pub fn naming(&self) -> bool {
        self.account.is_some()
    }

    pub fn account_title(&self) -> Option<&str> {
        self.account
            .map(|index| self.choices.sources[index].title.as_str())
    }

    pub fn count(&self) -> usize {
        if self.naming() {
            1
        } else {
            self.choices.lists.len() + self.choices.sources.len()
        }
    }

    pub fn label(&self, index: usize) -> &str {
        if self.naming() {
            "Create list"
        } else if let Some(list) = self.choices.lists.get(index) {
            &list.title
        } else {
            "Create a new list…"
        }
    }

    pub fn describe(&self, index: usize, input: &str) -> (String, bool) {
        if let Some(source) = self.account {
            let account = &self.choices.sources[source];
            let title = input.trim();
            if title.is_empty() {
                return (format!("Enter a list name for {}", account.title), false);
            }
            // The desktop bridge measures titles in UTF-16 code units.
            if title.encode_utf16().count() > 4096 || title.chars().any(char::is_control) {
                return ("Use one line of up to 4,096 characters.".into(), false);
            }
            if self
                .choices
                .lists
                .iter()
                .any(|list| list.source_id == account.id && list.title == title)
            {
                return (
                    format!("That name already exists in {}.", account.title),
                    false,
                );
            }
            return (account.title.clone(), true);
        }
        let lists = &self.choices.lists;
        if let Some(list) = lists.get(index) {
            if !list.writable {
                return (format!("Read-only in {}", list.source_title), false);
            }
            if self
                .reserved
                .contains(&(list.source_id.clone(), list.id.clone()))
            {
                return (
                    format!("List in {} linked to another workspace", list.source_title),
                    false,
                );
            }
            (list.source_title.clone(), list.identifiable())
        } else {
            let account = &self.choices.sources[index - lists.len()];
            (account.title.clone(), true)
        }
    }
}

impl AppView {
    pub(super) fn choose_reminder_list(
        &mut self,
        mut choices: Choices,
        saved: Option<Connection>,
        reserved: BTreeSet<(String, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(saved) = saved {
            if saved.connected {
                self.bind_reminders(w, cx);
                self.refresh_provider_settings(cx);
                self.show_reminder_settings(w, cx);
                return;
            }
            if !saved.pairs.is_empty() || !saved.sections.is_empty() {
                // A workspace with retained pairings cannot take a different
                // list. Don't offer to create an Apple list it couldn't use.
                choices.lists.retain(|list| saved.list.same(list));
                choices.sources.clear();
                if !choices.lists.iter().any(|list| list.writable) {
                    let detail = format!(
                        "Reconnect “{}” in {} to keep this workspace’s saved pairings. Check the original list is writable.",
                        saved.list.title, saved.list.source_title
                    );
                    Self::error("Original Reminders list unavailable", &detail, w, cx);
                    return;
                }
            }
        }
        if choices.lists.is_empty() && choices.sources.is_empty() {
            Self::error(
                "Apple Reminders",
                "No writable lists or accounts are available.",
                w,
                cx,
            );
            return;
        }
        self.show_reminder_picker(
            ListPicker {
                choices: Arc::new(choices),
                reserved: Arc::new(reserved),
                account: None,
                new_list_title: "Obim".into(),
                generation: self.reminders.generation.clone(),
            },
            w,
            cx,
        );
    }

    pub(in crate::standalone) fn pick_reminder_list(
        &mut self,
        picker: ListPicker,
        index: usize,
        input: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy
            || self.explorer.opening.is_some()
            || self.tasks.linked_reminders
            || !Arc::ptr_eq(&picker.generation, &self.reminders.generation)
        {
            self.dismiss_commands(w, cx);
            return;
        }
        if index >= picker.count() || !picker.describe(index, input).1 {
            return;
        }
        if let Some(account) = picker.account {
            let id = picker.choices.sources[account].id.clone();
            let title = input.trim().to_owned();
            let store = match self.reminder_storage() {
                Ok(store) => store,
                Err(error) => return Self::error("Apple Reminders", &error, w, cx),
            };
            let provider = self.reminders.setup_provider();
            self.reminder_setup(
                move || {
                    if store.desktop.preferred_list()?.is_some() || store.read()?.is_some_and(|s| s.connected || !s.pairs.is_empty() || !s.sections.is_empty()) {
                        return Err("The connection changed. Review Apple Reminders before creating a list.".into());
                    }
                    provider.create_list(&id, &title)
                },
                |app, list, w, cx| {
                    app.finish_reminder_picker(w, cx);
                    app.check_reminder_list(list, w, cx);
                },
                w, cx,
            );
        } else if let Some(list) = picker.choices.lists.get(index) {
            self.finish_reminder_picker(w, cx);
            self.check_reminder_list(list.clone(), w, cx);
        } else {
            let account = index - picker.choices.lists.len();
            self.show_reminder_picker(
                ListPicker {
                    account: Some(account),
                    ..picker
                },
                w,
                cx,
            );
        }
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn preview_reminder_picker(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = ["On My Mac", "Work"]
            .into_iter()
            .map(|name| provider::Source {
                id: name.to_owned(),
                title: name.to_owned(),
            })
            .collect::<Vec<_>>();
        let lists = ["Observing", "Telescope", "Observing", "Shared projects"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let source = &sources[index / 2];
                model::List {
                    id: format!("sample-{index}"),
                    title: name.to_owned(),
                    source_id: source.id.clone(),
                    source_title: source.title.clone(),
                    writable: index != 3,
                }
            })
            .collect();
        self.choose_reminder_list(
            Choices {
                sources,
                lists,
                default_source_id: None,
            },
            None,
            BTreeSet::new(),
            w,
            cx,
        );
    }
}
