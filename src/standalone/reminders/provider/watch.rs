//! Passive EventKit notifications. The background owner waits for startup,
//! then blocks until a frame or cancellation. The UI never waits for a child.
use super::{Result, helper};
use async_channel::{Receiver, Sender};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Read},
    process::Stdio,
    sync::mpsc,
    thread,
    time::Duration,
};

const STARTUP: Duration = Duration::from_secs(15);
const MAX_FRAME: u64 = 16 * 1024;
const INVALID: &str = "Reminders sent an invalid update. Sync again to reconnect.";
const STOPPED: &str = "Reminders notifications stopped. Sync again to reconnect.";
const TIMEOUT: &str = "Reminders notifications did not start. Sync again to reconnect.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    Ready,
    Changed,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Frame {
    Ready,
    Changed,
    Error { error: String },
}

fn next_frame(input: &mut impl BufRead, ready: bool) -> Result<WatchEvent> {
    let mut bytes = Vec::new();
    let len = input
        .take(MAX_FRAME + 1)
        .read_until(b'\n', &mut bytes)
        .map_err(|_| STOPPED)?;
    if len == 0 {
        return Err(STOPPED.into());
    }
    if len as u64 > MAX_FRAME || !bytes.ends_with(b"\n") {
        return Err(INVALID.into());
    }
    match serde_json::from_slice(&bytes).map_err(|_| INVALID)? {
        Frame::Ready if !ready => Ok(WatchEvent::Ready),
        Frame::Changed if ready => Ok(WatchEvent::Changed),
        Frame::Error { error }
            if !error.trim().is_empty() && error.encode_utf16().count() <= 4096 =>
        {
            Err(error)
        }
        _ => Err(INVALID.into()),
    }
}

#[derive(Debug)]
enum Signal {
    Frame(Result<WatchEvent>),
    Stop,
}

pub struct Watch {
    stop: mpsc::SyncSender<Signal>,
    events: Sender<Result<WatchEvent>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        // If a frame is already queued it will wake the owner, which also
        // checks the closed event channel before processing any more frames.
        self.events.close();
        let _ = self.stop.try_send(Signal::Stop);
    }
}

fn relay(
    signals: mpsc::Receiver<Signal>,
    events: &Sender<Result<WatchEvent>>,
    startup: Duration,
) -> Result<()> {
    let mut next = signals.recv_timeout(startup).map_err(|e| match e {
        mpsc::RecvTimeoutError::Disconnected => STOPPED,
        mpsc::RecvTimeoutError::Timeout => TIMEOUT,
    })?;
    while let Signal::Frame(event) = next {
        let event = event?;
        if events.is_closed() {
            break;
        }
        // Ready and at least one change fit together. A single future
        // snapshot covers any further notifications in this burst.
        let _ = events.try_send(Ok(event));
        next = signals.recv().map_err(|_| STOPPED)?;
    }
    Ok(())
}

impl Watch {
    pub fn start() -> Result<(Self, Receiver<Result<WatchEvent>>)> {
        let mut child = helper()?
            .arg("--watch-changes")
            // Retain stdin in the child handle. EOF ends a watcher even
            // when the app exits before its normal shutdown path.
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut output = BufReader::new(child.stdout.take().expect("piped stdout"));
        let (stop, signals) = mpsc::sync_channel(1);
        let (events, receiver) = async_channel::bounded(2);
        let watch = Self {
            stop: stop.clone(),
            events: events.clone(),
        };
        thread::spawn(move || {
            let mut ready = false;
            loop {
                let frame = next_frame(&mut output, ready);
                let failed = frame.is_err();
                if stop.send(Signal::Frame(frame)).is_err() || failed {
                    return;
                }
                ready = true;
            }
        });
        thread::spawn(move || {
            let result = relay(signals, &events, STARTUP);
            let _ = child.kill();
            let _ = child.wait();
            if let Err(message) = result {
                let _ = events.send_blocking(Err(message));
            }
            events.close();
        });
        Ok((watch, receiver))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use WatchEvent::*;

    const READY: &str = "{\"type\":\"ready\"}\n";
    const CHANGED: &str = "{\"type\":\"changed\"}\n";

    #[test]
    fn fragmented_and_batched_lines_need_one_ready_before_changes() {
        let wire = format!("{READY}{CHANGED}{CHANGED}");
        let mut reader = BufReader::with_capacity(3, wire.as_bytes());
        assert_eq!(next_frame(&mut reader, false), Ok(Ready));
        assert_eq!(next_frame(&mut reader, true), Ok(Changed));
        assert_eq!(next_frame(&mut reader, true), Ok(Changed));
        assert_eq!(next_frame(&mut reader, true), Err(STOPPED.into()));
        assert_eq!(next_frame(&mut READY.as_bytes(), true), Err(INVALID.into()));
        for invalid in [
            CHANGED,
            READY.trim_end(),
            "{}\n",
            "{\n",
            "{\"type\":\"error\"}\n",
        ] {
            assert_eq!(
                next_frame(&mut invalid.as_bytes(), false),
                Err(INVALID.into())
            );
        }
    }

    #[test]
    fn limits_include_terminator_and_bound_unterminated_input() {
        let padded = format!("{}{READY}", " ".repeat(MAX_FRAME as usize - READY.len()));
        assert_eq!(next_frame(&mut padded.as_bytes(), false), Ok(Ready));
        let oversized = format!(" {padded}");
        assert_eq!(
            next_frame(&mut oversized.as_bytes(), false),
            Err(INVALID.into())
        );
        let no_newline = vec![b' '; MAX_FRAME as usize * 3];
        let mut bytes = no_newline.as_slice();
        assert_eq!(next_frame(&mut bytes, false), Err(INVALID.into()));
        assert_eq!(bytes.len(), no_newline.len() - MAX_FRAME as usize - 1);
    }

    #[test]
    fn bridge_errors_surface_before_and_after_startup_with_utf16_limit() {
        let message = |text: &str| format!("{{\"type\":\"error\",\"error\":\"{text}\"}}\n");
        for ready in [false, true] {
            let valid = "🔕".repeat(2048);
            assert_eq!(
                next_frame(&mut message(&valid).as_bytes(), ready),
                Err(valid)
            );
            for invalid in ["", " ", &"🔕".repeat(2049)] {
                assert_eq!(
                    next_frame(&mut message(invalid).as_bytes(), ready),
                    Err(INVALID.into())
                );
            }
        }
    }

    #[test]
    fn startup_timeout_and_cancellation_do_not_wait_for_a_line() {
        let (stop, signals) = mpsc::sync_channel(1);
        let (events, receiver) = async_channel::bounded(2);
        assert_eq!(relay(signals, &events, Duration::ZERO), Err(TIMEOUT.into()));
        drop(stop);
        for pending in [false, true] {
            let (stop, signals) = mpsc::sync_channel(1);
            let (events, receiver) = async_channel::bounded(2);
            if pending {
                stop.try_send(Signal::Frame(Ok(Ready))).unwrap();
            }
            drop(Watch {
                stop,
                events: events.clone(),
            });
            assert_eq!(relay(signals, &events, STARTUP), Ok(()));
            assert!(receiver.is_closed() && receiver.is_empty());
        }
        assert!(receiver.is_empty());
    }

    #[test]
    fn a_full_queue_coalesces_changes_but_preserves_the_terminal_error() {
        let (tx, signals) = mpsc::sync_channel(5);
        let (events, receiver) = async_channel::bounded(2);
        for event in [Ready, Changed, Changed, Changed] {
            tx.try_send(Signal::Frame(Ok(event))).unwrap();
        }
        tx.try_send(Signal::Frame(Err("Lost access".into())))
            .unwrap();
        assert_eq!(relay(signals, &events, STARTUP), Err("Lost access".into()));
        assert_eq!(receiver.try_recv().unwrap(), Ok(Ready));
        assert_eq!(receiver.try_recv().unwrap(), Ok(Changed));
        assert!(receiver.is_empty());
    }
}
