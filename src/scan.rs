use crate::i18n::human;
use crate::platform::{self, PERSONAL};
use crate::rules::{Level, ProjectRule, Rules};
use crate::system::{git_state, Git, Usage};
use crate::t;
use rayon::prelude::*;
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        Mutex,
    },
    time::SystemTime,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    Project(usize),
    Cache(usize),
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub path: PathBuf,
    pub tech: String,
    pub level: Level,
    /// Bytes used on disk, deliverables excluded.
    pub bytes: u64,
    pub protected_bytes: u64,
    pub protected_files: Vec<PathBuf>,
    pub inactive_days: Option<u64>,
    pub rebuild: String,
    pub notes: Vec<String>,
    #[serde(skip)]
    pub source: Source,
    /// (device, inode): proves at deletion time that it is still the same directory.
    #[serde(skip)]
    pub id: (u64, u64),
}

impl Item {
    fn raise(&mut self, level: Level, note: String) {
        self.level = self.level.max(level);
        self.notes.push(note);
    }
}

#[derive(Default)]
struct Measure {
    bytes: AtomicU64,
    protected_bytes: AtomicU64,
    protected: Mutex<Vec<PathBuf>>,
    hardlinks: Mutex<HashSet<(u64, u64)>>,
    nested_repo: AtomicBool,
    other_volume: AtomicBool,
}

pub struct Scanner {
    pub rules: Rules,
    pub usage: Option<Usage>,
    pub home: PathBuf,
    pub exclude: Vec<PathBuf>,
    pub unreadable: AtomicU64,
}

impl Scanner {
    pub fn run(&self, roots: &[PathBuf], with_caches: bool) -> Vec<Item> {
        let found = Mutex::new(Vec::new());
        roots.par_iter().for_each(|r| self.discover(r, &found));
        let mut found = found.into_inner().unwrap();
        if with_caches {
            found.extend(self.rules.cache.iter().enumerate().map(|(i, c)| (c.location(&self.home), Source::Cache(i))));
        }
        // Overlapping roots must not count twice.
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.dedup_by(|a, b| a.0 == b.0);
        let mut items: Vec<Item> = found.par_iter().filter_map(|(p, s)| self.inspect(p, *s)).collect();
        items.sort_by_key(|i| Reverse(i.bytes));
        items
    }

    fn excluded(&self, path: &Path) -> bool {
        self.exclude.iter().any(|e| path.starts_with(e))
    }

    fn discover(&self, dir: &Path, found: &Mutex<Vec<(PathBuf, Source)>>) {
        if self.excluded(dir) {
            return;
        }
        let Some(entries) = self.list(dir) else { return };
        let files: HashSet<&str> =
            entries.iter().filter(|(_, m)| m.is_file()).filter_map(|(p, _)| p.file_name()?.to_str()).collect();
        entries.par_iter().filter(|(_, m)| m.is_dir()).for_each(|(path, _)| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if let Some(source) = self.project_rule(path, |m| files.contains(m)) {
                found.lock().unwrap().push((path.clone(), source));
            } else if !(name.starts_with('.')
                || name == "node_modules"
                || name.ends_with(".app")
                || PERSONAL.iter().any(|d| *path == self.home.join(d)))
            {
                self.discover(path, found);
            }
        });
    }

    fn project_rule(&self, path: &Path, has_marker: impl Fn(&str) -> bool) -> Option<Source> {
        let name = path.file_name()?.to_str()?;
        let matches = |r: &ProjectRule| {
            r.dir == name
                && r.markers.iter().any(|m| has_marker(m))
                && r.require.as_ref().is_none_or(|f| path.join(f).is_file())
        };
        self.rules.project.iter().position(matches).map(Source::Project)
    }

    /// The rule that covers exactly this directory, if any.
    pub fn source_of(&self, path: &Path) -> Option<Source> {
        let cache = self.rules.cache.iter().position(|c| c.location(&self.home) == path);
        cache.map(Source::Cache).or_else(|| {
            let project = path.parent()?;
            self.project_rule(path, |m| project.join(m).is_file())
        })
    }

    /// Full check of one candidate. Also run again right before a deletion.
    pub fn inspect(&self, path: &Path, source: Source) -> Option<Item> {
        let meta = fs::symlink_metadata(path).ok()?;
        // A cache reached through a symlink could live anywhere: ignore it.
        if !meta.is_dir() || self.excluded(path) || dunce::canonicalize(path).ok()? != path {
            return None;
        }
        let id = platform::directory_id(path)?;
        let device = platform::file(&meta).device;
        let mut item =
            match source {
                Source::Project(i) => {
                    let rule = &self.rules.project[i];
                    let project = path.parent()?;
                    if !rule.markers.iter().any(|m| project.join(m).is_file())
                        || rule.require.as_ref().is_some_and(|f| !path.join(f).is_file())
                    {
                        return None;
                    }
                    self.project_item(path, project, rule, source, id, device)
                }
                Source::Cache(i) => {
                    let rule = &self.rules.cache[i];
                    let m = self.measure(path, None, device);
                    let mut item = item(path, &rule.tech, rule.level, &rule.rebuild, source, id, m);
                    if let Some(p) = self.usage.as_ref().and_then(|u| {
                        u.running(&rule.process, rule.java_main.as_deref()).or_else(|| u.user_of(path, None))
                    }) {
                        item.raise(Level::Blocked, t!("in use by {}", "utilisé par {}", p));
                    }
                    item
                }
            };
        if self.usage.is_none() {
            item.raise(
                Level::Blocked,
                t!("cannot check whether it is in use", "impossible de vérifier s'il est utilisé"),
            );
        }
        // An excluded path inside the directory would be deleted along with it.
        if self.exclude.iter().any(|e| e.starts_with(path)) {
            item.raise(Level::Blocked, t!("contains an excluded path", "contient un chemin exclu"));
        }
        Some(item)
    }

    fn project_item(
        &self,
        path: &Path,
        project: &Path,
        rule: &ProjectRule,
        source: Source,
        id: (u64, u64),
        device: u64,
    ) -> Item {
        let m = self.measure(path, Some(rule), device);
        let nested_repo = m.nested_repo.load(Relaxed);
        let mut item = item(path, &rule.tech, rule.level, &rule.rebuild, source, id, m);
        item.inactive_days = self
            .last_activity(project)
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .map(|d| d.as_secs() / 86_400);

        match git_state(project, &rule.dir) {
            Git::Ignored => {}
            Git::Tracked => {
                item.raise(Level::Blocked, t!("contains files tracked by git", "contient des fichiers suivis par git"))
            }
            Git::NotIgnored => item.raise(Level::Confirm, t!("not ignored by git", "non ignoré par git")),
            Git::Unknown => item.raise(Level::Confirm, t!("not in a git repository", "hors dépôt git")),
        }
        if nested_repo {
            item.raise(
                Level::Blocked,
                t!(
                    "contains a git repository, maybe with local changes",
                    "contient un dépôt git, peut-être modifié localement"
                ),
            );
        }
        let repo = project.ancestors().find(|a| a.join(".git").exists()).unwrap_or(project);
        if !rule.locks.is_empty() {
            // In a workspace the lockfile lives at the root of the repository.
            let locked = project
                .ancestors()
                .take_while(|a| a.starts_with(repo))
                .any(|a| rule.locks.iter().any(|l| a.join(l).is_file()));
            if !locked {
                item.raise(
                    Level::Blocked,
                    t!("no lockfile: versions would be lost", "pas de fichier de verrouillage : versions perdues"),
                );
            }
        }
        if !item.protected_files.is_empty() {
            let (n, size) = (item.protected_files.len(), human(item.protected_bytes));
            item.notes.push(t!("{} deliverable(s) kept ({})", "{} livrable(s) conservé(s) ({})", n, size));
        }
        if let Some(p) = self.usage.as_ref().and_then(|u| u.user_of(path, Some((project, repo)))) {
            item.raise(Level::Blocked, t!("in use by {}", "utilisé par {}", p));
        }
        item
    }

    fn measure(&self, dir: &Path, rule: Option<&ProjectRule>, device: u64) -> Measure {
        let m = Measure::default();
        self.add(dir, rule, true, device, &m);
        m
    }

    fn add(&self, dir: &Path, rule: Option<&ProjectRule>, protect: bool, device: u64, m: &Measure) {
        let Some(entries) = self.list(dir) else { return };
        entries.par_iter().for_each(|(path, meta)| {
            let name = path.file_name().unwrap_or_default();
            if name == ".git" {
                m.nested_repo.store(true, Relaxed);
            }
            let file = platform::file(meta);
            if meta.is_dir() {
                if file.device != device {
                    m.other_volume.store(true, Relaxed);
                    return;
                }
                let skip = rule.is_some_and(|r| r.protect_skip.iter().any(|s| name == s.as_str()));
                return self.add(path, rule, protect && !skip, device, m);
            }
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let keep = protect && rule.is_some_and(|r| r.protect.iter().any(|p| p.eq_ignore_ascii_case(ext)));
            if keep {
                m.protected.lock().unwrap().push(path.clone());
            }
            // cargo and pnpm use hard links: a file counts once.
            if file.links > 1 && !m.hardlinks.lock().unwrap().insert((file.device, file.inode)) {
                return;
            }
            let total = if keep { &m.protected_bytes } else { &m.bytes };
            total.fetch_add(file.bytes, Relaxed);
        });
    }

    /// Date of the most recent source file; build output and hidden directories are ignored.
    fn last_activity(&self, dir: &Path) -> Option<SystemTime> {
        self.list(dir)?
            .par_iter()
            .filter_map(|(path, meta)| {
                let name = path.file_name()?.to_string_lossy();
                if meta.is_file() {
                    return (name != ".DS_Store").then(|| meta.modified().ok()).flatten();
                }
                let skip = name.starts_with('.') || self.rules.project.iter().any(|r| r.dir == name);
                (meta.is_dir() && !skip).then(|| self.last_activity(path)).flatten()
            })
            .max()
    }

    /// Directory content; symbolic links are never followed.
    fn list(&self, dir: &Path) -> Option<Vec<(PathBuf, fs::Metadata)>> {
        match fs::read_dir(dir) {
            Ok(rd) => Some(rd.flatten().filter_map(|e| Some((e.path(), e.metadata().ok()?))).collect()),
            Err(_) => {
                self.unreadable.fetch_add(1, Relaxed);
                None
            }
        }
    }
}

fn item(path: &Path, tech: &str, level: Level, rebuild: &str, source: Source, id: (u64, u64), m: Measure) -> Item {
    let mut protected_files = m.protected.into_inner().unwrap();
    protected_files.sort();
    let mut item = Item {
        path: path.to_path_buf(),
        tech: tech.into(),
        level,
        bytes: m.bytes.into_inner(),
        protected_bytes: m.protected_bytes.into_inner(),
        protected_files,
        inactive_days: None,
        rebuild: rebuild.into(),
        notes: vec![],
        source,
        id,
    };
    if m.other_volume.into_inner() {
        item.raise(Level::Blocked, t!("contains another mounted volume", "contient un autre volume monté"));
    }
    item
}
