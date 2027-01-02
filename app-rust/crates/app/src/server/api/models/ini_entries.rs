//! modeller.ini girdileri.

use super::*;

/// 3. `modeller.ini` içinde olup yukarıda eşleşmeyen yerel girdiler.
pub(super) fn add_ini_entries(ini_sections: &minus_core::IniSections, models: &mut Vec<Value>, matched_ini_sections: &mut std::collections::HashSet<String>) {
    // 3. modeller.ini'de olup yukarıda eşleşmeyen yerel girdiler ([*] ve [strata] hariç)
    for (sec, kv) in ini_sections {
        if sec == "*"
            || sec.eq_ignore_ascii_case("strata")
            || sec.eq_ignore_ascii_case("global")
            || matched_ini_sections.contains(sec)
        {
            continue;
        }
        let model_path = kv.get("model").cloned().unwrap_or_default();
        if model_path.is_empty()
            || model_path.starts_with("http://")
            || model_path.starts_with("https://")
        {
            continue;
        }
        let p = Path::new(&model_path);
        let exists = p.exists();
        let sz_gb = if exists {
            fs::metadata(p)
                .map(|m| round2(m.len() as f64 / (1024.0 * 1024.0 * 1024.0)))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        models.push(json!({
            "id": sec,
            "name": sec,
            "quant": detect_quant_from_name(&model_path),
            "repo": "modeller.ini",
            "provider": "llama.cpp",
            "in_ini": sec,
            "path": model_path,
            "missing_on_disk": !exists,
            "is_complete": exists,
            "size_gb": sz_gb,
            "shards": if exists { "1/1" } else { "0/1" },
            "kind": "llm",
            "ini_config": kv
        }));
    }
}
