//! Language for strings built in Rust (the .slint strings use `@tr` + translations/tr). A fresh install
//! follows the system language (`system::system_language`); existing settings keep theirs.

use std::sync::atomic::{AtomicBool, Ordering};

static TURKISH: AtomicBool = AtomicBool::new(true);

pub fn set_language(lang: &str) {
    let tr = lang != "en";
    TURKISH.store(tr, Ordering::Relaxed);
    let _ = slint::select_bundled_translation(if tr { "tr" } else { "en" });
}

#[cfg(test)]
pub fn set_language_for_test(turkish: bool) {
    TURKISH.store(turkish, Ordering::Relaxed);
}

pub fn is_turkish() -> bool {
    TURKISH.load(Ordering::Relaxed)
}

/// Picks the English or Turkish text.
pub fn t(en: &'static str, tr: &'static str) -> &'static str {
    if is_turkish() { tr } else { en }
}

/// Fills `{}` placeholders in order.
pub fn fill(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut i = 0;
    while let Some(pos) = rest.find("{}") {
        out.push_str(&rest[..pos]);
        if let Some(a) = args.get(i) {
            out.push_str(&a.to_string());
        }
        i += 1;
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}

/// `tf!("en {}", "tr {}", x)`
#[macro_export]
macro_rules! tf {
    ($en:expr, $tr:expr $(, $arg:expr)* $(,)?) => {
        $crate::i18n::fill($crate::i18n::t($en, $tr), &[$(&$arg as &dyn std::fmt::Display),*])
    };
}

/// "2 h 5 min" / "2 sa 5 dk"
pub fn duration(secs: i64) -> String {
    let secs = secs.max(0);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if is_turkish() {
        if h > 0 { format!("{h} sa {m} dk") } else { format!("{m} dk") }
    } else if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

/// "Today", "Yesterday", "3 days ago".
pub fn ago(unix: Option<i64>) -> String {
    let Some(ts) = unix else { return t("Not played yet", "Henüz oynanmadı").into() };
    let days = (vesper_core::now_unix() - ts).max(0) / 86_400;
    match days {
        0 => t("Today", "Bugün").into(),
        1 => t("Yesterday", "Dün").into(),
        d if d < 30 => crate::tf!("{} days ago", "{} gün önce", d),
        d => crate::tf!("{} months ago", "{} ay önce", d / 30),
    }
}

pub fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1_048_575 => format!("{:.0} KB", n as f64 / 1024.0),
        1_048_576..=1_073_741_823 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", n as f64 / 1_073_741_824.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_and_language() {
        assert_eq!(fill("a {} b {}", &[&1, &"x"]), "a 1 b x");
        assert_eq!(fill("none", &[]), "none");
        TURKISH.store(false, Ordering::Relaxed);
        assert_eq!(crate::tf!("{} mods", "{} mod", 3), "3 mods");
        assert_eq!(duration(3700), "1 h 1 min");
        TURKISH.store(true, Ordering::Relaxed);
        assert_eq!(crate::tf!("{} mods", "{} mod", 3), "3 mod");
        assert_eq!(duration(3700), "1 sa 1 dk");
        assert_eq!(bytes(1536), "2 KB");
    }
}
