//! Optional weekly check, run by launchd. It only notifies.
use crate::{i18n::human, platform, rules::Config, rules::Level, system, t, Filter, Res};
use std::{
    fs,
    path::{Path, PathBuf},
};

const LABEL: &str = "io.github.devlighten.alert";
/// Below these thresholds the check stays silent.
const WORTH_CLEANING: u64 = 5 << 30;
const LOW_DISK_PERCENT: u64 = 10;

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Action {
    /// Check every Monday at 10:00
    On,
    Off,
    Status,
    /// Check now (what launchd runs)
    Run,
}

fn plist(home: &Path) -> PathBuf {
    home.join(format!("Library/LaunchAgents/{LABEL}.plist"))
}

pub fn enabled(home: &Path) -> bool {
    plist(home).exists()
}

pub fn run(action: Action, home: &Path, config: &Config) -> Res<String> {
    if !cfg!(target_os = "macos") {
        return Err(t!(
            "the weekly alert only exists on macOS for now",
            "l'alerte hebdomadaire n'existe que sur macOS pour l'instant"
        )
        .into());
    }
    let line = match action {
        Action::On => {
            turn_on(home)?;
            t!("Weekly alert on: Mondays at 10:00.", "Alerte hebdomadaire activée : le lundi à 10 h.")
        }
        Action::Off => {
            if enabled(home) {
                launchctl(&["bootout"], &format!("/{LABEL}"), &[]);
                fs::remove_file(plist(home))?;
            }
            t!("Weekly alert off.", "Alerte hebdomadaire désactivée.")
        }
        Action::Status if enabled(home) => t!("Weekly alert: on", "Alerte hebdomadaire : activée"),
        Action::Status => t!("Weekly alert: off", "Alerte hebdomadaire : désactivée"),
        Action::Run => return check(home, config),
    };
    Ok(line + "\n")
}

fn launchctl(verb: &[&str], domain_suffix: &str, rest: &[&str]) -> bool {
    let Some(id) = system::user_id() else { return false };
    let domain = format!("gui/{id}{domain_suffix}");
    system::run_ok("/bin/launchctl", &[verb, &[domain.as_str()], rest].concat())
}

fn turn_on(home: &Path) -> Res<()> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let exe = exe.to_str().ok_or("unsupported program path")?;
    // From a mounted installer or a quarantined app, the program would be gone next week.
    if exe.starts_with("/Volumes/") || exe.contains("/AppTranslocation/") {
        return Err(t!("move DevLighten to Applications first", "place d'abord DevLighten dans Applications").into());
    }
    let file = plist(home);
    fs::create_dir_all(file.parent().expect("plist has a parent"))?;
    fs::write(&file, agent(exe))?;
    launchctl(&["bootout"], &format!("/{LABEL}"), &[]);
    if !launchctl(&["bootstrap"], "", &[file.to_str().ok_or("unsupported home path")?]) {
        fs::remove_file(&file)?;
        return Err(t!("macOS refused the weekly task", "macOS a refusé la tâche hebdomadaire").into());
    }
    Ok(())
}

fn agent(exe: &str) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let lang = if crate::i18n::french() { "fr" } else { "en" };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{exe}</string><string>alert</string><string>run</string></array>
  <key>EnvironmentVariables</key><dict><key>DEVLIGHTEN_LANG</key><string>{lang}</string></dict>
  <key>StartCalendarInterval</key>
  <dict><key>Weekday</key><integer>1</integer><key>Hour</key><integer>10</integer><key>Minute</key><integer>0</integer></dict>
  <key>ProcessType</key><string>Background</string>
</dict>
</plist>
"#
    )
}

fn check(home: &Path, config: &Config) -> Res<String> {
    // A background task must not trigger macOS permission questions for these folders.
    let exclude = ["Desktop", "Documents", "Downloads"].iter().map(|d| home.join(d)).filter(|d| d.exists()).collect();
    let filter = Filter { paths: vec![], min_size: 50, inactive: None, tech: vec![], exclude };
    let (_, items, _) = crate::analyse(home, config, &filter)?;
    let safe: u64 = items.iter().filter(|i| i.level == Level::Safe).map(|i| i.bytes).sum();
    let docker = system::docker_usage().unwrap_or_default();
    let docker = docker.iter().find(|r| r.0 == "Build Cache").map_or(0, |r| system::parse_docker_size(&r.2));
    let (total, free) = platform::disk(home).ok_or("cannot read free space")?;
    match message(safe + docker, total, free) {
        Some(text) => {
            let script = "display notification (item 1 of argv) with title \"DevLighten\"";
            let args = ["-e", "on run argv", "-e", script, "-e", "end run", &text];
            if !system::run_ok("/usr/bin/osascript", &args) {
                return Err("macOS refused the notification".into());
            }
            Ok(text + "\n")
        }
        None => Ok(t!("Nothing worth cleaning.", "Rien qui mérite un nettoyage.") + "\n"),
    }
}

fn message(cleanable: u64, total: u64, free: u64) -> Option<String> {
    let low = free < total / 100 * LOW_DISK_PERCENT;
    (low || cleanable >= WORTH_CLEANING).then(|| {
        t!(
            "{} can be cleaned safely. {} free.",
            "{} nettoyables sans risque. {} libres.",
            human(cleanable),
            human(free)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_unless_useful() {
        const GB: u64 = 1 << 30;
        assert!(message(GB, 460 * GB, 100 * GB).is_none());
        assert!(message(6 * GB, 460 * GB, 100 * GB).is_some());
        assert!(message(GB, 460 * GB, 20 * GB).is_some());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn agent_is_a_valid_plist() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.plist");
        fs::write(&file, agent("/Applications/A & <B>.app/devlighten")).unwrap();
        assert!(system::run_ok("/usr/bin/plutil", &["-lint", file.to_str().unwrap()]));
    }
}
