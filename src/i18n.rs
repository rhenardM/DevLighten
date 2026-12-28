use std::sync::OnceLock;

static FRENCH: OnceLock<bool> = OnceLock::new();

/// Order: DEVLIGHTEN_LANG, configuration file, system locale; English otherwise.
pub fn init(configured: Option<&str>) {
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    let lang = var("DEVLIGHTEN_LANG")
        .or_else(|| configured.map(str::to_string))
        .or_else(|| var("LC_ALL"))
        .or_else(|| var("LANG"));
    let _ = FRENCH.set(lang.is_some_and(|l| l.starts_with("fr")));
}

pub fn french() -> bool {
    *FRENCH.get().unwrap_or(&false)
}

/// `t!("english {}", "français {}", value)`
#[macro_export]
macro_rules! t {
    ($en:literal, $fr:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::french() { format!($fr $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}

pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    let (value, digits, en, fr) = match bytes {
        0..=1_048_575 => (b / 1024.0, 0, "KB", "Ko"),
        1_048_576..=1_073_741_823 => (b / 1_048_576.0, 0, "MB", "Mo"),
        _ => (b / 1_073_741_824.0, 1, "GB", "Go"),
    };
    format!("{value:.digits$} {}", if french() { fr } else { en })
}
