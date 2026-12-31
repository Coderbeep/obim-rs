//! Optional private MLX worker. No TCP listener, login item or runtime downloads.
//! Only the native app and the explicit benchmark discover a local installation.
use super::{kev::MAX_RESPONSE, storage::Runtime};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::Duration,
};

// Only native startup and explicit management actions change the runtime.
// A broken managed install is still managed and never selects a TCP server.
static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);

pub(super) fn set(runtime: Option<Runtime>) {
    *RUNTIME.lock().unwrap() = runtime;
}

#[cfg(test)]
pub(super) fn detect() -> bool {
    let Some(home) = std::env::home_dir() else {
        return false;
    };
    set(super::storage::inspect(&home.join("Library/Application Support/Obim/Kev")).1);
    installed()
}

pub(super) fn current() -> Option<Runtime> {
    RUNTIME.lock().unwrap().clone()
}

pub(super) fn installed() -> bool {
    RUNTIME.lock().unwrap().is_some()
}

pub(super) struct Worker {
    child: Child,
    stream: BufReader<UnixStream>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    pub(super) fn start() -> io::Result<Self> {
        let runtime = current().ok_or(io::ErrorKind::NotFound)?;
        Self::start_at(&runtime)
    }

    pub(super) fn start_at(runtime: &Runtime) -> io::Result<Self> {
        let mut command = match runtime {
            Runtime::Legacy(python) => {
                let mut cmd = Command::new(python);
                cmd.env_clear()
                    .env("HOME", std::env::home_dir().ok_or(io::ErrorKind::NotFound)?);
                cmd
            }
            Runtime::Managed(slot) => {
                if !super::storage::complete(slot) {
                    return Err(io::Error::other("Incomplete Kev installation"));
                }
                let mut cmd = Command::new(slot.join("source/.venv/bin/python"));
                cmd.env_clear()
                    .env("OBIM_KEV_RUNTIME", slot)
                    .env("HOME", slot.join("home"))
                    .env("HF_HOME", slot.join("home/hf"));
                cmd
            }
            Runtime::Broken => return Err(io::ErrorKind::NotFound.into()),
        };
        let (client, server) = UnixStream::pair()?;
        client.set_read_timeout(Some(Duration::from_secs(45)))?;
        client.set_write_timeout(Some(Duration::from_millis(250)))?;
        let child = command
            .current_dir(Path::new("/"))
            .env("PATH", "/usr/bin:/bin")
            .args(["-I", "-u", "-c", include_str!("worker.py")])
            .stdin(OwnedFd::from(server.try_clone()?))
            .stdout(OwnedFd::from(server))
            .stderr(if cfg!(test) {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()?;
        let mut worker = Self {
            child,
            stream: BufReader::new(client),
        };
        if worker.line()? != b"ready\n" {
            return Err(io::Error::other("Kev initialization failed"));
        }
        worker
            .stream
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(900)))?;
        Ok(worker)
    }

    fn line(&mut self) -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();
        (&mut self.stream)
            .take(MAX_RESPONSE as u64 + 1)
            .read_until(b'\n', &mut buf)?;
        if !buf.ends_with(b"\n") || buf.len() > MAX_RESPONSE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(buf)
    }

    #[cfg(test)]
    pub(super) fn disconnect(&self) {
        self.stream
            .get_ref()
            .shutdown(std::net::Shutdown::Both)
            .unwrap();
    }

    pub(super) fn answer(&mut self, data: &[u8]) -> io::Result<Vec<u8>> {
        self.stream.get_mut().write_all(data)?;
        self.stream.get_mut().write_all(b"\n")?;
        self.line()
    }
}
