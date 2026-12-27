//! Agent access is a temporary, explicit grant to this live folder handle.
//! Never restore a listener or credentials from settings or the workspace.
mod codex;
mod commands;
mod notes;
mod receipts;
mod schema;
mod search;
mod transport;

use super::{
    AppView,
    explorer::{Folder, TaskIndex},
    tasks::{board::Project, note},
};
use gpui::{prelude::*, *};
use receipts::Book;
pub(super) use receipts::{checked_relocation, checked_save};
use schema::Command;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io, path::PathBuf, sync::Arc, time::Instant};
use transport::Server;

type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug)]
enum Failure {
    Message(&'static str),
    Stale,
}

impl Failure {
    fn json(self) -> Value {
        match self {
            Self::Message(error) => json!({"error":error}),
            Self::Stale => {
                json!({"error":"This note or task changed. Read it again before updating.","errorCode":"stale_version"})
            }
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Immutable for the lifetime of a token. The same allowlist controls
/// discovery and execution, even for clients that skip tools/list.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Tasks,
    Read,
    Full,
}

impl Mode {
    fn allows(self, tool: &str) -> bool {
        match tool {
            "get_reminders_status" | "list_projects" | "list_tasks" | "get_task" => true,
            "create_project" | "create_task" | "update_task" => self != Self::Read,
            "get_workspace" | "list_notes" | "search_notes" | "get_note" => self != Self::Tasks,
            "create_note" | "update_note" => self == Self::Full,
            _ => false,
        }
    }

    fn prompt(self) -> (&'static str, &'static str) {
        match self {
            Self::Tasks => (
                "Allow agents to manage tasks?",
                "Clients with the token can read, create and edit tasks, save unsaved task drafts and create projects. Changes can sync to Apple Reminders.",
            ),
            Self::Read => (
                "Allow agents to read this workspace?",
                "Clients with the token can search and read Markdown notes and tasks, including unsaved edits and the current selection. They cannot make changes.",
            ),
            Self::Full => (
                "Allow agents to edit this workspace?",
                "Clients with the token can read, create and edit Markdown notes and tasks, including saving unsaved drafts. They can see the current selection and create projects. Task changes can sync to Apple Reminders.",
            ),
        }
    }
}

impl Command {
    /// Task responses resolve links across projects, including links in live
    /// drafts and retried creations. Keep the workspace index warm for them.
    /// Ordinary note reads and edits still need only one admitted path.
    /// Discovery uses Quick Open’s catalog filters instead of the task index.
    fn prepare(
        &mut self,
        root: &Folder,
        cache: &mut TaskIndex,
        sources: Option<search::Sources>,
        deadline: Instant,
    ) -> io::Result<Option<TaskIndex>> {
        match self {
            Self::Search(search) => {
                if let Some(sources) = sources {
                    search.run(root, sources, deadline);
                }
            }
            Self::Workspace | Self::RemindersStatus => {}
            Self::Note(note) => return Ok(note.path().map(|path| root.scan_one_note(path))),
            _ => *cache = root.scan_tasks(cache)?,
        }
        Ok(None)
    }
}

#[derive(Default)]
pub(super) struct Agent {
    mode: Mode,
    connection: Option<Connection>,
    #[cfg(test)]
    codex_home: Option<PathBuf>,
    book: Option<Arc<Book>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ConfigFormat {
    #[default]
    Json,
    Toml,
}

struct Connection {
    format: ConfigFormat,
    server: Server,
    id: uuid::Uuid,
    _pump: Task<()>,
    activity: Option<String>,
    codex: codex::Status,
}

impl AppView {
    pub(in crate::standalone) fn bind_task_agent(&mut self) {
        self.agent.mode = Mode::default();
        self.agent.connection = None;
        self.agent.book = self
            .explorer
            .folder
            .as_ref()
            .and_then(|folder| Book::open(&self.explorer.store, folder).ok());
    }

    fn listen_for_agents(
        &mut self,
        port: u16,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        self.agent.connection = None;
        let folder = self
            .explorer
            .folder
            .clone()
            .ok_or_else(|| io::Error::other("Open a workspace first."))?;
        folder.check()?;
        let mode = self.agent.mode;
        if mode != Mode::Read {
            self.agent.book = Some(Book::open(&self.explorer.store, &folder)?);
        }
        let (server, requests) = Server::start(port, mode)?;
        let id = uuid::Uuid::new_v4();
        let background = cx.background_executor().clone();
        let pump = cx.spawn_in(w, async move |app, cx| {
            let mut index = TaskIndex::default();
            while let Ok(mut request) = requests.recv().await {
                if Instant::now() >= request.deadline {
                    continue;
                }
                let sources = if let Command::Search(ref search) = request.command {
                    let Ok(sources) =
                        app.update_in(cx, |app, _, cx| app.search_sources(search, cx))
                    else {
                        break;
                    };
                    Some(sources)
                } else {
                    None
                };
                let root = folder.clone();
                let (cache, command, prepared) = background
                    .spawn(async move {
                        let prepared =
                            request
                                .command
                                .prepare(&root, &mut index, sources, request.deadline);
                        (index, request.command, prepared)
                    })
                    .await;
                index = cache;
                let Ok(single) = prepared else {
                    index = TaskIndex::default();
                    let _ = request.result.send(Err(Failure::Message(
                        "The connected workspace is unavailable.",
                    )));
                    continue;
                };
                // Recheck the grant and the retained folder after any work
                // off the UI thread, before either releasing data or editing.
                let Ok(result) = app.update_in(cx, |app, w, cx| {
                    if Instant::now() >= request.deadline
                        || !app
                            .agent
                            .connection
                            .as_ref()
                            .is_some_and(|active| active.id == id)
                        || !app
                            .explorer
                            .folder
                            .as_ref()
                            .is_some_and(|current| Arc::ptr_eq(current, &folder))
                    {
                        return Err(Failure::Message(
                            "Agent access changed. Reconnect before retrying.",
                        ));
                    }
                    let result = app.agent_command(
                        command,
                        &folder,
                        single.as_ref().unwrap_or(&index),
                        w,
                        cx,
                    );
                    if let Some(connection) = &mut app.agent.connection {
                        let outcome = if result.is_ok() { "OK" } else { "Failed" };
                        connection.activity = Some(format!(
                            "{}, {}, {outcome}",
                            chrono::Local::now().format("%H:%M"),
                            request.name
                        ));
                        cx.notify();
                    }
                    result
                }) else {
                    break;
                };
                let _ = request.result.send(result);
            }
        });
        self.agent.connection = Some(Connection {
            format: ConfigFormat::default(),
            server,
            id,
            _pump: pump,
            activity: None,
            codex: codex::Status::Idle,
        });
        Ok(())
    }

    pub(in crate::standalone) fn agent_enabled(&self) -> bool {
        self.agent.connection.is_some()
    }

    pub(in crate::standalone) fn agent_mode(&self) -> usize {
        self.agent.mode as usize
    }

    pub(in crate::standalone) fn set_agent_mode(&mut self, choice: usize, cx: &mut Context<Self>) {
        if self.agent_enabled() {
            return;
        }
        self.agent.mode = match choice {
            0 => Mode::Tasks,
            1 => Mode::Read,
            2 => Mode::Full,
            _ => return,
        };
        self.refresh_provider_settings(cx);
    }

    pub(in crate::standalone) fn agent_activity(&self) -> Option<&str> {
        self.agent.connection.as_ref()?.activity.as_deref()
    }

    pub(in crate::standalone) fn agent_config_format(&self) -> ConfigFormat {
        self.agent
            .connection
            .as_ref()
            .map(|c| c.format)
            .unwrap_or_default()
    }

    pub(in crate::standalone) fn set_agent_config_format(
        &mut self,
        format: ConfigFormat,
        cx: &mut Context<Self>,
    ) {
        if let Some(grant) = &mut self.agent.connection {
            grant.format = format;
            self.refresh_provider_settings(cx);
        }
    }

    pub(in crate::standalone) fn show_agent_settings(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_provider_settings("Obim MCP", "Agent access", w, cx);
    }

    pub(in crate::standalone) fn copy_agent_configuration(&self, cx: &mut Context<Self>) -> bool {
        let Some(grant) = &self.agent.connection else {
            return false;
        };
        let configuration = match grant.format {
            ConfigFormat::Json => grant.server.json_configuration(),
            ConfigFormat::Toml => grant.server.configuration(),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(configuration));
        true
    }

    pub(in crate::standalone) fn set_agent_access(
        &mut self,
        enabled: bool,
        field: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.agent_enabled() == enabled {
            return;
        }
        if enabled {
            self.confirm_agent_access(None, field, w, cx);
        } else {
            self.agent.connection = None;
            self.refresh_provider_settings(cx);
        }
    }

    pub(in crate::standalone) fn codex_added(&self) -> bool {
        self.agent
            .connection
            .as_ref()
            .is_some_and(|c| c.codex == codex::Status::Added)
    }

    pub(in crate::standalone) fn codex_pending(&self) -> bool {
        self.agent
            .connection
            .as_ref()
            .is_some_and(|c| c.codex == codex::Status::Saving)
    }

    pub(in crate::standalone) fn add_to_codex(
        &mut self,
        field: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.codex_pending() {
            return;
        }
        #[cfg(not(test))]
        let home = codex::home();
        // Test windows must never read or write the developer's Codex profile.
        #[cfg(test)]
        let home = self.agent.codex_home.clone();
        let Some(home) = home else {
            Self::error(
                "Couldn’t locate Codex settings",
                "Use an absolute CODEX_HOME path or copy the TOML manually.",
                w,
                cx,
            );
            return;
        };
        self.confirm_agent_access(Some(home), field, w, cx);
    }

    fn confirm_agent_access(
        &mut self,
        codex_home: Option<PathBuf>,
        field: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let previous = self.agent.connection.as_ref().map(|c| c.id);
        let mode = self.agent.mode;
        let (title, scope) = mode.prompt();
        let mut detail = format!(
            "{}\n\n{scope} Access is local to this Mac and ends when you change workspaces or quit.",
            folder.path.display()
        );
        let (title, button) = if let Some(home) = &codex_home {
            detail.push_str(&format!("\n\nObim will save the local server URL and private token in {}. Codex can send results to its model provider.", home.join("config.toml").display()));
            ("Add this workspace to Codex?", "Add to Codex")
        } else {
            (title, "Enable access")
        };
        let response = w.prompt(
            PromptLevel::Warning,
            title,
            Some(&detail),
            &[PromptButton::cancel("Cancel"), PromptButton::new(button)],
            cx,
        );
        cx.spawn_in(w, async move |app, cx| {
            if !matches!(response.await, Ok(1)) {
                return;
            }
            let _ = app.update_in(cx, |app, w, cx| {
                if app.busy
                    || app.agent.mode != mode
                    || app.agent.connection.as_ref().map(|c| c.id) != previous
                    || app.codex_pending()
                    || app.explorer.opening.is_some()
                    || app.provider_settings_id() != Some(field)
                    || !app
                        .explorer
                        .folder
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(active, &folder))
                {
                    return;
                }
                if previous.is_none()
                    && let Err(error) = app.listen_for_agents(transport::PORT, w, cx)
                {
                    Self::error("Couldn’t enable agent access", &error.to_string(), w, cx);
                    return;
                }
                if let Some(home) = codex_home {
                    app.install_codex(home, previous.is_none(), w, cx);
                }
                app.refresh_provider_settings(cx);
            });
        })
        .detach();
    }

    fn install_codex(
        &mut self,
        home: PathBuf,
        new_grant: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(grant) = &mut self.agent.connection else {
            return;
        };
        let id = grant.id;
        grant.codex = codex::Status::Saving;
        let config = grant.server.configuration();
        let prepared = cx
            .background_executor()
            .spawn(async move { codex::Install::prepare(&home, &config) });
        cx.spawn_in(w, async move |app, cx| {
            let result = prepared.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let Some(grant) = app.agent.connection.as_mut().filter(|c| c.id == id) else {
                    return;
                };
                match result.and_then(codex::Install::publish) {
                    Ok(()) => grant.codex = codex::Status::Added,
                    Err(error) => {
                        if new_grant {
                            app.agent.connection = None;
                        } else {
                            grant.codex = codex::Status::Idle;
                        }
                        Self::error("Couldn’t add Obim to Codex", &error.to_string(), w, cx);
                    }
                }
                app.refresh_provider_settings(cx);
            });
        })
        .detach();
    }
}

#[cfg(all(test, feature = "markdown-check"))]
impl AppView {
    pub(in crate::standalone) fn agent_fixture_call(
        &mut self,
        name: &str,
        input: Value,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Value {
        let folder = self.explorer.folder.clone().unwrap();
        let mut index = TaskIndex::default();
        Command::parse(name, &input)
            .map_err(Failure::Message)
            .and_then(|mut command| {
                let sources = match &command {
                    Command::Search(search) => Some(self.search_sources(search, cx)),
                    _ => None,
                };
                let single = command
                    .prepare(
                        &folder,
                        &mut index,
                        sources,
                        Instant::now() + std::time::Duration::from_secs(30),
                    )
                    .unwrap();
                self.agent_command(command, &folder, single.as_ref().unwrap_or(&index), w, cx)
            })
            .unwrap_or_else(Failure::json)
    }

    pub(in crate::standalone) fn agent_fixture_codex_home(&mut self, home: PathBuf) {
        self.agent.codex_home = Some(home);
    }

    pub(in crate::standalone) fn agent_fixture_configuration(&self) -> Option<String> {
        self.agent
            .connection
            .as_ref()
            .map(|grant| grant.server.configuration())
    }
}
