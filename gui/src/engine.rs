//! Every analysis and deletion is done by the command-line program installed next to this one.
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Safe,
    Confirm,
    Blocked,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Item {
    pub path: String,
    pub tech: String,
    pub level: Level,
    pub bytes: u64,
    pub inactive_days: Option<u64>,
    pub rebuild: String,
    pub notes: Vec<String>,
}

#[derive(Deserialize, Debug)]
pub struct DockerRow {
    pub kind: String,
    pub reclaimable: String,
}

#[derive(Deserialize, Debug)]
pub struct Report {
    pub items: Vec<Item>,
    pub unreadable: u64,
    pub docker: Vec<DockerRow>,
}

#[derive(Deserialize, Debug, Default)]
pub struct Status {
    pub french: bool,
    pub total: u64,
    pub free: u64,
}

#[derive(Deserialize, Debug)]
pub struct Outcome {
    pub path: String,
    pub status: String,
    pub bytes: u64,
    pub detail: String,
}

pub enum Message {
    Status(Status),
    Report(Report),
    Outcome(Outcome),
    Cleaned,
    Failed(String),
}

fn command(args: &[String], french: Option<bool>) -> Result<Command, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let tool: PathBuf = me.with_file_name(format!("devlighten{}", std::env::consts::EXE_SUFFIX));
    let mut c = Command::new(tool);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(french) = french {
        c.env("DEVLIGHTEN_LANG", if french { "fr" } else { "en" });
    }
    #[cfg(windows)]
    {
        // Without this, a black console window would appear.
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(c)
}

/// Runs the program and gives each line of its output to `line`.
fn run(args: &[String], french: Option<bool>, mut line: impl FnMut(&str)) -> Result<(), String> {
    let mut child = command(args, french)?.spawn().map_err(|e| format!("devlighten: {e}"))?;
    let mut errors = child.stderr.take().expect("stderr is piped");
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = errors.read_to_string(&mut text);
        text
    });
    for l in BufReader::new(child.stdout.take().expect("stdout is piped")).lines() {
        line(&l.map_err(|e| e.to_string())?);
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        Err(if errors.trim().is_empty() { status.to_string() } else { errors.trim().to_string() })
    }
}

fn json<T: for<'a> Deserialize<'a>>(args: &[String], french: Option<bool>) -> Result<T, String> {
    let mut text = String::new();
    run(args, french, |l| {
        text.push_str(l);
        text.push('\n');
    })?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

pub fn status() -> Message {
    json(&["status".into()], None).map_or_else(Message::Failed, Message::Status)
}

pub fn scan(folder: Option<PathBuf>, french: bool) -> Message {
    let mut args = vec!["scan".to_string(), "--json".into()];
    if let Some(f) = folder {
        args.extend(["--".into(), f.to_string_lossy().into_owned()]);
    }
    json(&args, Some(french)).map_or_else(Message::Failed, Message::Report)
}

pub fn clean(paths: &[String], docker: bool, french: bool, send: impl Fn(Message)) {
    let mut args: Vec<String> = ["clean", "--apply", "--yes", "--json", "--confirm"].map(String::from).to_vec();
    if docker {
        args.push("--docker".into());
    }
    for p in paths {
        args.extend(["--select".into(), p.clone()]);
    }
    let mut results = 0;
    let end = run(&args, Some(french), |l| {
        if let Ok(o) = serde_json::from_str(l) {
            results += 1;
            send(Message::Outcome(o));
        }
    });
    match end {
        // Individual failures are already listed.
        Err(e) if results == 0 => send(Message::Failed(e)),
        _ => send(Message::Cleaned),
    }
}
