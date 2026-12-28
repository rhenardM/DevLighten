mod alert;
mod clean;
mod i18n;
mod platform;
mod rules;
mod scan;
mod system;

use clap::{Args, Parser, Subcommand};
use clean::{Entry, Journal, Outcome};
use i18n::human;
use rules::{Config, Level, Rules};
use scan::{Item, Scanner};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::{self, IsTerminal, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::{SystemTime, UNIX_EPOCH},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Find and safely remove rebuildable developer files (build output, dependencies, caches).
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show what takes space (read-only)
    Scan {
        #[command(flatten)]
        filter: Filter,
        /// JSON output
        #[arg(long)]
        json: bool,
    },
    /// Remove rebuildable files. Only simulates unless --apply is given
    Clean {
        #[command(flatten)]
        filter: Filter,
        #[command(flatten)]
        options: CleanOptions,
    },
    /// Show past deletions
    History,
    /// Weekly notification when there is something to clean. Never deletes
    Alert {
        #[arg(value_enum, default_value = "status")]
        action: alert::Action,
    },
    /// State read by the graphical app
    #[command(hide = true)]
    Status,
}

#[derive(Args)]
struct CleanOptions {
    /// Also offer the "confirm" items (dependencies to reinstall), one by one
    #[arg(long)]
    confirm: bool,
    /// Really delete, after a question
    #[arg(long)]
    apply: bool,
    /// Do not ask anything (for scripts)
    #[arg(long, requires = "apply")]
    yes: bool,
    /// Also empty the Docker build cache (never images, containers or volumes)
    #[arg(long)]
    docker: bool,
    /// Only this exact directory, as listed by scan (repeatable)
    #[arg(long, value_name = "PATH", conflicts_with_all = ["paths", "min_size", "inactive", "tech"])]
    select: Vec<PathBuf>,
    /// One JSON line per result, for programs
    #[arg(long, requires = "yes")]
    json: bool,
}

#[derive(Args)]
struct Filter {
    /// Directories to analyse. Default: home directory and known caches
    paths: Vec<PathBuf>,
    /// Hide items smaller than this many MB
    #[arg(long, default_value_t = 50, value_name = "MB")]
    min_size: u64,
    /// Only projects untouched for this many days (excludes caches)
    #[arg(long, value_name = "DAYS")]
    inactive: Option<u64>,
    /// Only these technologies, e.g. --tech rust,node
    #[arg(long, value_delimiter = ',')]
    tech: Vec<String>,
    /// Never look at these paths
    #[arg(long, value_name = "PATH")]
    exclude: Vec<PathBuf>,
}

impl Filter {
    fn whole_mac(&self) -> bool {
        self.paths.is_empty() && self.inactive.is_none() && self.tech.is_empty()
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{}", t!("error: {}", "erreur : {}", e));
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Res<ExitCode> {
    let home = platform::home().ok_or("home directory not found")?;
    let config = Config::load(&home)?;
    i18n::init(config.lang.as_deref());
    match cli.command {
        Cmd::Scan { filter, json } => {
            let (scanner, items, hidden) = analyse(&home, &config, &filter)?;
            if json {
                let docker = if filter.whole_mac() { system::docker_usage() } else { None };
                let report = serde_json::json!({
                    "items": items,
                    "hidden": { "count": hidden.0, "bytes": hidden.1 },
                    "unreadable": scanner.unreadable.load(Relaxed),
                    "docker": docker.unwrap_or_default().iter()
                        .map(|(kind, size, free)| serde_json::json!({ "kind": kind, "size": size, "reclaimable": free }))
                        .collect::<Vec<_>>(),
                });
                emit(&(serde_json::to_string_pretty(&report)? + "\n"))?;
            } else {
                emit(&scan_text(&scanner, &filter, &items, hidden))?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Clean { filter, options } => {
            if options.apply && system::is_root() {
                return Err(t!(
                    "refusing to delete as root: run without sudo",
                    "refus de supprimer en root : relance sans sudo"
                )
                .into());
            }
            if options.apply && !options.yes && !io::stdin().is_terminal() {
                return Err(t!(
                    "no terminal to ask for confirmation: add --yes",
                    "pas de terminal pour confirmer : ajoute --yes"
                )
                .into());
            }
            clean_command(&home, &config, &filter, options)
        }
        Cmd::History => {
            emit(&history_text(&home)?)?;
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Alert { action } => {
            emit(&alert::run(action, &home, &config)?)?;
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Status => {
            let (total, free) = platform::disk(&home).unwrap_or_default();
            let status = serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "french": i18n::french(),
                "alert": alert::enabled(&home),
                "total": total,
                "free": free,
            });
            emit(&format!("{status}\n"))?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn scanner(home: &Path, config: &Config, extra_exclude: &[PathBuf]) -> Res<Scanner> {
    // A mistyped exclusion must be an error, not an ignored protection.
    let mut exclude = extra_exclude.iter().map(|p| absolute(p)).collect::<Result<Vec<_>, _>>()?;
    for e in &config.exclude {
        let path = e.strip_prefix("~/").map_or_else(|| PathBuf::from(e), |r| home.join(r));
        exclude.push(absolute(&path)?);
    }
    Ok(Scanner {
        rules: Rules::with_config(config),
        usage: system::Usage::snapshot(),
        home: home.into(),
        exclude,
        unreadable: AtomicU64::new(0),
    })
}

fn absolute(p: &Path) -> Result<PathBuf, String> {
    dunce::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()))
}

type Analysis = (Scanner, Vec<Item>, (usize, u64));

fn analyse(home: &Path, config: &Config, filter: &Filter) -> Res<Analysis> {
    let roots = if filter.paths.is_empty() {
        vec![home.to_path_buf()]
    } else {
        filter.paths.iter().map(|p| absolute(p)).collect::<Result<_, _>>()?
    };
    let rules = Rules::with_config(config);
    for tech in &filter.tech {
        let mut known: Vec<&str> =
            rules.project.iter().map(|r| &*r.tech).chain(rules.cache.iter().map(|r| &*r.tech)).collect();
        if !known.iter().any(|k| k.eq_ignore_ascii_case(tech)) {
            known.sort();
            known.dedup();
            return Err(t!(
                "unknown technology {}. Known: {}",
                "techno inconnue {}. Connues : {}",
                tech,
                known.join(", ")
            )
            .into());
        }
    }
    let scanner = scanner(home, config, &filter.exclude)?;
    if io::stderr().is_terminal() {
        eprintln!("{}", t!("Analysing…", "Analyse en cours…"));
    }
    let mut items = scanner.run(&roots, filter.paths.is_empty() && filter.inactive.is_none());
    if let Some(days) = filter.inactive {
        items.retain(|i| i.inactive_days.is_some_and(|d| d >= days));
    }
    if !filter.tech.is_empty() {
        items.retain(|i| filter.tech.iter().any(|t| t.eq_ignore_ascii_case(&i.tech)));
    }
    let min = filter.min_size.saturating_mul(1 << 20);
    let small = items.iter().filter(|i| i.bytes < min);
    let hidden = (small.clone().count(), small.map(|i| i.bytes).sum());
    items.retain(|i| i.bytes >= min);
    Ok((scanner, items, hidden))
}

fn scan_text(scanner: &Scanner, filter: &Filter, items: &[Item], hidden: (usize, u64)) -> String {
    let mut s = String::new();
    for (level, color, title) in [
        (Level::Safe, "32", t!("SAFE: rebuilt automatically", "SANS RISQUE : se recrée tout seul")),
        (
            Level::Confirm,
            "33",
            t!("TO CONFIRM: must be reinstalled or checked", "À CONFIRMER : à réinstaller ou à vérifier"),
        ),
        (Level::Blocked, "31", t!("BLOCKED: DevLighten will not touch it", "BLOQUÉ : DevLighten n'y touchera pas")),
    ] {
        let group: Vec<&Item> = items.iter().filter(|i| i.level == level).collect();
        list(&mut s, &paint(color, &title), &group, &scanner.home);
    }
    if items.is_empty() {
        let _ = writeln!(s, "{}", t!("Nothing to report.", "Rien à signaler."));
    }
    let mut rebuild = BTreeMap::new();
    for i in items {
        rebuild.entry(&i.tech).or_insert_with(Vec::new).push(i.rebuild.as_str());
    }
    if !rebuild.is_empty() {
        let _ = writeln!(s, "\n{}", t!("How it comes back", "Comment ça revient"));
        for (tech, mut how) in rebuild {
            how.sort();
            how.dedup();
            let _ = writeln!(s, "  {tech:<11} {}", how.join(" ; "));
        }
    }
    if hidden.0 > 0 {
        let line = t!(
            "{} item(s) under {} MB hidden ({})",
            "{} élément(s) sous {} Mo masqués ({})",
            hidden.0,
            filter.min_size,
            human(hidden.1)
        );
        let _ = writeln!(s, "\n{line}");
    }
    if filter.whole_mac() {
        match system::docker_usage() {
            Some(rows) => {
                let _ =
                    writeln!(s, "\n{}", t!("DOCKER (not included in totals)", "DOCKER (non inclus dans les totaux)"));
                for (kind, size, free) in rows {
                    let advice = match kind.as_str() {
                        "Build Cache" => {
                            t!("safe: devlighten clean --docker", "sans risque : devlighten clean --docker")
                        }
                        "Local Volumes" => t!("may contain databases", "peut contenir des bases de données"),
                        _ => t!("not handled by DevLighten", "non géré par DevLighten"),
                    };
                    let _ = writeln!(
                        s,
                        "{size:>9}  {kind:<14} {}",
                        t!("reclaimable {} · {}", "récupérable {} · {}", free, advice)
                    );
                }
            }
            None => {
                let _ = writeln!(
                    s,
                    "\n{}",
                    t!("Docker: not running, not analysed", "Docker : absent ou arrêté, non analysé")
                );
            }
        }
    }
    let unreadable = scanner.unreadable.load(Relaxed);
    if unreadable > 0 {
        let line = t!(
            "{} unreadable directories: totals may be too low",
            "{} dossier(s) illisible(s) : totaux peut-être sous-estimés",
            unreadable
        );
        let _ = writeln!(s, "\n{line}");
    }
    s
}

fn list(s: &mut String, title: &str, group: &[&Item], home: &Path) {
    if group.is_empty() {
        return;
    }
    let _ = writeln!(s, "\n{title} ({})", human(group.iter().map(|i| i.bytes).sum()));
    for i in group {
        let age = i.inactive_days.map(|d| t!("  {} d", "  {} j", d)).unwrap_or_default();
        let _ = writeln!(s, "{:>9}  {:<11} {}{}", human(i.bytes), i.tech, short(&i.path, home), paint("2", &age));
        if !i.notes.is_empty() {
            let _ = writeln!(s, "{:>23}{}", "", paint("2", &i.notes.join(" · ")));
        }
    }
}

/// Items named with --select, and the ones that cannot be cleaned.
fn selected(scanner: &Scanner, paths: &[PathBuf]) -> (Vec<Item>, Vec<PathBuf>) {
    let (mut items, mut missing) = (vec![], vec![]);
    for path in paths {
        match scanner.source_of(path).and_then(|s| scanner.inspect(path, s)) {
            Some(item) => items.push(item),
            None => missing.push(path.clone()),
        }
    }
    (items, missing)
}

/// For the graphical app: acts on --select and --docker only, one JSON line per result.
fn clean_json(home: &Path, config: &Config, filter: &Filter, options: &CleanOptions) -> Res<ExitCode> {
    let mut scanner = scanner(home, config, &filter.exclude)?;
    let (items, missing) = selected(&scanner, &options.select);
    for path in missing {
        let detail = t!("no longer there or not recognised", "n'existe plus ou n'est pas reconnu");
        println!("{}", serde_json::json!({ "path": path, "status": "skipped", "bytes": 0, "detail": detail }));
    }
    let limit = if options.confirm { Level::Confirm } else { Level::Safe };
    let (approved, refused): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| i.level <= limit);
    let mut problems = false;
    let mut print = |item: &Item, outcome: &Outcome| {
        problems |= matches!(outcome, Outcome::Failed(_));
        println!("{}", serde_json::to_string(&Entry::new(item, outcome)).expect("an entry is valid JSON"));
    };
    for item in &refused {
        print(item, &Outcome::Skipped(item.notes.join(" · ")));
    }
    clean::clean(&mut scanner, &approved, &mut print)?;
    if options.docker {
        let entry = clean::clean_docker(home)?;
        problems |= entry.status == "failed";
        println!("{}", serde_json::to_string(&entry)?);
    }
    Ok(if problems { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

fn clean_command(home: &Path, config: &Config, filter: &Filter, options: CleanOptions) -> Res<ExitCode> {
    if options.json {
        return clean_json(home, config, filter, &options);
    }
    let CleanOptions { confirm, apply, yes, docker, select, .. } = options;
    let (mut scanner, items) = if select.is_empty() {
        let (scanner, items, _) = analyse(home, config, filter)?;
        (scanner, items)
    } else {
        let scanner = scanner(home, config, &filter.exclude)?;
        let (items, missing) = selected(&scanner, &select);
        if let Some(path) = missing.first() {
            return Err(t!(
                "not a directory DevLighten can clean: {}",
                "DevLighten ne sait pas nettoyer : {}",
                path.display()
            )
            .into());
        }
        (scanner, items)
    };
    let limit = if confirm { Level::Confirm } else { Level::Safe };
    let (picked, left): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| i.level <= limit);
    let mut s = String::new();
    let (safe, to_confirm): (Vec<Item>, Vec<Item>) = picked.into_iter().partition(|i| i.level == Level::Safe);
    list(&mut s, &paint("32", &t!("SAFE", "SANS RISQUE")), &safe.iter().collect::<Vec<_>>(), home);
    list(&mut s, &paint("33", &t!("TO CONFIRM", "À CONFIRMER")), &to_confirm.iter().collect::<Vec<_>>(), home);
    if docker {
        let _ = writeln!(s, "\n{}", t!("+ Docker build cache", "+ cache de build Docker"));
    }
    let sum = |l: Level| human(left.iter().filter(|i| i.level == l).map(|i| i.bytes).sum());
    if left.iter().any(|i| i.level == Level::Confirm) {
        let _ = writeln!(s, "\n{}", t!("{} more with --confirm", "{} de plus avec --confirm", sum(Level::Confirm)));
    }
    if left.iter().any(|i| i.level == Level::Blocked) {
        let _ = writeln!(
            s,
            "{}",
            t!("{} blocked (see devlighten scan)", "{} bloqués (voir devlighten scan)", sum(Level::Blocked))
        );
    }
    if safe.is_empty() && to_confirm.is_empty() && !docker {
        let _ = writeln!(s, "\n{}", t!("Nothing to clean.", "Rien à nettoyer."));
        emit(&s)?;
        return Ok(ExitCode::SUCCESS);
    }
    if !apply {
        let _ = writeln!(
            s,
            "\n{}",
            t!(
                "Simulation: nothing was deleted. Add --apply to delete.",
                "Simulation : rien n'a été supprimé. Ajoute --apply pour supprimer."
            )
        );
        emit(&s)?;
        return Ok(ExitCode::SUCCESS);
    }
    emit(&s)?;
    println!("\n{}", t!("Deletion is permanent (no Trash).", "La suppression est définitive (pas de Corbeille)."));

    let mut approved = Vec::new();
    if !safe.is_empty() {
        let total = human(safe.iter().map(|i| i.bytes).sum());
        if yes
            || ask(&t!(
                "Delete the {} SAFE item(s), {}?",
                "Supprimer les {} élément(s) SANS RISQUE, {} ?",
                safe.len(),
                total
            ))?
        {
            approved.extend(safe);
        }
    }
    for i in to_confirm {
        if yes || ask(&t!("Delete {} ({})?", "Supprimer {} ({}) ?", short(&i.path, home), human(i.bytes)))? {
            approved.push(i);
        }
    }
    let docker = docker && (yes || ask(&t!("Empty the Docker build cache?", "Vider le cache de build Docker ?"))?);

    let free = || platform::disk(home).map(|d| d.1);
    let before = free();
    let (mut removed, mut problems) = (0, false);
    clean::clean(&mut scanner, &approved, |item, outcome| {
        let path = short(&item.path, home);
        match outcome {
            Outcome::Removed(b) => {
                removed += b;
                println!("{} {:>9}  {path}", paint("32", "✓"), human(*b));
            }
            Outcome::Skipped(why) => {
                println!("{} {}", paint("33", "–"), t!("skipped {}: {}", "ignoré {} : {}", path, why))
            }
            Outcome::Failed(why) => {
                problems = true;
                println!("{} {}", paint("31", "✗"), t!("incomplete {}: {}", "incomplet {} : {}", path, why));
            }
        }
    })?;
    if docker {
        let entry = clean::clean_docker(home)?;
        if entry.status == "removed" {
            removed += entry.bytes;
            println!("{} {:>9}  Docker, {}", paint("32", "✓"), human(entry.bytes), entry.detail);
        } else {
            problems = true;
            println!("{} Docker: {}", paint("31", "✗"), entry.detail);
        }
    }
    println!("\n{}", t!("Deleted: {}", "Supprimé : {}", human(removed)));
    if let (Some(a), Some(b)) = (before, free()) {
        let gained = b.saturating_sub(a);
        println!("{}", t!("Free space: {} → {}", "Espace libre : {} → {}", human(a), human(b)));
        if removed > 1 << 30 && gained < removed / 2 {
            println!(
                "{}",
                t!(
                    "Not everything was returned yet: snapshots (Time Machine) or shared files (pnpm) may hold it.",
                    "Tout n'a pas encore été rendu : instantanés (Time Machine) ou fichiers partagés (pnpm) possibles."
                )
            );
        }
    }
    Ok(if problems { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

fn history_text(home: &Path) -> Res<String> {
    let entries = Journal::read(home)?;
    if entries.is_empty() {
        return Ok(t!("No deletion yet.", "Aucune suppression pour l'instant.") + "\n");
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let mut s = String::new();
    for e in &entries {
        let days = now.saturating_sub(e.time) / 86_400;
        let result = if e.status == "removed" { human(e.bytes) } else { e.status.clone() };
        let _ = writeln!(
            s,
            "{:>10}  {result:>9}  {:<11} {}",
            t!("{} d ago", "il y a {} j", days),
            e.tech,
            short(&e.path, home)
        );
        if !e.detail.is_empty() {
            let _ = writeln!(s, "{:>35}{}", "", paint("2", &e.detail));
        }
    }
    let _ = writeln!(s, "\nTotal : {}", human(entries.iter().map(|e| e.bytes).sum()));
    Ok(s)
}

fn ask(question: &str) -> io::Result<bool> {
    print!("{question} {} ", t!("[y/N]", "[o/N]"));
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes" | "o" | "oui"))
}

fn short(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(p) => format!("~{}{}", std::path::MAIN_SEPARATOR, p.display()),
        Err(_) => path.display().to_string(),
    }
}

fn paint(code: &str, s: &str) -> String {
    if s.is_empty() || !io::stdout().is_terminal() || std::env::var_os("NO_COLOR").is_some() {
        return s.to_string();
    }
    format!("\x1b[{code}m{s}\x1b[0m")
}

/// Printing into `head` must not crash.
fn emit(s: &str) -> io::Result<()> {
    match io::stdout().write_all(s.as_bytes()) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        r => r,
    }
}
