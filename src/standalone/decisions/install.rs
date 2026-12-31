//! Fetch only this release's pinned artifacts. The installer does not use a
//! shell, a system Python, Git, an existing uv cache or a Hugging Face login.
use super::{
    Installation, Manage, Progress, kev,
    storage::{self, Runtime},
    worker::Worker,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const UV: &str =
    "https://github.com/astral-sh/uv/releases/download/0.12.5/uv-aarch64-apple-darwin.tar.gz";
const UV_SHA: &str = "5bb0e5fe008a773c3dbcb97ff79cd89e1241464fe9d2f986d52ad8f1b037bd62";
const SOURCE: &str = "6b719c3c3f367295f6ef336f4f751cf5ff970abc";
const SOURCE_SHA: &str = "94176d4f2fb7942a491f8a2134bf92b93ef27632c3ba169e79704e68ae3c2934";
const ADAPTER: &str = "jaredpalmer/kev-0.8b/resolve/bf75a6a8848ea6960ff2ed108d9ed44c2941174f";
const BASE: &str = "Qwen/Qwen3.5-0.8B-Base/resolve/dc7cdfe2ee4154fa7e30f5b51ca41bfa40174e68";
const SPACE: &str = "Make 6 GB of space available on this Mac, then try again.";
const WRITE: &str = "Couldn’t write the Kev files. Check storage and permissions, then try again.";
pub(super) const CANCELLED: &str = "Download cancelled.";

pub(super) struct Job<'a> {
    pub cancelled: &'a AtomicBool,
    pub report: &'a dyn Fn(Progress),
}

impl Job<'_> {
    fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }

    fn progress(&self, message: impl Into<String>, fraction: Option<f32>, cancellable: bool) {
        let message = message.into();
        #[cfg(test)]
        if (fraction.is_none() && !message.contains(" MB")) || fraction == Some(1.) {
            eprintln!("{message}");
        }
        (self.report)(Progress {
            message,
            fraction,
            cancellable,
        });
    }

    pub(super) fn run(
        &self,
        root: &Path,
        expected: Installation,
        action: Manage,
    ) -> Result<Option<String>, String> {
        let _lock = storage::lock(root)?;
        let (found, previous) = storage::inspect(root);
        if found != expected
            || (matches!(previous, Some(Runtime::Managed(_)))
                && previous != super::worker::current())
        {
            return Err("The Kev installation changed. Review it and try again.".into());
        }
        if action == Manage::Remove {
            self.progress("Removing Kev…", None, false);
            kev::replace(Some(Runtime::Broken), None);
            let result = storage::remove(root);
            kev::replace(storage::inspect(root).1, None);
            result?;
            return Ok(Some("Kev removed. Built-in rules are available.".into()));
        }
        if !matches!(action, Manage::Download | Manage::Update) || !super::supported() {
            return Err("Kev requires Apple silicon and macOS 14 or later.".into());
        }
        self.check()?;
        let slot = storage::stage(root)?;
        if let Ok(stat) = rustix::fs::statvfs(root)
            && stat.f_bavail.saturating_mul(stat.f_frsize) < 6_000_000_000
        {
            return Err(SPACE.into());
        }
        self.dependencies(slot.path())?;
        self.progress("Preparing verified model files…", None, true);
        self.weights(slot.path(), previous.as_ref())?;
        self.check()?;
        self.progress("Starting Kev and testing an offline decision…", None, false);
        let runtime = Runtime::Managed(slot.path().to_owned());
        let worker = Worker::start_at(&runtime).map_err(
            |_| "Kev couldn’t start on this Mac. Close other memory-intensive apps and try again.",
        )?;
        self.check()?;
        self.progress("Finishing installation…", Some(1.), false);
        // Keep the old selection and the old files until the staged worker
        // has answered. No subsequent request may use the retiring process.
        kev::replace(Some(Runtime::Broken), None);
        match storage::activate(root, slot) {
            Ok(warning) => {
                kev::replace(Some(runtime), Some(worker));
                Ok(warning)
            }
            Err(error) => {
                kev::replace(previous, None);
                Err(error)
            }
        }
    }

    fn dependencies(&self, slot: &Path) -> Result<(), String> {
        let scratch = tempfile::tempdir_in(slot).map_err(|_| WRITE)?;
        let tmp = scratch.path();
        let source = slot.join("source");
        let home = slot.join("home");
        fs::create_dir(&source)
            .and_then(|_| fs::create_dir(&home))
            .map_err(|_| WRITE)?;
        self.progress("Downloading the installer…", None, true);
        let archive = tmp.join("uv.tar.gz");
        self.download(UV, &archive, UV_SHA, 64_000_000, |_| {})?;
        let mut tar = clean("/usr/bin/tar");
        tar.current_dir(tmp)
            .arg("-xzf")
            .arg(&archive)
            .arg("uv-aarch64-apple-darwin/uv");
        self.run_child(&mut tar, 120, || {}, "Couldn’t unpack the Kev installer.")?;

        self.progress("Downloading Kev 0.8B…", None, true);
        let archive = tmp.join("kev.tar.gz");
        self.download(
            &format!("https://codeload.github.com/jaredpalmer/kev/tar.gz/{SOURCE}"),
            &archive,
            SOURCE_SHA,
            256_000_000,
            |bytes| {
                self.progress(
                    format!("Downloading Kev 0.8B ({:.0} MB)…", bytes as f64 / 1e6),
                    None,
                    true,
                )
            },
        )?;
        let mut tar = clean("/usr/bin/tar");
        tar.current_dir(&source)
            .arg("-xzf")
            .arg(&archive)
            .arg("--strip-components=1");
        for name in ["kev", "pyproject.toml", "uv.lock", "LICENSE", "README.md"] {
            tar.arg(format!("kev-{SOURCE}/{name}"));
        }
        self.run_child(&mut tar, 120, || {}, "Couldn’t unpack Kev.")?;

        self.progress("Installing private Python and MLX libraries…", None, true);
        // No builds or editable project installation. All wheels are checked
        // against the frozen upstream lock. The bridge imports source/kev.
        let mut uv = clean(tmp.join("uv-aarch64-apple-darwin/uv"));
        uv.current_dir(&source)
            .env("HOME", &home)
            .env("TMPDIR", tmp)
            .env("UV_PYTHON_INSTALL_DIR", slot.join("python"))
            .env("UV_CACHE_DIR", tmp.join("cache"))
            .env("UV_HTTP_TIMEOUT", "120")
            .args([
                "sync",
                "--no-config",
                "--managed-python",
                "--python",
                "3.13",
                "--frozen",
                "--extra",
                "serve",
                "--no-dev",
                "--no-build",
                "--no-install-project",
                "--link-mode",
                "copy",
            ]);
        self.run_child(
            &mut uv,
            1800,
            || {},
            "Couldn’t install Python or MLX. Check your connection and free space, then try again.",
        )?;
        scratch.close().map_err(|_| WRITE)?;
        Ok(())
    }

    fn weights(&self, slot: &Path, previous: Option<&Runtime>) -> Result<(), String> {
        let weights = include_str!("weights.txt").lines().map(|line| {
            let mut fields = line.split_whitespace();
            let sha = fields.next().unwrap();
            let size = fields.next().unwrap().parse::<u64>().unwrap();
            (sha, size, fields.next().unwrap())
        });
        let total: u64 = weights.clone().map(|(_, n, _)| n).sum();
        let mut done = 0;
        for (sha, size, relative) in weights {
            self.check()?;
            let (kind, name) = relative.split_once('/').unwrap();
            let dest = slot.join(relative);
            fs::create_dir_all(dest.parent().unwrap()).map_err(|_| WRITE)?;
            let report = |bytes: u64| {
                let fraction = (done + bytes.min(size)) as f32 / total as f32;
                self.progress(
                    format!(
                        "Preparing model files ({:.0} of {} MB)",
                        (done + bytes) as f64 / 1e6,
                        total / 1_000_000
                    ),
                    Some(fraction),
                    true,
                );
            };
            report(0);
            let mut reused = false;
            if let Some(Runtime::Managed(old)) = previous {
                let file = old.join(relative);
                if file
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() == size)
                    && fs::copy(&file, &dest).is_ok()
                {
                    reused = self.verified(&dest, sha)?;
                }
            }
            if !reused {
                let repo = if kind == "base" { BASE } else { ADAPTER };
                let url = format!("https://huggingface.co/{repo}/{name}");
                self.download(&url, &dest, sha, size, report)?;
            }
            done += size;
        }
        Ok(())
    }

    fn verified(&self, file: &Path, expected: &str) -> Result<bool, String> {
        let mut input = fs::File::open(file).map_err(|_| WRITE)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; 1024 * 1024];
        loop {
            self.check()?;
            let count = input.read(&mut buf).map_err(|_| WRITE)?;
            if count == 0 {
                break;
            }
            hash.update(&buf[..count]);
        }
        Ok(format!("{:x}", hash.finalize()) == expected)
    }

    fn download(
        &self,
        url: &str,
        dest: &Path,
        sha: &str,
        max: u64,
        progress: impl Fn(u64),
    ) -> Result<(), String> {
        let mut cmd = clean("/usr/bin/curl");
        cmd.args([
            "--disable",
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--max-redirs",
            "8",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "20",
            "--retry",
            "2",
            "--speed-limit",
            "1024",
            "--speed-time",
            "90",
            "--max-filesize",
            &max.to_string(),
            "--output",
        ])
        .arg(dest)
        .arg(url);
        self.run_child(
            &mut cmd,
            3600,
            || {
                if let Ok(meta) = dest.metadata() {
                    progress(meta.len())
                }
            },
            "Couldn’t download Kev. Check your internet connection and try again.",
        )?;
        if !self.verified(dest, sha)? {
            return Err("The download didn’t match the expected release. No changes were made. Try again or update Obim.".into());
        }
        Ok(())
    }

    fn run_child(
        &self,
        command: &mut Command,
        seconds: u64,
        tick: impl Fn(),
        message: &str,
    ) -> Result<(), String> {
        self.check()?;
        let mut child = command.spawn().map_err(|_| message.to_owned())?;
        let start = Instant::now();
        loop {
            if self.cancelled.load(Ordering::Acquire)
                || start.elapsed() > Duration::from_secs(seconds)
            {
                let _ = child.kill();
                let _ = child.wait();
                self.check()?;
                return Err(
                    "Setup timed out. Check your internet connection and try again.".into(),
                );
            }
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_status)) => {
                    #[cfg(test)]
                    eprintln!(
                        "Installer step {:?} exited {_status}",
                        command.get_program()
                    );
                    return Err(message.into());
                }
                Ok(None) => tick(),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(message.into());
                }
            }
            thread::sleep(Duration::from_millis(150));
        }
    }
}

fn clean(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(if cfg!(test) {
            Stdio::inherit()
        } else {
            Stdio::null()
        });
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_transfer_is_reaped_without_waiting_for_its_timeout() {
        let cancelled = AtomicBool::new(false);
        let job = Job {
            cancelled: &cancelled,
            report: &|_| {},
        };
        let mut sleep = clean("/bin/sleep");
        sleep.arg("20");
        let start = Instant::now();
        let reply = job.run_child(
            &mut sleep,
            25,
            || cancelled.store(true, Ordering::Release),
            "sleep",
        );
        assert_eq!(reply, Err(CANCELLED.into()));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn reject_corruption_and_cancellation_during_verification() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("model");
        let cancelled = AtomicBool::new(false);
        let job = Job {
            cancelled: &cancelled,
            report: &|_| {},
        };
        let digest = format!("{:x}", Sha256::digest(b"original"));
        fs::write(&path, "original").unwrap();
        assert!(job.verified(&path, &digest).unwrap());
        fs::write(&path, "modified").unwrap();
        assert!(!job.verified(&path, &digest).unwrap());
        cancelled.store(true, Ordering::Release);
        assert_eq!(job.verified(&path, &digest), Err(CANCELLED.into()));
    }

    #[test]
    fn stale_remove_and_cancelled_update_leave_the_existing_installation_alone() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("Kev");
        let marker = root.join("installed");
        fs::create_dir(root).unwrap();
        fs::write(&marker, b"unrecognized").unwrap();
        let cancelled = AtomicBool::new(false);
        let job = Job {
            cancelled: &cancelled,
            report: &|_| {},
        };
        assert!(
            job.run(root, Installation::Current, Manage::Remove)
                .is_err()
        );
        assert_eq!(fs::read(&marker).unwrap(), b"unrecognized");
        if super::super::supported() {
            cancelled.store(true, Ordering::Release);
            assert_eq!(
                job.run(root, Installation::Broken, Manage::Update),
                Err(CANCELLED.into())
            );
            assert_eq!(fs::read(&marker).unwrap(), b"unrecognized");
        }
    }
}
