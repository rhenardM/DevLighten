//! The only module that deletes anything.
use crate::platform;
use crate::rules::Level;
use crate::scan::{Item, Scanner};
use crate::system::{self, Usage};
use crate::t;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Process information older than this is refreshed before a deletion.
const FRESH: Duration = Duration::from_secs(3);

pub enum Outcome {
    Removed(u64),
    Skipped(String),
    Failed(String),
}

/// Deletes the approved items, checking each one again first.
pub fn clean(scanner: &mut Scanner, items: &[Item], mut report: impl FnMut(&Item, &Outcome)) -> io::Result<()> {
    // Opened first: without a journal, nothing gets deleted.
    let mut journal = Journal::open(&scanner.home)?;
    let mut checked: Option<Instant> = None;
    for item in items {
        if checked.is_none_or(|t| t.elapsed() > FRESH) {
            scanner.usage = Usage::snapshot();
            checked = Some(Instant::now());
        }
        let outcome = match scanner.inspect(&item.path, item.source) {
            None => Outcome::Skipped(t!("no longer there", "n'existe plus")),
            Some(now) if now.id != item.id => {
                Outcome::Skipped(t!("replaced since the scan", "remplacé depuis l'analyse"))
            }
            Some(now) if now.level == Level::Blocked || now.level > item.level => {
                Outcome::Skipped(now.notes.join(" · "))
            }
            Some(now) => {
                let keep: HashSet<&Path> = now.protected_files.iter().map(PathBuf::as_path).collect();
                delete(&now, &keep)
            }
        };
        // Journal first: the reader of the report may have gone away.
        journal.append(&Entry::new(item, &outcome))?;
        report(item, &outcome);
    }
    Ok(())
}

#[cfg(unix)]
fn delete(item: &Item, keep: &HashSet<&Path>) -> Outcome {
    match remove(&item.path, keep) {
        Ok(_) => Outcome::Removed(item.bytes),
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

/// Windows refuses to rename a directory while anything inside is open: this proves that it is
/// unused, and avoids deleting only half of it.
#[cfg(windows)]
fn delete(item: &Item, keep: &HashSet<&Path>) -> Outcome {
    let mut name = item.path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".devlighten-{}", std::process::id()));
    let parked = item.path.with_file_name(name);
    if fs::rename(&item.path, &parked).is_err() {
        return Outcome::Skipped(t!("in use by another program", "utilisé par un autre programme"));
    }
    let moved: Vec<PathBuf> = keep.iter().filter_map(|k| Some(parked.join(k.strip_prefix(&item.path).ok()?))).collect();
    let result = remove(&parked, &moved.iter().map(PathBuf::as_path).collect());
    // Deliverables, or what could not be deleted, go back to their place.
    let back = if parked.exists() { fs::rename(&parked, &item.path) } else { Ok(()) };
    match result.and(back) {
        Ok(()) => Outcome::Removed(item.bytes),
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

/// Removes a link, never its target.
fn remove_file(path: &Path) -> io::Result<()> {
    // On Windows, links to directories are removed like directories.
    fs::remove_file(path).or_else(|e| if cfg!(windows) { fs::remove_dir(path) } else { Err(e) })
}

/// Removes a directory except the files in `keep`.
fn remove(dir: &Path, keep: &HashSet<&Path>) -> io::Result<()> {
    if !keep.iter().any(|k| k.starts_with(dir)) {
        return fs::remove_dir_all(dir);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        // file_type() does not follow links: a link is removed, never its target.
        if entry.file_type()?.is_dir() {
            remove(&path, keep)?;
        } else if !keep.contains(path.as_path()) {
            remove_file(&path)?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub struct Entry {
    pub time: u64,
    pub path: PathBuf,
    pub tech: String,
    pub bytes: u64,
    pub status: String,
    pub detail: String,
    pub rebuild: String,
}

impl Entry {
    pub fn new(item: &Item, outcome: &Outcome) -> Self {
        let (status, bytes, detail) = match outcome {
            Outcome::Removed(b) => ("removed", *b, String::new()),
            Outcome::Skipped(d) => ("skipped", 0, d.clone()),
            Outcome::Failed(d) => ("failed", 0, d.clone()),
        };
        Self {
            time: now(),
            path: item.path.clone(),
            tech: item.tech.clone(),
            bytes,
            status: status.into(),
            detail,
            rebuild: item.rebuild.clone(),
        }
    }
}

/// Empties the Docker build cache and records it like any other deletion.
pub fn clean_docker(home: &Path) -> io::Result<Entry> {
    let mut journal = Journal::open(home)?;
    let freed = system::docker_prune_build_cache();
    let entry = Entry {
        time: now(),
        path: "Docker".into(),
        tech: "Docker".into(),
        bytes: freed.unwrap_or(0),
        status: if freed.is_some() { "removed" } else { "failed" }.into(),
        detail: if freed.is_some() {
            t!("build cache", "cache de build")
        } else {
            t!("Docker did not answer", "Docker n'a pas répondu")
        },
        rebuild: "docker build".into(),
    };
    journal.append(&entry)?;
    Ok(entry)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub struct Journal(fs::File);

impl Journal {
    pub fn path(home: &Path) -> PathBuf {
        home.join(platform::DATA).join("history.jsonl")
    }

    fn open(home: &Path) -> io::Result<Self> {
        let path = Self::path(home);
        fs::create_dir_all(path.parent().expect("journal has a parent"))?;
        fs::OpenOptions::new().create(true).append(true).open(path).map(Self)
    }

    fn append(&mut self, entry: &Entry) -> io::Result<()> {
        writeln!(self.0, "{}", serde_json::to_string(entry)?)
    }

    pub fn read(home: &Path) -> io::Result<Vec<Entry>> {
        match fs::read_to_string(Self::path(home)) {
            Ok(text) => Ok(text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e),
        }
    }
}
