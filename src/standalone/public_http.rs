//! Both article imports and optional website thumbnails accept untrusted
//! URLs. Validate every DNS answer before pinning this connection to them.
use std::{
    io::{self, Read, Write},
    net::{IpAddr, ToSocketAddrs},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(super) fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !matches!(
                    ip.octets(),
                    [0 | 224..=255, ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                        | [198, 18..=19, ..]
                )
        }
        // Global unicast only. Exclude transition and documentation ranges.
        IpAddr::V6(ip) => {
            matches!(ip.segments(), [0x2000..=0x3fff, ..])
                && !matches!(
                    ip.segments(),
                    [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002 | 0x3fff, ..]
                )
        }
    }
}

pub(super) fn domain(host: &str) -> bool {
    host.contains('.')
        && !host.ends_with(".localhost")
        && !host.ends_with(".local")
        // The hostname also occupies the first field of curl --resolve.
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-') && !label.ends_with('-')
                && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

pub(super) fn resolve(
    host: &str,
    port: u16,
    deadline: Instant,
    cancelled: impl Fn() -> bool,
) -> io::Result<Vec<IpAddr>> {
    if !domain(host) || cancelled() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let deadline = deadline.min(Instant::now() + Duration::from_secs(5));
    let host = host.to_owned();
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("public-resource-dns".into())
        .spawn(move || {
            let _ = tx.send(
                (host.as_str(), port)
                    .to_socket_addrs()
                    .map(|addresses| addresses.map(|a| a.ip()).collect()),
            );
        })?;
    loop {
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match rx.recv_timeout(remaining.min(Duration::from_millis(40))) {
            Ok(addresses) => return addresses,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::ErrorKind::AddrNotAvailable.into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (),
        }
    }
}

pub(super) fn pins(addresses: &[IpAddr]) -> Option<String> {
    if addresses.is_empty() || addresses.iter().any(|ip| !public(*ip)) {
        return None;
    }
    Some(
        addresses
            .iter()
            .map(|ip| match ip {
                IpAddr::V4(ip) => ip.to_string(),
                IpAddr::V6(ip) => format!("[{ip}]"),
            })
            .collect::<Vec<_>>()
            .join(","),
    )
}

/// Start with no proxies, user configuration, redirects, cookies or HTTP
/// authentication. Callers must constrain protocols and pin the destination.
pub(super) fn curl() -> Command {
    let mut command = Command::new("/usr/bin/curl");
    command.env_clear().args([
        "--disable",
        "--silent",
        "--globoff",
        "--noproxy",
        "*",
        "--user-agent",
        "Obim/1.0",
        "--connect-timeout",
        "5",
    ]);
    command
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

/// One background worker owns a sequence of HTTPS hops. The UI can interrupt
/// a blocked read without waiting on the child or keeping the dialog alive.
#[derive(Default)]
pub(super) struct Transfer {
    cancelled: AtomicBool,
    process: Mutex<Option<Child>>,
}

impl Transfer {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(process) = self.process.lock().unwrap().as_mut() {
            let _ = process.kill();
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn check(&self) -> io::Result<()> {
        if self.cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }

    pub fn read(
        &self,
        mut command: Command,
        url: &url::Url,
        max: usize,
    ) -> io::Result<(ExitStatus, Vec<u8>)> {
        self.check()?;
        let mut child = command.spawn()?;
        let mut input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        *self.process.lock().unwrap() = Some(child);
        let mut raw = Vec::new();
        // Recheck after registering the child so cancellation during spawn
        // cannot start a request. Keep URLs out of arguments, logs and files.
        let result = (|| {
            self.check()?;
            let url = url.as_str().replace('\\', "\\\\").replace('"', "\\\"");
            writeln!(input, "url = \"{url}\"")?;
            drop(input);
            output.take((max + 1) as u64).read_to_end(&mut raw)
        })();
        let mut child = self.process.lock().unwrap().take().unwrap();
        if result.is_err() || raw.len() > max {
            let _ = child.kill();
        }
        let status = child.wait()?;
        self.check()?;
        result?;
        if raw.len() > max {
            return Err(io::Error::other("The download exceeds the size limit."));
        }
        Ok((status, raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_one_url_on_stdin_and_bounds_the_response_without_network_access() {
        let inert = || {
            let mut command = Command::new("/bin/cat");
            command
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::piped());
            command
        };
        let request = Transfer::default();
        let url = url::Url::parse("https://provider.test/document?ticket=synthetic").unwrap();
        let (status, received) = request.read(inert(), &url, 1024).unwrap();
        assert!(status.success());
        assert_eq!(received, format!("url = \"{url}\"\n").as_bytes());
        assert!(request.read(inert(), &url, 4).is_err());
        request.cancel();
        let error = request.read(inert(), &url, 1024).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn cancellation_interrupts_a_blocked_transport_without_waiting_for_its_deadline() {
        // An inert child waiting on its private stdin. No network or user
        // files are involved. The worker remains responsible for reaping.
        let process = Command::new("/bin/cat")
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let request = Transfer::default();
        *request.process.lock().unwrap() = Some(process);
        request.cancel();
        let mut process = request.process.lock().unwrap().take().unwrap();
        assert!(request.cancelled());
        assert!(!process.wait().unwrap().success());
    }
}
