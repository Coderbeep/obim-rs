//! The inspector and command palette open Settings → Integrations. Only the
//! pickers hold provider IDs. Search results never act on list offsets.
use super::*;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum OptionAction {
    ReloadPreferences,
    ReloadReceipts,
    Enabled,
    Connect,
    Privacy,
    Refresh,
    Dots,
    All,
    Calendar(String),
    Edit,
    Default(Option<String>),
    Open,
    Resolve(Uuid),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::standalone) enum Picker {
    Visible,
    Destination,
    Review,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::standalone) enum CalendarSetting {
    ReloadPreferences,
    ReloadReceipts,
    Enabled,
    Connect,
    Privacy,
    Retry,
    Dots,
    Editing,
    Pick(Picker),
}

impl CalendarSetting {
    pub fn label(self) -> &'static str {
        match self {
            Self::ReloadPreferences => "Retry loading Apple Calendar preferences",
            Self::ReloadReceipts => "Retry loading unconfirmed events",
            Self::Enabled => "Apple Calendar",
            Self::Connect => "Connect Apple Calendar",
            Self::Privacy => "Open privacy settings",
            Self::Retry => "Retry Apple Calendar",
            Self::Dots => "Show event dots in month view",
            Self::Editing => "Allow event editing",
            Self::Pick(Picker::Visible) => "Visible calendars",
            Self::Pick(Picker::Destination) => "Save new events to",
            Self::Pick(Picker::Review) => "Review unconfirmed events",
        }
    }
}

impl State {
    pub(in crate::standalone) fn preference(&self, setting: CalendarSetting) -> Option<bool> {
        match setting {
            CalendarSetting::Enabled => Some(self.enabled()),
            CalendarSetting::Dots => Some(self.prefs.show_month_dots),
            CalendarSetting::Editing => Some(self.prefs.allow_editing),
            _ => None,
        }
    }

    fn preferred(&self) -> Option<&Calendar> {
        let id = self.preferred_id()?;
        self.data
            .calendars
            .iter()
            .find(|calendar| calendar.id == id)
    }

    pub(in crate::standalone) fn picker_label(&self, picker: Picker) -> String {
        match picker {
            Picker::Visible if self.prefs.visible_calendar_ids.is_none() => "All calendars".into(),
            Picker::Visible => {
                let mut visible = self
                    .data
                    .calendars
                    .iter()
                    .filter(|c| self.prefs.visible(&c.id));
                match visible.next() {
                    None => "None selected".into(),
                    Some(first) => match visible.count() {
                        0 => first.title.clone(),
                        n => format!("{} selected", n + 1),
                    },
                }
            }
            Picker::Destination if self.prefs.default_calendar_id.is_none() => {
                "Apple default".into()
            }
            Picker::Destination => self
                .preferred()
                .map_or_else(|| "Unavailable".into(), |c| c.title.clone()),
            Picker::Review => format!("{} pending", self.pending.len()),
        }
    }

    fn destination_hint(&self) -> String {
        match self.preferred() {
            None => "Choose a visible, writable calendar when creating an event.".into(),
            Some(c) if !self.prefs.visible(&c.id) => {
                format!("{} is hidden. Choose another calendar.", c.title)
            }
            Some(c) if c.read_only => format!("{} is view only. Choose another calendar.", c.title),
            Some(c) if self.prefs.default_calendar_id.is_none() => {
                format!("{} is the Apple Calendar default.", c.title)
            }
            Some(c) => c.source_title.clone(),
        }
    }

    pub(super) fn editing_hint(&self) -> &'static str {
        if self.prefs.allow_editing {
            "Create, change and delete events from Obim."
        } else {
            "Events open in view-only mode."
        }
    }

    fn permission_label(&self) -> &'static str {
        if !self.enabled() {
            return "Paused in Obim";
        }
        if self.connecting {
            return "Waiting for permission…";
        }
        match self.data.status {
            Access::Authorized => "Connected",
            Access::Unchecked if self.error.is_some() => "Access unknown",
            Access::Unchecked if self.key.is_none() => "On",
            Access::Unchecked => "Checking access…",
            Access::NotDetermined => "Calendar access needed",
            Access::WriteOnly => "Full Calendar access needed",
            Access::Restricted => "Access restricted by macOS",
            Access::Denied => "Access denied in macOS",
        }
    }

    pub(in crate::standalone) fn integration_rows(&self) -> Vec<(CalendarSetting, String, bool)> {
        use CalendarSetting::*;
        if let Some(error) = &self.prefs_error {
            return vec![(ReloadPreferences, error.clone(), true)];
        }
        let mut rows = vec![(Enabled, self.permission_label().to_owned(), true)];
        if !self.enabled() {
            return rows;
        }
        let ready = !self.connecting;
        if self.data.status.can_connect() {
            rows.push((
                Connect,
                "Ask macOS for full access to your calendars.".into(),
                ready,
            ));
        }
        if matches!(self.data.status, Access::Denied | Access::Restricted) {
            rows.push((Privacy, "Privacy & Security → Calendars".into(), ready));
        }
        if let Some(error) = self.error.as_ref().or(self.watch_error.as_ref()) {
            rows.push((Retry, error.clone(), ready && !self.loading));
        }
        if self.data.status == Access::Authorized {
            let names = self
                .data
                .calendars
                .iter()
                .filter(|c| self.prefs.visible(&c.id))
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>();
            let hint = if self.prefs.visible_calendar_ids.is_none() {
                "All calendars, including new ones".into()
            } else if names.is_empty() {
                "No events will appear in the agenda.".into()
            } else {
                names.join(", ")
            };
            rows.push((Pick(Picker::Visible), hint, ready));
        }
        rows.push((
            Dots,
            "The agenda always shows visible events.".into(),
            ready,
        ));
        if self.provider.capabilities().writable() {
            rows.push((Editing, self.editing_hint().into(), ready));
        }
        if self.prefs.allow_editing
            && self.data.status == Access::Authorized
            && self.data.capabilities.create
        {
            rows.push((Pick(Picker::Destination), self.destination_hint(), ready));
        }
        if let Some(error) = &self.receipts_error {
            rows.push((ReloadReceipts, error.clone(), ready));
        } else if !self.pending.is_empty() {
            rows.push((
                Pick(Picker::Review),
                "Check Apple Calendar before trying again.".into(),
                ready,
            ));
        }
        rows
    }
}
