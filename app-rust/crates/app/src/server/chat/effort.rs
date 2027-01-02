//! Düşünme seviyesini ve bütçesini seçer.

use super::*;

/// Düzey göndermeyen turların (ön okuma, sıkıştırma, zamanlanmış görev) düzeyi: ekranda modelin yanında görünen değer.
pub(super) fn default_reasoning_effort(state: &AppState, model: &str) -> String {
    let ini = parse_ini_sections(&fs::read_to_string(&state.paths.modeller_ini).unwrap_or_default());
    let shown = match ini.get(model) {
        Some(section) => section.get("reasoning-effort").cloned(),
        None => minus_agent::find_strata_config_for_model(model).and_then(|c| c["effort"].as_str().map(str::to_string)),
    };
    let common = || ini.get("*")?.get("reasoning-effort").cloned();
    [shown, read_reasoning_effort_from_yaml(&state.paths.qwen_yaml, model), common()]
        .into_iter()
        .flatten()
        .map(|level| level.trim().to_ascii_lowercase())
        .map(|level| if level == "none" { "off".into() } else { level })
        .find(|level| matches!(level.as_str(), "off" | "low" | "medium" | "high" | "xhigh"))
        .unwrap_or_else(|| "high".to_string())
}

pub(in super::super) fn select_adaptive_effort(prompt: &str, open_todos: usize) -> &'static str {
    let trimmed = prompt.trim();
    let chars = trimmed.chars().count();
    let low = trimmed.to_lowercase();
    const HIGH_SUBSTRINGS: &[&str] = &[
        "```",
        ".rs",
        ".py",
        ".js",
        ".jsx",
        ".ts",
        ".tsx",
        ".toml",
        ".sql",
        ".json",
        "cargo.toml",
        "düzelt",
        "duzelt",
        "hata",
        "mimari",
        "refactor",
        "yarış",
        "compaction",
        "migration",
        "denetle",
        "analiz",
        "optimize",
        "implement",
        "debug",
        "planla",
        "kapsamlı",
    ];
    const HIGH_WORDS: &[&str] = &["bug", "race", "fix", "audit", "crash", "panic"];
    let has_high_word = low
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| HIGH_WORDS.contains(&w));
    if open_todos >= 2
        || chars >= 220
        || has_high_word
        || HIGH_SUBSTRINGS.iter().any(|s| low.contains(s))
    {
        return "high";
    }
    if chars < 60 && open_todos == 0 {
        return "low";
    }
    "medium"
}

/// "auto" sohbetin istem metnindeki düzey: önbellekte hangi metin varsa o, yoksa açılışta ısıtılan metin.
/// Modele düşünmemeyi ya da az düşünmeyi söyleyen düzeyler, zor bir işte sınırı açmayı boşa çıkaracağından kullanılmaz.
pub(super) fn auto_prompt_effort<'a>(live: Option<&'a str>, default: &'a str) -> &'a str {
    [live.unwrap_or(""), default].into_iter().find(|e| matches!(*e, "medium" | "high" | "xhigh")).unwrap_or("medium")
}

/// "auto" düzeyinin yerel motordaki karşılığı: en çok kaç belirteç düşünülür. `None` sınırsızdır.
pub(super) fn auto_thinking_budget(level: &str) -> Option<u64> {
    match level {
        "low" => Some(512),
        "medium" => Some(3000),
        _ => None,
    }
}

pub(in super::super) fn escalate_effort(cur: &str) -> String {
    match cur.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "low" => "medium".to_string(),
        "medium" => "high".to_string(),
        "high" => "xhigh".to_string(),
        other => other.to_string(),
    }
}
