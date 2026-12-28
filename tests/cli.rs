//! Runs the real program on throwaway projects, with HOME inside a temporary directory.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

struct Sandbox {
    _tmp: tempfile::TempDir,
    home: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        // Accent and space on purpose.
        let home = dunce::canonicalize(tmp.path()).unwrap().join("été home");
        fs::create_dir(&home).unwrap();
        Self { _tmp: tmp, home }
    }

    fn write(&self, path: &str, size: usize) -> PathBuf {
        let p = self.home.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![b'\n'; size]).unwrap();
        p
    }

    fn git(&self, dir: &str, args: &[&str]) {
        let s = Command::new("git").arg("-C").arg(self.home.join(dir)).args(args).output().unwrap();
        assert!(s.status.success());
    }

    fn repo(&self, dir: &str, ignore: &str) {
        self.write(&format!("{dir}/.gitignore"), 0);
        fs::write(self.home.join(dir).join(".gitignore"), ignore).unwrap();
        self.git(dir, &["init", "-q"]);
    }

    fn rust(&self) -> PathBuf {
        self.repo("app", "target\n");
        self.write("app/Cargo.toml", 1);
        self.write("app/src/main.rs", 1);
        self.write("app/target/CACHEDIR.TAG", 1);
        self.write("app/target/debug/big", 200_000);
        self.home.join("app/target")
    }

    fn node(&self, lock: bool) -> PathBuf {
        self.repo("web", "node_modules\n");
        self.write("web/package.json", 1);
        self.write("web/node_modules/a/index.js", 100_000);
        if lock {
            self.write("web/package-lock.json", 1);
        }
        self.home.join("web/node_modules")
    }

    fn devlighten(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_devlighten"))
            .args(args)
            .current_dir("/")
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("DEVLIGHTEN_LANG", "en")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(text).unwrap())
    }

    fn scan(&self) -> serde_json::Value {
        let (ok, text) = self.devlighten(&["scan", "--json", "--min-size", "0"]);
        assert!(ok, "{text}");
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["items"].take()
    }

    fn apply(&self, extra: &[&str]) -> String {
        let args = [&["clean", "--apply", "--yes", "--min-size", "0"], extra].concat();
        let (ok, text) = self.devlighten(&args);
        assert!(ok, "{text}");
        text
    }
}

fn sleeper() -> Command {
    let mut c = Command::new(if cfg!(windows) { "ping" } else { "sleep" });
    c.args(if cfg!(windows) { &["-n", "60", "127.0.0.1"][..] } else { &["60"] }).stdout(Stdio::null());
    c
}

fn level(v: &serde_json::Value) -> &str {
    assert_eq!(v.as_array().unwrap().len(), 1, "{v}");
    v[0]["level"].as_str().unwrap()
}

#[test]
fn simulation_deletes_nothing() {
    let s = Sandbox::new();
    let target = s.rust();
    let (ok, text) = s.devlighten(&["clean", "--min-size", "0"]);
    assert!(ok && text.contains("Simulation"), "{text}");
    assert!(target.join("debug/big").exists());
}

#[test]
fn apply_without_terminal_or_yes_is_refused() {
    let s = Sandbox::new();
    let target = s.rust();
    assert!(!s.devlighten(&["clean", "--apply", "--min-size", "0"]).0);
    assert!(target.exists());
}

#[test]
fn apply_removes_target_keeps_sources_and_logs() {
    let s = Sandbox::new();
    let target = s.rust();
    s.apply(&[]);
    assert!(!target.exists());
    assert!(s.home.join("app/src/main.rs").exists());
    assert!(s.devlighten(&["history"]).1.contains("target"));
}

#[test]
#[cfg(unix)]
fn hard_links_count_once() {
    let s = Sandbox::new();
    let target = s.rust();
    fs::hard_link(target.join("debug/big"), target.join("debug/same")).unwrap();
    assert!(s.scan()[0]["bytes"].as_u64().unwrap() < 300_000);
}

#[test]
fn tracked_files_block() {
    let s = Sandbox::new();
    let target = s.rust();
    s.git("app", &["add", "-f", "target/debug/big"]);
    assert_eq!(level(&s.scan()), "blocked");
    s.apply(&["--confirm"]);
    assert!(target.join("debug/big").exists());
}

#[test]
fn directory_in_use_blocks() {
    let s = Sandbox::new();
    let target = s.rust();
    let mut server = sleeper().current_dir(s.home.join("app")).spawn().unwrap();
    let text = s.apply(&["--confirm"]);
    let kept = target.exists();
    server.kill().unwrap();
    server.wait().unwrap();
    assert!(kept, "{text}");
    s.apply(&[]);
    assert!(!target.exists(), "free again once the program stops");
}

#[test]
fn open_file_blocks() {
    let s = Sandbox::new();
    let target = s.rust();
    let _open = fs::File::open(target.join("debug/big")).unwrap();
    s.apply(&["--confirm"]);
    assert!(target.exists());
}

#[test]
fn dependencies_need_confirm_and_a_lockfile() {
    let s = Sandbox::new();
    let modules = s.node(false);
    assert_eq!(level(&s.scan()), "blocked");
    s.apply(&["--confirm"]);
    assert!(modules.exists(), "no lockfile");
    s.write("web/package-lock.json", 1);
    s.apply(&[]);
    assert!(modules.exists(), "--confirm not given");
    s.apply(&["--confirm"]);
    assert!(!modules.exists());
}

#[test]
fn workspace_lockfile_at_the_repository_root_counts() {
    let s = Sandbox::new();
    s.repo("mono", "node_modules\n");
    s.write("mono/pnpm-lock.yaml", 1);
    s.write("mono/apps/web/package.json", 1);
    s.write("mono/apps/web/node_modules/a", 10);
    assert_eq!(level(&s.scan()), "confirm");
}

#[test]
fn deliverables_survive() {
    let s = Sandbox::new();
    s.repo("mobile", "build\n");
    s.write("mobile/pubspec.yaml", 1);
    let apk = s.write("mobile/build/app/outputs/app-release.apk", 5_000);
    let junk = s.write("mobile/build/app/intermediates/tmp.apk", 5_000);
    let other = s.write("mobile/build/ios/x.o", 5_000);
    s.apply(&[]);
    assert!(apk.exists());
    assert!(!junk.exists() && !other.exists());
}

#[test]
#[cfg(unix)]
fn link_targets_survive() {
    let s = Sandbox::new();
    let modules = s.node(true);
    let precious = s.write("precious/file", 10);
    std::os::unix::fs::symlink(precious.parent().unwrap(), modules.join("link")).unwrap();
    s.apply(&["--confirm"]);
    assert!(!modules.exists());
    assert!(precious.exists());
}

#[test]
#[cfg(unix)]
fn a_cache_behind_a_link_is_ignored() {
    let s = Sandbox::new();
    let precious = s.write("precious/file", 10);
    fs::create_dir_all(s.home.join(".npm")).unwrap();
    std::os::unix::fs::symlink(precious.parent().unwrap(), s.home.join(".npm/_cacache")).unwrap();
    s.apply(&["--confirm"]);
    assert!(precious.exists());
}

#[test]
fn nested_repository_blocks() {
    let s = Sandbox::new();
    let modules = s.node(true);
    s.write("web/node_modules/fork/.git/HEAD", 1);
    s.apply(&["--confirm"]);
    assert!(modules.exists());
}

#[test]
fn lookalike_directories_are_ignored() {
    let s = Sandbox::new();
    s.write("photos/build/a.jpg", 10);
    s.write("notcargo/Cargo.toml", 1);
    s.write("notcargo/target/photo.jpg", 10);
    assert_eq!(s.scan().as_array().unwrap().len(), 0);
}

#[test]
fn exclusions_are_respected_and_typos_reported() {
    let s = Sandbox::new();
    let target = s.rust();
    s.write(".config/devlighten/config.toml", 0);
    let config = s.home.join(".config/devlighten/config.toml");
    fs::write(&config, "exclude = ['~/app']").unwrap();
    s.apply(&["--confirm"]);
    assert!(target.exists());
    fs::write(&config, "exclude = ['~/ap']").unwrap();
    assert!(!s.devlighten(&["clean", "--apply", "--yes"]).0);
    fs::write(&config, "exclude = ['~/app/target/debug/big']").unwrap();
    s.apply(&["--confirm"]);
    assert!(target.exists(), "excluded path inside the directory");
}

#[test]
fn filters_apply_to_clean() {
    let s = Sandbox::new();
    let target = s.rust();
    s.apply(&["--inactive", "30"]);
    s.apply(&["--tech", "gradle"]);
    assert!(target.exists());
    assert!(!s.devlighten(&["scan", "--tech", "cobol"]).0);
    assert!(Path::new(&target).exists());
}

#[test]
fn json_mode_only_touches_the_selection() {
    let s = Sandbox::new();
    let (target, modules) = (s.rust(), s.node(true));
    let json = |extra: &[&str]| {
        let (_, text) = s.devlighten(&[&["clean", "--apply", "--yes", "--json"], extra].concat());
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<serde_json::Value>>()
    };
    assert!(json(&[]).is_empty());
    assert!(target.exists() && modules.exists(), "empty selection must delete nothing");

    let r = json(&["--select", modules.to_str().unwrap()]);
    assert_eq!(r[0]["status"], "skipped", "--confirm not given");
    let sources = s.home.join("app/src");
    let r = json(&["--confirm", "--select", sources.to_str().unwrap()]);
    assert_eq!(r[0]["status"], "skipped", "sources are not cleanable");
    assert!(sources.exists() && modules.exists());

    let r = json(&["--confirm", "--select", modules.to_str().unwrap()]);
    assert_eq!(r[0]["status"], "removed");
    assert!(!modules.exists() && target.exists());
}

#[test]
fn personal_libraries_are_not_searched() {
    let s = Sandbox::new();
    s.write("Pictures/x/pubspec.yaml", 1);
    s.write("Pictures/x/build/a", 10);
    assert_eq!(s.scan().as_array().unwrap().len(), 0);
}
