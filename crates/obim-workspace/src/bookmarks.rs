//! The .obim/bookmarks.json format. Update only the file records touched
//! by a user action, preserving unknown fields, item types and missing files.
use crate::Changes;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io,
    path::Path,
};

pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

fn file_path(item: &Value) -> Option<&str> {
    if item["type"] != "file" {
        return None;
    }
    item["path"].as_str()
}

pub struct Bookmarks(Value);

impl Bookmarks {
    /// None denotes an absent file. Malformed files must never be treated as empty.
    pub fn decode(data: Option<&[u8]>) -> io::Result<Self> {
        if data.is_some_and(|bytes| bytes.len() as u64 > MAX_BYTES) {
            return Err(io::Error::other("The bookmarks file is too large."));
        }
        let value = match data {
            None => json!({"items":[]}),
            Some(bytes) => serde_json::from_slice::<Value>(bytes)?,
        };
        if !value["items"].is_array() {
            return Err(io::Error::other(
                "Invalid bookmark list. Check .obim/bookmarks.json.",
            ));
        }
        Ok(Self(value))
    }

    /// The host checks these names against the opened workspace before use.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        let mut seen = HashSet::new();
        self.0["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(file_path)
            .filter(move |&path| seen.insert(path))
            .map(Path::new)
    }

    /// Return whether the host needs to publish a new file.
    pub fn set(&mut self, names: &[&str], add: bool) -> bool {
        let items = self.0["items"].as_array_mut().unwrap();
        let count = items.len();
        if add {
            let mut existing = items.iter().filter_map(file_path).collect::<HashSet<_>>();
            let additions = names
                .iter()
                .copied()
                .filter(|name| existing.insert(*name))
                .map(|name| json!({"type":"file", "path":name}))
                .collect::<Vec<_>>();
            items.extend(additions);
        } else {
            let remove: HashSet<_> = names.iter().copied().collect();
            items.retain(|entry| file_path(entry).is_none_or(|name| !remove.contains(name)));
        }
        items.len() != count
    }

    /// Map original names once. Validate every destination before mutation,
    /// then keep the first record for each affected destination.
    pub fn remap(&mut self, changes: &Changes) -> io::Result<bool> {
        let mut edits = HashMap::new();
        let mut destinations = HashSet::new();
        for path in self.paths() {
            let replacement = match changes.path(path) {
                Some(Cow::Borrowed(_)) => continue,
                Some(Cow::Owned(path)) => {
                    let name = path
                        .into_os_string()
                        .into_string()
                        .map_err(|_| io::Error::other("This bookmark path is not UTF-8."))?;
                    destinations.insert(name.clone());
                    Some(name)
                }
                None => None,
            };
            edits.insert(path.to_owned(), replacement);
        }
        if edits.is_empty() {
            return Ok(false);
        }
        let mut seen = HashSet::new();
        self.0["items"].as_array_mut().unwrap().retain_mut(|entry| {
            let Some(name) = file_path(entry) else {
                return true;
            };
            match edits.get(Path::new(name)) {
                Some(None) => false,
                Some(Some(new)) => {
                    entry["path"] = Value::String(new.clone());
                    seen.insert(new.clone())
                }
                None => !destinations.contains(name) || seen.insert(name.to_owned()),
            }
        });
        Ok(true)
    }

    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let mut bytes = serde_json::to_vec_pretty(&self.0)?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_BYTES {
            return Err(io::Error::other("The bookmark list is too large."));
        }
        Ok(bytes)
    }
}
