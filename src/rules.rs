use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Safe,
    Confirm,
    #[serde(skip_deserializing)]
    Blocked,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRule {
    pub tech: String,
    pub markers: Vec<String>,
    pub dir: String,
    pub require: Option<String>,
    pub level: Level,
    #[serde(default)]
    pub locks: Vec<String>,
    #[serde(default)]
    pub protect: Vec<String>,
    #[serde(default)]
    pub protect_skip: Vec<String>,
    pub rebuild: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheRule {
    pub tech: String,
    /// Systems where this location exists; everywhere if empty.
    #[serde(default)]
    pub os: Vec<String>,
    pub path: String,
    pub level: Level,
    #[serde(default)]
    pub process: Vec<String>,
    pub java_main: Option<String>,
    pub rebuild: String,
}

impl CacheRule {
    pub fn location(&self, home: &Path) -> PathBuf {
        // Rebuilt piece by piece to get the separators of the system.
        home.join(&self.path).components().collect()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub lang: Option<String>,
    /// Paths DevLighten must never look at; `~/` is accepted.
    pub exclude: Vec<String>,
    pub project: Vec<ProjectRule>,
    pub cache: Vec<CacheRule>,
}

pub struct Rules {
    pub project: Vec<ProjectRule>,
    pub cache: Vec<CacheRule>,
}

impl Config {
    fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        // A typo such as `dir = ".."` or `path = ""` must never select a whole home directory.
        let plain = |s: &str| !s.is_empty() && Path::new(s).components().all(|c| matches!(c, Component::Normal(_)));
        for r in &config.project {
            if !plain(&r.dir)
                || Path::new(&r.dir).components().count() != 1
                || r.markers.is_empty()
                || !r.markers.iter().all(|m| plain(m))
            {
                return Err(format!("[[project]] {}: invalid dir or markers", r.tech));
            }
        }
        for c in &config.cache {
            if !plain(&c.path) || Path::new(&c.path).components().count() < 2 {
                return Err(format!("[[cache]] {}: path must be a subdirectory such as \"Library/Caches/x\"", c.tech));
            }
        }
        Ok(config)
    }

    pub fn path(home: &Path) -> PathBuf {
        home.join(".config/devlighten/config.toml")
    }

    pub fn load(home: &Path) -> Result<Self, String> {
        let path = Self::path(home);
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}

impl Rules {
    pub fn with_config(config: &Config) -> Self {
        let builtin = Config::parse(include_str!("../rules.toml")).expect("invalid built-in rules");
        Self {
            project: [builtin.project, config.project.clone()].concat(),
            cache: [builtin.cache, config.cache.clone()]
                .concat()
                .into_iter()
                .filter(|c| c.os.is_empty() || c.os.iter().any(|o| o == std::env::consts::OS))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dangerous_custom_rules_are_rejected() {
        for path in ["", "..", "/", "Library", "../x/y", "/etc/x"] {
            let text = format!("[[cache]]\ntech='x'\npath='{path}'\nlevel='safe'\nrebuild='x'");
            assert!(Config::parse(&text).is_err(), "{path:?} accepted");
        }
        for dir in ["", ".", "..", "a/b", "/"] {
            let text = format!("[[project]]\ntech='x'\nmarkers=['a']\ndir='{dir}'\nlevel='safe'\nrebuild='x'");
            assert!(Config::parse(&text).is_err(), "{dir:?} accepted");
        }
        assert!(Config::parse("lnag = 'fr'").is_err(), "typo accepted");
    }

    #[test]
    fn builtin_rules_are_valid() {
        assert!(!Rules::with_config(&Config::default()).cache.is_empty());
    }
}
