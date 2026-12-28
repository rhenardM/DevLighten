//! Everything that differs between macOS, Linux and Windows.
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Process {
    pub name: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

#[derive(Default)]
pub struct Snapshot {
    pub processes: HashMap<u32, Process>,
    /// Open file → process. Sorted, so everything under a directory is one range.
    pub open: BTreeMap<Vec<u8>, u32>,
}

/// Home folders that are not searched for projects. Reading the photo and music libraries would
/// also make macOS ask the user for access.
pub const PERSONAL: &[&str] = if cfg!(target_os = "macos") {
    &["Library", "Pictures", "Music", "Movies"]
} else if cfg!(windows) {
    &["AppData", "Pictures", "Music", "Videos"]
} else {
    &["Pictures", "Music", "Videos", "snap"]
};

/// Where DevLighten keeps its history, relative to the home directory.
pub const DATA: &str = if cfg!(target_os = "macos") {
    "Library/Application Support/devlighten"
} else if cfg!(windows) {
    "AppData/Local/devlighten"
} else {
    ".local/share/devlighten"
};

pub const DOCKER_DIRS: &[&str] = if cfg!(windows) {
    &["C:\\Program Files\\Docker\\Docker\\resources\\bin"]
} else {
    &["/usr/local/bin", "/usr/bin", "/opt/homebrew/bin", "/Applications/Docker.app/Contents/Resources/bin"]
};

pub fn home() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    dunce::canonicalize(home).ok()
}

pub struct File {
    /// Volume; a directory on another volume must not be entered.
    pub device: u64,
    pub inode: u64,
    pub links: u64,
    /// Bytes used on disk.
    pub bytes: u64,
}

#[cfg(unix)]
pub fn file(meta: &fs::Metadata) -> File {
    use std::os::unix::fs::MetadataExt;
    File { device: meta.dev(), inode: meta.ino(), links: meta.nlink(), bytes: meta.blocks() * 512 }
}

/// Identity needs one more system call per file on Windows: hard links are counted several times
/// there. Mounted volumes look like links, so they are never entered.
#[cfg(windows)]
pub fn file(meta: &fs::Metadata) -> File {
    File { device: 0, inode: 0, links: 1, bytes: meta.len().div_ceil(4096) * 4096 }
}

/// (volume, number) identifying a directory even if another one takes its name.
#[cfg(unix)]
pub fn directory_id(path: &Path) -> Option<(u64, u64)> {
    fs::symlink_metadata(path).ok().map(|m| file(&m)).map(|f| (f.device, f.inode))
}

#[cfg(windows)]
pub fn directory_id(path: &Path) -> Option<(u64, u64)> {
    let handle = winapi_util::Handle::from_path_any(path).ok()?;
    let info = winapi_util::file::information(&handle).ok()?;
    Some((info.volume_serial_number(), info.file_index()))
}

#[cfg(target_os = "macos")]
pub use macos::snapshot;
#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use crate::system::{output, SECONDS};
    use std::{ffi::OsString, os::unix::ffi::OsStringExt, process::Command};

    pub fn snapshot() -> Option<Snapshot> {
        let mut s = Snapshot::default();
        let mut args = ps("pid=,args=")?;
        for (pid, comm) in ps("pid=,comm=")? {
            let name = comm.rsplit('/').next().unwrap_or(&comm).trim_start_matches('-').to_string();
            let args = args.remove(&pid).unwrap_or_default().split_whitespace().map(str::to_string).collect();
            s.processes.insert(pid, Process { name, args, cwd: None });
        }
        // lsof exits with 1 on harmless warnings: judge it on its output instead.
        let mut lsof = Command::new("/usr/sbin/lsof");
        lsof.current_dir("/").args(["-w", "-n", "-P", "-F", "pfn"]);
        let (_, out) = output(&mut lsof, 30 * SECONDS).ok()?;
        s.parse_lsof(&out);
        Some(s)
    }

    impl Snapshot {
        pub(super) fn parse_lsof(&mut self, out: &[u8]) {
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

    #[test]
    fn open_files_are_parsed() {
        let mut s = Snapshot::default();
        s.parse_lsof(b"p1\nfcwd\nn/r\nf12\nn/System/Volumes/Data/r/\\xc3\\xa9t\\xc3\\xa9/a\n");
        assert_eq!(s.processes[&1].cwd.as_deref(), Some(Path::new("/r")));
        assert!(s.open.contains_key("/r/été/a".as_bytes()));
    }
}

#[cfg(target_os = "linux")]
pub fn snapshot() -> Option<Snapshot> {
    use std::os::unix::ffi::OsStrExt;
    let mut s = Snapshot::default();
    for entry in fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else { continue };
        let dir = entry.path();
        // A process may end while it is being read: missing pieces are normal.
        let Ok(name) = fs::read_to_string(dir.join("comm")) else { continue };
        let args = fs::read(dir.join("cmdline")).unwrap_or_default();
        let args = args.split(|b| *b == 0).filter(|a| !a.is_empty());
        let args = args.map(|a| String::from_utf8_lossy(a).into_owned()).collect();
        let cwd = fs::read_link(dir.join("cwd")).ok();
        s.processes.insert(pid, Process { name: name.trim().to_string(), args, cwd });
        for fd in fs::read_dir(dir.join("fd")).into_iter().flatten().flatten() {
            if let Ok(target) = fs::read_link(fd.path()) {
                s.open.insert(target.as_os_str().as_bytes().to_vec(), pid);
            }
        }
        // Loaded libraries and programs, such as native Node modules.
        let maps = fs::read(dir.join("maps")).unwrap_or_default();
        for line in maps.split(|b| *b == b'\n') {
            if let Some(start) = line.iter().position(|b| *b == b'/') {
                s.open.insert(line[start..].to_vec(), pid);
            }
        }
    }
    Some(s)
}

/// Windows does not list open files to ordinary programs: `clean` relies on renaming the
/// directory first, which Windows refuses while anything inside is open.
#[cfg(windows)]
pub fn snapshot() -> Option<Snapshot> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new().ok()?;
    let what = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always).with_cwd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
    let processes = system.processes().iter().map(|(pid, p)| {
        let name = p.name().to_string_lossy();
        let name = name.strip_suffix(".exe").unwrap_or(&name).to_string();
        let args = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        (pid.as_u32(), Process { name, args, cwd: p.cwd().map(Path::to_path_buf) })
    });
    Some(Snapshot { processes: processes.collect(), open: BTreeMap::new() })
}

/// (total, free) bytes of the volume holding `path`.
#[cfg(unix)]
pub fn disk(path: &Path) -> Option<(u64, u64)> {
    use crate::system::{output, SECONDS};
    let (_, out) = output(std::process::Command::new("df").arg("-kP").arg(path), 10 * SECONDS).ok()?;
    let text = String::from_utf8_lossy(&out).into_owned();
    let mut columns = text.lines().nth(1)?.split_whitespace().skip(1).map(|c| c.parse::<u64>().map(|k| k * 1024));
    let total = columns.next()?.ok()?;
    Some((total, columns.nth(1)?.ok()?))
}

#[cfg(windows)]
pub fn disk(path: &Path) -> Option<(u64, u64)> {
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    let disk = disks
        .iter()
        .filter(|d| path.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().components().count())?;
    Some((disk.total_space(), disk.available_space()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_visible() {
        let s = snapshot().unwrap();
        let me = &s.processes[&std::process::id()];
        assert_eq!(dunce::canonicalize(me.cwd.as_ref().unwrap()).unwrap(), dunce::canonicalize(".").unwrap());
        let (total, free) = disk(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert!(total > 0 && free <= total);
    }

    #[test]
    fn a_replaced_directory_has_another_id() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        assert_eq!(directory_id(&a), directory_id(&a));
        assert_ne!(directory_id(&a).unwrap(), directory_id(&b).unwrap());
    }
}
