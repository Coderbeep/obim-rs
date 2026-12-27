//! The native bridge is the sole EventKit boundary. Only an explicit Connect
//! action requests access. Watches and subsequent list snapshots are passive.
mod watch;
pub(super) use watch::{Watch, WatchEvent};

use super::{
    Result,
    model::{List, Snapshot},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Choices {
    pub lists: Vec<List>,
    pub default_source_id: Option<String>,
    pub sources: Vec<Source>,
}

#[derive(Deserialize)]
pub(super) struct Source {
    pub id: String,
    pub title: String,
}

pub(super) trait Provider: Send + Sync {
    fn request(&self, input: Value) -> Result<Value>;

    fn connect(&self) -> Result<Choices> {
        let response =
            self.request(json!({"type":"snapshot","calendarIds":[],"requestAccess":true}))?;
        let mut choices: Choices = serde_json::from_value(response["snapshot"].clone())
            .map_err(|_| "Couldn’t read Apple Reminders lists.")?;
        choices.lists.retain(List::identifiable);
        choices
            .lists
            .sort_by_key(|list| (list.source_title.to_lowercase(), list.title.to_lowercase()));
        choices
            .sources
            .retain(|source| !source.id.is_empty() && !source.title.trim().is_empty());
        choices.sources.sort_by_key(|source| {
            (
                Some(&source.id) != choices.default_source_id.as_ref(),
                source.title.to_lowercase(),
            )
        });
        Ok(choices)
    }

    fn snapshot(&self, list: &List) -> Result<Snapshot> {
        list.check()?;
        let reply = self.request(
            json!({"type":"section-snapshot","calendarId":list.id,"sourceId":list.source_id}),
        )?;
        Snapshot::decode(&reply, list)
    }

    fn create_list(&self, source: &str, title: &str) -> Result<List> {
        let reply =
            self.request(json!({"type":"create-section-list","sourceId":source,"title":title}))?;
        let list: List = serde_json::from_value(reply["list"].clone())
            .map_err(|_| "Check Apple Reminders for the newly created list.")?;
        list.check()?;
        if list.source_id != source || list.title != title {
            return Err("Apple returned a different list. Review the connection.".into());
        }
        Ok(list)
    }
}

pub(super) struct Native;

fn helper() -> Result<Command> {
    if cfg!(test) {
        return Err("Real Reminders access is unavailable in tests.".into());
    }
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("apple-reminders");
    if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(
            "The Reminders helper is unavailable. Use the packaged Obim Editor app.".into(),
        );
    }
    let mut command = Command::new(path);
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    Ok(command)
}

pub(super) fn encode_request(input: &Value) -> Result<Vec<u8>> {
    let data = serde_json::to_vec(input).map_err(|e| e.to_string())?;
    if data.len() > 1024 * 1024 {
        return Err("The Reminders request exceeds 1 MiB. Shorten the note before syncing.".into());
    }
    Ok(data)
}

impl Provider for Native {
    fn request(&self, input: Value) -> Result<Value> {
        let data = encode_request(&input)?;
        let mut child = helper()?
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let io = thread::spawn(move || {
            stdin.write_all(&data)?;
            drop(stdin);
            let mut bytes = vec![];
            stdout.take(32 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
            Ok::<_, std::io::Error>(bytes)
        });
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(Some(_)) => {
                    return Err(
                        "The Reminders helper stopped. Check the list before retrying.".into(),
                    );
                }
                Ok(None) if start.elapsed() < Duration::from_secs(90) => {
                    thread::sleep(Duration::from_millis(25))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("The Reminders helper timed out. Review its last operation before retrying.".into());
                }
            }
        }
        let bytes = io
            .join()
            .map_err(|_| "The Reminders helper stopped.")?
            .map_err(|e| e.to_string())?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("The selected Reminders list is too large to verify.".into());
        }
        let response: Value =
            serde_json::from_slice(&bytes).map_err(|_| "The Reminders response was incomplete.")?;
        if response["success"] != true {
            return Err(response["error"]
                .as_str()
                .unwrap_or("Apple Reminders is unavailable.")
                .to_owned());
        }
        Ok(response)
    }
}
