//! An explicit, per-grant installation in the user's Codex home. Never infer
//! access from the contents of this file or send credentials to a URL in it.
use crate::standalone::disk::Stamp;
use rustix::fs::{OFlags, open};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use toml_edit::{Document, Item};

const NAME: &str = "config.toml";
const LIMIT: u64 = 4 * 1024 * 1024;
const CONFLICT: &str = "Codex already has a different or disabled ‘obim’ server. Review it in config.toml and try again.";
const INVALID: &str = "Check your Codex config.toml for invalid TOML and try again.";
const UNSAFE: &str = "Use a regular Codex configuration file and folder without symbolic links.";
const CHANGED: &str = "Your Codex settings changed. Try Add to Codex again.";

#[derive(Default, PartialEq)]
pub(super) enum Status {
    #[default]
    Idle,
    Saving,
    Added,
}

#[cfg(not(test))]
pub(super) fn home() -> Option<PathBuf> {
    match std::env::var_os("CODEX_HOME").filter(|p| !p.is_empty()) {
        Some(path) => Some(PathBuf::from(path)).filter(|p| p.is_absolute()),
        None => std::env::home_dir().map(|p| p.join(".codex")),
    }
}

fn server<'a>(doc: &'a Document<&str>) -> Option<&'a Item> {
    doc.as_table().get("mcp_servers")?.get("obim")
}

fn authorization(entry: &Item) -> Option<&Item> {
    let headers = entry.get("http_headers")?.as_table_like()?;
    let mut auth = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("authorization"));
    let (_, value) = auth.next()?;
    auth.next().is_none().then_some(value)
}

// Replace only the bearer literal from an earlier Obim installation, including
// the original Copy TOML format. Preserve comments, tool rules and formatting.
fn merge(source: &str, configuration: &str) -> io::Result<String> {
    // Parser diagnostics may contain credentials, so never surface them.
    let doc = Document::parse(source).map_err(|_| io::Error::other(INVALID))?;
    let generated = Document::parse(configuration).expect("Obim generates valid TOML");
    let new = server(&generated).unwrap();
    let mut output = source.to_owned();
    if let Some(old) = server(&doc) {
        let header = authorization(old);
        if old.get("url").and_then(Item::as_str) != new["url"].as_str()
            || old
                .get("enabled")
                .is_some_and(|v| v.as_bool() != Some(true))
            || ["command", "bearer_token_env_var", "env_http_headers"]
                .iter()
                .any(|&key| old.get(key).is_some())
            || !header
                .and_then(Item::as_str)
                .and_then(|s| s.strip_prefix("Bearer "))
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(io::Error::other(CONFLICT));
        }
        let range = header
            .and_then(Item::span)
            .ok_or_else(|| io::Error::other(CONFLICT))?;
        let token = new["http_headers"]["Authorization"].span().unwrap();
        output.replace_range(range, &configuration[token]);
    } else {
        if !output.is_empty() {
            if !output.ends_with('\n') {
                output.push('\n');
            }
            output.push('\n');
        }
        output.push_str(configuration);
    }
    // A dotted key or inline mcp_servers table may prohibit new subtables.
    let result = Document::parse(output.as_str()).map_err(|_| io::Error::other(CONFLICT))?;
    if !server(&result).is_some_and(|entry| {
        entry.get("url").and_then(Item::as_str) == new["url"].as_str()
            && authorization(entry).and_then(Item::as_str)
                == authorization(new).and_then(Item::as_str)
    }) {
        return Err(io::Error::other(CONFLICT));
    }
    Ok(output)
}

fn directory(home: &Path) -> io::Result<(u64, u64)> {
    let meta = fs::symlink_metadata(home)?;
    if !meta.is_dir() {
        return Err(io::Error::other(UNSAFE));
    }
    Ok((meta.dev(), meta.ino()))
}

pub(super) struct Install {
    file: NamedTempFile,
    path: PathBuf,
    parent: (u64, u64),
    original: Option<Stamp>,
}

impl Install {
    // Do the read, parsing and file sync off the UI thread. The private
    // temporary file is discarded if the grant ends before publication.
    pub(super) fn prepare(home: &Path, config: &str) -> io::Result<Self> {
        match fs::DirBuilder::new().mode(0o700).create(home) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let parent = directory(home)?;
        let path = home.join(NAME);
        let mut source = String::new();
        let original = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.permissions().readonly() => {
                return Err(io::Error::other("Your Codex config.toml is read-only."));
            }
            Ok(meta) if meta.is_file() && meta.nlink() == 1 => {
                let stamp = Stamp::of(&meta);
                let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
                let file = File::from(open(&path, flags, rustix::fs::Mode::empty())?);
                if stamp != Stamp::of(&file.metadata()?) {
                    return Err(io::Error::other(CHANGED));
                }
                if file.take(LIMIT + 1).read_to_string(&mut source)? as u64 > LIMIT {
                    return Err(io::Error::other("Codex config.toml exceeds 4 MiB."));
                }
                Some(stamp)
            }
            Ok(_) => return Err(io::Error::other(UNSAFE)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let merged = merge(&source, config)?;
        let mut file = NamedTempFile::new_in(home)?;
        file.write_all(merged.as_bytes())?;
        file.as_file().sync_all()?;
        Ok(Self {
            file,
            path,
            parent,
            original,
        })
    }

    pub(super) fn publish(self) -> io::Result<()> {
        if directory(self.path.parent().unwrap())? != self.parent {
            return Err(io::Error::other(CHANGED));
        }
        if let Some(stamp) = self.original {
            if Stamp::current(&self.path) != Some(stamp) {
                return Err(io::Error::other(CHANGED));
            }
            self.file.persist(self.path).map_err(|e| e.error)?;
        } else {
            self.file
                .persist_noclobber(self.path)
                .map_err(|e| e.error)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn config(digit: &str) -> String {
        format!(
            "[mcp_servers.obim]\nurl = \"http://127.0.0.1:47823/mcp\"\nhttp_headers = {{ Authorization = \"Bearer {}\" }}\n",
            digit.repeat(64)
        )
    }

    #[test]
    fn refresh_changes_only_the_bearer_and_preserves_comments_and_tool_policy() {
        let user = "# my settings\r\n[mcp_servers.docs]\r\ncommand = 'reader' # important";
        let initial = merge(user, &config("a")).unwrap();
        assert_eq!(initial, format!("{user}\n\n{}", config("a")));
        let policy = "enabled_tools = ['list_tasks']\n# end\n";
        let old = format!("{initial}{policy}");
        let updated = merge(&old, &config("b")).unwrap();
        assert_eq!(updated, old.replace(&"a".repeat(64), &"b".repeat(64)));
        assert_eq!(merge(&updated, &config("b")).unwrap(), updated);
        let nested = format!(
            "[mcp_servers.'obim']\nurl = 'http://127.0.0.1:47823/mcp'\n[mcp_servers.obim.http_headers]\nauthorization = 'Bearer {}' # private",
            "a".repeat(64)
        );
        assert!(
            merge(&nested, &config("b"))
                .unwrap()
                .ends_with("\" # private")
        );
    }

    #[test]
    fn refuses_ambiguous_or_incompatible_servers_and_redacts_parse_errors() {
        let ok = config("a");
        for bad in [
            "secret = 'do-not-display".to_owned(),
            "[mcp_servers.obim]\ncommand = 'do-not-display'".to_owned(),
            "mcp_servers = {other = {command = 'do-not-display'}}".to_owned(),
            ok.replace("127.0.0.1", "do-not-display"),
            ok.replace("Bearer ", "Basic "),
            ok.replace(
                "http_headers = {",
                "http_headers = { authorization = 'do-not-display',",
            ),
            format!("{ok}enabled = false"),
            format!("{ok}bearer_token_env_var = 'do-not-display'"),
            format!("{ok}env_http_headers = {{ Authorization = 'do-not-display' }}"),
        ] {
            let error = merge(&bad, &config("b")).unwrap_err();
            assert!(!error.to_string().contains("do-not-display"));
        }
    }

    #[test]
    fn install_is_private_and_detects_concurrent_changes_before_publishing() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("Custom Codex");
        let path = home.join(NAME);
        let first = Install::prepare(&home, &config("a")).unwrap();
        let other = Install::prepare(&home, &config("b")).unwrap();
        assert!(!path.exists());
        first.publish().unwrap();
        assert!(other.publish().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), config("a"));
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        let pending = Install::prepare(&home, &config("c")).unwrap();
        fs::write(&path, "# concurrent edit").unwrap();
        assert!(pending.publish().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "# concurrent edit");
        let canceled = Install::prepare(&home, &config("c")).unwrap();
        drop(canceled);
        assert_eq!(fs::read_to_string(&path).unwrap(), "# concurrent edit");
        assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
    }

    #[test]
    fn refuses_symlinks_and_hard_links_without_touching_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("other");
        fs::write(&target, "# private").unwrap();
        let home = dir.path().join("link");
        symlink(dir.path(), &home).unwrap();
        assert!(Install::prepare(&home, &config("b")).is_err());
        let path = dir.path().join(NAME);
        symlink(&target, &path).unwrap();
        assert!(Install::prepare(dir.path(), &config("b")).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&target, &path).unwrap();
        assert!(Install::prepare(dir.path(), &config("b")).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "# private");
    }
}
