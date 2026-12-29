//! Optional private MLX worker. No TCP listener, login item or runtime downloads.
//! Only the native app and the explicit benchmark discover a local installation.
use super::kev::MAX_RESPONSE;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::OnceLock,
    time::Duration,
};

static PYTHON: OnceLock<PathBuf> = OnceLock::new();

pub(super) fn detect() -> bool {
    if installed() {
        return true;
    }
    let Some(home) = std::env::home_dir() else {
        return false;
    };
    let root = home.join("Library/Application Support/Obim/Kev");
    if std::fs::read_to_string(root.join("installed"))
        .as_deref()
        .ok()
        == Some("kev-0.8b@v1.0\n")
    {
        let _ = PYTHON.set(root.join("source/.venv/bin/python"));
    }
    installed()
}

pub(super) fn installed() -> bool {
    PYTHON.get().is_some()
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
        let python = PYTHON.get().ok_or(io::ErrorKind::NotFound)?;
        let (client, server) = UnixStream::pair()?;
        client.set_read_timeout(Some(Duration::from_secs(45)))?;
        client.set_write_timeout(Some(Duration::from_millis(250)))?;
        let child = Command::new(python)
            .current_dir(Path::new("/"))
            .env_clear()
            .env("HOME", std::env::home_dir().ok_or(io::ErrorKind::NotFound)?)
            .env("PATH", "/usr/bin:/bin")
            .args(["-I", "-u", "-c", include_str!("worker.py")])
            .stdin(OwnedFd::from(server.try_clone()?))
            .stdout(OwnedFd::from(server))
            .stderr(Stdio::null())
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
