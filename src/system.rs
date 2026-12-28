//! What the system knows: running processes, open files, git, Docker, free space.
use crate::t;
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    io::{self, Read},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

type Output = (Option<i32>, Vec<u8>);

/// Runs a command and gives up after `limit`, so a frozen Docker cannot freeze balai.
fn output(cmd: &mut Command, limit: Duration) -> io::Result<Output> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut pipe = child.stdout.take().expect("stdout is piped");
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        pipe.read_to_end(&mut buf).map(|_| buf)
    });
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            let out = reader.join().map_err(|_| io::Error::other("reader thread panicked"))??;
            return Ok((status.code(), out));
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Apps started from the Finder or launchd get a minimal PATH, without Docker's directory.
fn docker(args: &[&str], limit: Duration) -> io::Result<Output> {
    let mut path = std::env::var_os("PATH").unwrap_or_default();
    path.push(":/usr/local/bin:/opt/homebrew/bin:/Applications/Docker.app/Contents/Resources/bin");
    let program =
        std::env::split_paths(&path).map(|d| d.join("docker")).find(|p| p.is_file()).ok_or(io::ErrorKind::NotFound)?;
    output(Command::new(program).args(args).env("PATH", &path), limit)
}

const SECONDS: Duration = Duration::from_secs(1);
/// An idle terminal sitting in a project does not mean the project is in use.
const SHELLS: &[&str] = &["zsh", "bash", "sh", "fish", "login", "tmux", "screen"];
const INTERPRETERS: &[&str] = &["node", "ruby", "bash", "sh", "python", "python3", "php", "bun"];

#[derive(Default)]
struct Process {
    name: String,
    args: String,
    cwd: Option<PathBuf>,
}

#[derive(Default)]
pub struct Usage {
    processes: HashMap<u32, Process>,
    /// Open file → process. Sorted, so everything under a directory is one range.
    open: BTreeMap<Vec<u8>, u32>,
    /// (container, host directory)
    mounts: Vec<(String, PathBuf)>,
}

impl Usage {
    /// `None` when usage cannot be determined: callers must then refuse to delete.
    pub fn snapshot() -> Option<Self> {
        let mut usage = Self::default();
        let mut args = ps("pid=,args=")?;
        for (pid, comm) in ps("pid=,comm=")? {
            let name = comm.rsplit('/').next().unwrap_or(&comm).trim_start_matches('-').to_string();
            let args = args.remove(&pid).unwrap_or_default();
            usage.processes.insert(pid, Process { name, args, cwd: None });
        }
        // lsof exits with 1 on harmless warnings: judge it on its output instead.
        let mut lsof = Command::new("/usr/sbin/lsof");
        lsof.current_dir("/").args(["-w", "-n", "-P", "-F", "pfn"]);
        let (_, out) = output(&mut lsof, 30 * SECONDS).ok()?;
        usage.parse_lsof(&out);
        let me = std::process::id();
        usage.processes.get(&me)?.cwd.as_ref()?;
        usage.processes.get_mut(&me)?.cwd = None;
        usage.mounts = docker_mounts()?;
        Some(usage)
    }

    fn parse_lsof(&mut self, out: &[u8]) {
        let (mut pid, mut fd) = (0, Vec::new());
        for line in out.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let (kind, value) = (line[0], &line[1..]);
            match kind {
                b'p' => pid = std::str::from_utf8(value).ok().and_then(|v| v.parse().ok()).unwrap_or(0),
                b'f' => fd = value.to_vec(),
                b'n' if value.starts_with(b"/") => {
                    let mut path = unescape(value);
                    if path.starts_with(b"/System/Volumes/Data/") {
                        path.drain(.."/System/Volumes/Data".len());
                    }
                    if fd == b"cwd" {
                        self.processes.entry(pid).or_default().cwd = Some(OsString::from_vec(path).into());
                    } else {
                        self.open.insert(path, pid);
                    }
                }
                _ => {}
            }
        }
    }

    fn name(&self, pid: u32) -> String {
        match self.processes.get(&pid) {
            Some(p) if p.name.starts_with("com.apple.Virtualization") => {
                t!("a virtual machine such as Docker (pid {})", "une machine virtuelle comme Docker (pid {})", pid)
            }
            Some(p) if !p.name.is_empty() => format!("{} (pid {pid})", p.name),
            _ => format!("pid {pid}"),
        }
    }

    /// Who uses this directory? `project` is (project directory, repository root).
    pub fn user_of(&self, dir: &Path, project: Option<(&Path, &Path)>) -> Option<String> {
        let mut prefix = dir.as_os_str().as_bytes().to_vec();
        if let Some(pid) = self.open.get(&prefix) {
            return Some(self.name(*pid));
        }
        prefix.push(b'/');
        if let Some((path, pid)) = self.open.range(prefix.clone()..).next() {
            if path.starts_with(&prefix) {
                return Some(self.name(*pid));
            }
        }
        for (pid, p) in &self.processes {
            let Some(cwd) = &p.cwd else { continue };
            let works_here = project.is_some_and(|(project, repo)| {
                // Started in the project, or above it but inside the same repository (monorepo).
                cwd.starts_with(project) || (project.starts_with(cwd) && cwd.starts_with(repo))
            });
            if cwd.starts_with(dir) || (works_here && !SHELLS.contains(&p.name.as_str())) {
                return Some(self.name(*pid));
            }
        }
        self.mounts
            .iter()
            .find(|(_, m)| m.starts_with(dir) || dir.starts_with(m))
            .map(|(c, _)| t!("Docker container {}", "conteneur Docker {}", c))
    }

    /// Looks for programs by exact name. A shell that merely *mentions* "GradleDaemon" in its
    /// command line is not a Gradle daemon.
    pub fn running(&self, names: &[String], java_main: Option<&str>) -> Option<String> {
        let wanted = |s: &str| {
            let base = s.rsplit('/').next().unwrap_or(s);
            names.iter().any(|n| n == base)
        };
        self.processes
            .iter()
            .find(|(_, p)| {
                if names.contains(&p.name) || (p.name == "java" && java_main.is_some_and(|m| p.args.contains(m))) {
                    return true;
                }
                // `npm` renames itself; `brew` and others run through an interpreter.
                let mut words = p.args.split_whitespace();
                let first = words.next().unwrap_or("");
                let exe = first.rsplit('/').next().unwrap_or("");
                wanted(first)
                    || (INTERPRETERS.contains(&exe)
                        && !p.args.contains(" -c ")
                        && words.find(|w| !w.starts_with('-')).is_some_and(wanted))
            })
            .map(|(pid, _)| self.name(*pid))
    }
}

/// lsof writes non-ASCII bytes as `\xNN`.
fn unescape(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let hex = s.get(i..i + 4).filter(|h| h.starts_with(b"\\x"));
        let byte = hex.and_then(|h| u8::from_str_radix(std::str::from_utf8(&h[2..]).ok()?, 16).ok());
        out.push(byte.unwrap_or(s[i]));
        i += if byte.is_some() { 4 } else { 1 };
    }
    out
}

fn ps(columns: &str) -> Option<HashMap<u32, String>> {
    let (code, out) = output(Command::new("/bin/ps").args(["-axo", columns]), 10 * SECONDS).ok()?;
    (code == Some(0)).then(|| {
        String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|l| {
                let (pid, rest) = l.trim_start().split_once(' ')?;
                Some((pid.parse().ok()?, rest.trim().to_string()))
            })
            .collect()
    })
}

#[derive(Debug, PartialEq)]
pub enum Git {
    Ignored,
    NotIgnored,
    Tracked,
    Unknown,
}

pub fn git_state(project: &Path, dir: &str) -> Git {
    let git = |args: &[&str]| output(Command::new("git").arg("-C").arg(project).args(args), 30 * SECONDS).ok();
    match git(&["ls-files", "--", dir]) {
        Some((Some(0), out)) if out.is_empty() => {}
        Some((Some(0), _)) => return Git::Tracked,
        _ => return Git::Unknown,
    }
    match git(&["check-ignore", "-q", "--", dir]) {
        Some((Some(0), _)) => Git::Ignored,
        Some((Some(1), _)) => Git::NotIgnored,
        _ => Git::Unknown,
    }
}

/// `None` when Docker does not answer: running containers are then unknown.
fn docker_mounts() -> Option<Vec<(String, PathBuf)>> {
    let lines = |args: &[&str]| match docker(args, 10 * SECONDS) {
        Ok((Some(0), out)) => Some(String::from_utf8_lossy(&out).lines().map(str::to_string).collect::<Vec<_>>()),
        // Not running or not installed: no container can use anything.
        Ok(_) => Some(vec![]),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(vec![]),
        Err(_) => None,
    };
    let ids = lines(&["ps", "-q"])?;
    if ids.is_empty() {
        return Some(vec![]);
    }
    let format =
        r#"{{$n := .Name}}{{range .Mounts}}{{if eq .Type "bind"}}{{$n}}{{"\t"}}{{.Source}}{{"\n"}}{{end}}{{end}}"#;
    let mut args = vec!["inspect", "--format", format];
    args.extend(ids.iter().map(String::as_str));
    let rows = lines(&args)?;
    let mounts = rows.iter().filter_map(|l| {
        let (name, path) = l.split_once('\t')?;
        let path = path.strip_prefix("/host_mnt").unwrap_or(path);
        Some((name.trim_start_matches('/').to_string(), path.into()))
    });
    Some(mounts.collect())
}

/// Rows of `docker system df`: (type, size, reclaimable).
pub fn docker_usage() -> Option<Vec<(String, String, String)>> {
    let args = ["system", "df", "--format", "{{.Type}}\t{{.Size}}\t{{.Reclaimable}}"];
    let (code, out) = docker(&args, 30 * SECONDS).ok()?;
    (code == Some(0)).then(|| {
        String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|l| {
                let mut p = l.split('\t').map(str::to_string);
                Some((p.next()?, p.next()?, p.next()?))
            })
            .collect()
    })
}

/// "7.195GB (25%)" → bytes; Docker uses decimal units.
pub fn parse_docker_size(s: &str) -> u64 {
    let s = s.split(' ').next().unwrap_or("");
    let digits = s.find(|c: char| c != '.' && !c.is_ascii_digit()).unwrap_or(s.len());
    let unit = match &s[digits..] {
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => 1.0,
    };
    (s[..digits].parse::<f64>().unwrap_or(0.0) * unit) as u64
}

/// Build cache only: never images, containers or volumes. Returns the bytes freed.
pub fn docker_prune_build_cache() -> Option<u64> {
    let (code, out) = docker(&["builder", "prune", "-af"], 600 * SECONDS).ok()?;
    (code == Some(0)).then(|| pruned(&String::from_utf8_lossy(&out)))
}

fn pruned(text: &str) -> u64 {
    let total = text.lines().rev().find(|l| l.starts_with("Total"));
    total.and_then(|l| l.split_whitespace().last()).map_or(0, parse_docker_size)
}

/// (total, free) bytes of the volume holding `path`.
pub fn disk(path: &Path) -> Option<(u64, u64)> {
    let (_, out) = output(Command::new("/bin/df").arg("-k").arg(path), 10 * SECONDS).ok()?;
    let text = String::from_utf8_lossy(&out).into_owned();
    let mut columns = text.lines().nth(1)?.split_whitespace().skip(1).map(|c| c.parse::<u64>().map(|k| k * 1024));
    let total = columns.next()?.ok()?;
    Some((total, columns.nth(1)?.ok()?))
}

pub fn run_ok(program: &str, args: &[&str]) -> bool {
    matches!(output(Command::new(program).args(args), 10 * SECONDS), Ok((Some(0), _)))
}

pub fn user_id() -> Option<String> {
    let (_, out) = output(Command::new("/usr/bin/id").arg("-u"), 5 * SECONDS).ok()?;
    Some(String::from_utf8_lossy(&out).trim().to_string())
}

pub fn is_root() -> bool {
    user_id().is_none_or(|id| id == "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(list: &[(&str, &str, &str)]) -> Usage {
        let mut u = Usage::default();
        for (i, (name, args, cwd)) in list.iter().enumerate() {
            let cwd = (!cwd.is_empty()).then(|| cwd.into());
            u.processes.insert(i as u32 + 1, Process { name: name.to_string(), args: args.to_string(), cwd });
        }
        u
    }

    #[test]
    fn a_shell_mentioning_gradle_is_not_gradle() {
        let shell = usage(&[("zsh", "zsh -c pgrep -f GradleDaemon", "")]);
        assert_eq!(shell.running(&[], Some("GradleDaemon")), None);
        let real = usage(&[("java", "java org.gradle.launcher.daemon.bootstrap.GradleDaemon 8.14", "")]);
        assert!(real.running(&[], Some("GradleDaemon")).is_some());
    }

    #[test]
    fn tools_behind_an_interpreter_are_found() {
        let npm = ["npm".to_string()];
        for args in ["npm install express", "node /opt/homebrew/bin/npm ci", "/usr/bin/node --no-warnings /x/npm i"] {
            assert!(usage(&[("node", args, "")]).running(&npm, None).is_some(), "{args}");
        }
        assert_eq!(usage(&[("node", "node server.js npm", "")]).running(&npm, None), None);
        assert_eq!(usage(&[("bash", "bash -c npm", "")]).running(&npm, None), None);
        assert_eq!(usage(&[("Google Chrome Helper", "", "")]).running(&["Google Chrome".into()], None), None);
    }

    #[test]
    fn working_directory_marks_the_project_in_use() {
        let (app, repo) = (Path::new("/r/apps/web"), Path::new("/r"));
        let dir = Path::new("/r/apps/web/.next");
        let used = |name: &str, cwd: &str| usage(&[(name, "", cwd)]).user_of(dir, Some((app, repo))).is_some();
        assert!(used("node", "/r/apps/web"));
        assert!(used("node", "/r"), "started from the monorepo root");
        assert!(!used("node", "/r/apps/admin"), "sibling app");
        assert!(!used("node", "/"), "outside the repository");
        assert!(!used("zsh", "/r/apps/web"), "idle terminal");
        assert!(used("zsh", "/r/apps/web/.next/server"), "terminal inside the directory");
    }

    #[test]
    fn open_files_are_parsed_and_matched() {
        let mut u = usage(&[("node", "", "")]);
        u.parse_lsof(b"p1\nfcwd\nn/\nf12\nn/System/Volumes/Data/r/\\xc3\\xa9t\\xc3\\xa9/target/a\n");
        assert!(u.user_of(Path::new("/r/été/target"), None).is_some());
        assert!(u.user_of(Path::new("/r/été/targ"), None).is_none());
    }

    #[test]
    fn docker_mounts_mark_the_directory_in_use() {
        let mut u = Usage::default();
        u.mounts.push(("web-1".into(), "/r/app".into()));
        assert!(u.user_of(Path::new("/r/app/node_modules"), None).is_some());
        assert!(u.user_of(Path::new("/r/other/node_modules"), None).is_none());
    }

    #[test]
    fn docker_sizes() {
        assert_eq!(parse_docker_size("7.5GB (25%)"), 7_500_000_000);
        assert_eq!(parse_docker_size("0B"), 0);
        assert_eq!(parse_docker_size(""), 0);
        assert_eq!(pruned("abc\ttrue\t13.5MB\nTotal:\t30.07GB\n"), 30_070_000_000);
    }

    #[test]
    fn a_frozen_command_is_abandoned() {
        let start = Instant::now();
        assert!(output(Command::new("sleep").arg("20"), Duration::from_millis(100)).is_err());
        assert!(start.elapsed() < 5 * SECONDS);
    }
}
