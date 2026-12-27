//! Run only the signed sibling helper. No shell, workspace executables,
//! event arguments, stdin inherited from the app or unbounded output.
use super::protocol::{Failure, Reply, Request};
use async_channel::Sender;
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const RESPONSE_LIMIT: u64 = 16 * 1024 * 1024;

pub(super) trait Provider: Send + Sync {
    fn perform(&self, request: &Request) -> Result<Reply, Failure>;
    /// The subscription owns the child's stdin. Dropping it signals EOF.
    fn watch(&self, events: Sender<Result<(), String>>) -> Result<Box<dyn Send>, String>;
}

pub(super) struct Native;

fn helper() -> Result<PathBuf, Failure> {
    let path = std::env::current_exe()
        .map_err(Failure::before)?
        .with_file_name("apple-calendar");
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(Failure::before(
            "Apple Calendar support is missing. Rebuild or reinstall Obim Editor.",
        ));
    }
    Ok(path)
}

fn launch(watch: bool) -> Result<(Child, ChildStdin), Failure> {
    let mut command = Command::new(helper()?);
    if watch {
        command.arg("--watch-changes");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(Failure::before)?;
    let input = child.stdin.take().expect("piped stdin");
    Ok((child, input))
}

impl Provider for Native {
    fn perform(&self, request: &Request) -> Result<Reply, Failure> {
        let data = serde_json::to_vec(request).map_err(Failure::before)?;
        if data.len() > 64 * 1024 {
            return Err(Failure::before("The Calendar request is too large."));
        }
        let (mut child, mut input) = launch(false)?;
        let output = child.stdout.take().expect("piped stdout");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let response = (|| {
                input.write_all(&data)?;
                drop(input);
                let mut bytes = Vec::new();
                output.take(RESPONSE_LIMIT + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > RESPONSE_LIMIT {
                    return Err(std::io::Error::other(
                        "Too many events to display. Choose fewer calendars.",
                    ));
                }
                Ok(bytes)
            })();
            let _ = tx.send(response);
        });
        let timeout = if matches!(request, Request::Connect) {
            120
        } else {
            30
        };
        let result = rx.recv_timeout(Duration::from_secs(timeout));
        if !matches!(result, Ok(Ok(_))) {
            let _ = child.kill();
        }
        let status = child.wait().map_err(Failure::uncertain)?;
        let bytes = result
            .map_err(|_| {
                Failure::uncertain(
                    "Calendar did not respond. Check its permission in System Settings.",
                )
            })?
            .map_err(Failure::uncertain)?;
        if !status.success() {
            return Err(Failure::uncertain(
                "Calendar ended unexpectedly. Check the event in Apple Calendar.",
            ));
        }
        serde_json::from_slice::<Reply>(&bytes)
            .map_err(Failure::uncertain)?
            .checked(request)
    }

    fn watch(&self, events: Sender<Result<(), String>>) -> Result<Box<dyn Send>, String> {
        let (mut child, input) = launch(true).map_err(|e| e.message)?;
        thread::spawn(move || {
            let mut reader = BufReader::new(child.stdout.take().expect("piped stdout"));
            let error = loop {
                let mut message = String::new();
                if !matches!(
                    reader.by_ref().take(32_769).read_line(&mut message),
                    Ok(1..=32_768)
                ) {
                    break "Live Calendar updates stopped. Refresh to reconnect.".to_owned();
                }
                let Ok(value) = serde_json::from_str::<serde_json::Value>(&message) else {
                    break "Calendar sent an invalid update.".to_owned();
                };
                match value["type"].as_str() {
                    Some("ready" | "changed") => {
                        // Catch changes made between the initial read and the
                        // helper subscribing. One refresh covers a whole burst.
                        let _ = events.try_send(Ok(()));
                    }
                    _ => {
                        break value["error"]
                            .as_str()
                            .unwrap_or("Calendar updates are unavailable.")
                            .to_owned();
                    }
                }
            };
            let _ = child.kill();
            let _ = child.wait();
            let _ = events.send_blocking(Err(error));
        });
        Ok(Box::new(input))
    }
}
