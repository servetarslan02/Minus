pub mod audit_and_maintenance;
pub mod builtin_dispatch;
pub mod cache_store;
pub mod guard;
pub mod hooks;
pub mod mcp_client;
pub mod project_intel;
pub mod sandbox;
pub mod screen_capture;
pub mod todos;
pub mod unity_bridge;
pub mod web_search;

pub use builtin_dispatch::{
    canonical_namespace, canonical_tool_name, dispatch_builtin_tool, load_unity_tools,
};
pub use cache_store::tool_cache;
use minus_core::safe_resolve_under;
use minus_memory::open_sqlite_ro;
use serde_json::{json, Value};
use std::{fs, path::Path};

pub fn expand_query_terms(root: &Path, query: &str) -> Vec<String> {
    let q_low = query.trim().to_lowercase();
    let mut terms = Vec::new();
    if q_low.is_empty() {
        return terms;
    }
    terms.push(q_low.clone());
    for rel in [
        "data/veri/esanlam_sozcu.json",
        "data/veri/takma_adlar.json",
        "arac_sistemi/esanlam_sozcu.json",
        "arac_sistemi/takma_adlar.json",
    ] {
        let p = root.join(rel);
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
                for (k, v) in map {
                    let k_low = k.to_lowercase();
                    if k_low == q_low || q_low.contains(&k_low) {
                        if let Some(arr) = v.as_array() {
                            for item in arr {
                                if let Some(s) = item.as_str() {
                                    terms.push(s.to_lowercase());
                                }
                            }
                        } else if let Some(s) = v.as_str() {
                            terms.push(s.to_lowercase());
                        }
                    }
                }
            }
        }
    }
    terms.sort();
    terms.dedup();
    terms
}

pub fn search_tools(arac_index_db: &Path, ns_filter: &str, search: &str) -> Value {
    search_tools_with_root(arac_index_db, None, ns_filter, search)
}

pub fn search_tools_with_root(
    arac_index_db: &Path,
    synonym_root: Option<&Path>,
    ns_filter: &str,
    search: &str,
) -> Value {
    let mut tools = Vec::new();
    let mut namespaces = Vec::new();
    let terms = match synonym_root {
        Some(r) => expand_query_terms(r, search),
        None if !search.trim().is_empty() => vec![search.trim().to_lowercase()],
        None => Vec::new(),
    };
    if arac_index_db.exists() {
        if let Ok(conn) = open_sqlite_ro(arac_index_db) {
            if let Ok(mut stmt) =
                conn.prepare("SELECT ns, COUNT(*) FROM araclar GROUP BY ns ORDER BY ns")
            {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok(json!({ "ns": r.get::<_, String>(0)?, "count": r.get::<_, i64>(1)? }))
                }) {
                    for row in rows.flatten() {
                        namespaces.push(row);
                    }
                }
            }
            if let Ok(mut stmt) = conn.prepare(
                "SELECT ns, ad, baslik, aciklama, kategori FROM araclar ORDER BY ns, ad",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    ))
                }) {
                    for (ns, ad, baslik, aciklama, kategori) in rows.flatten() {
                        if !ns_filter.is_empty() && ns != ns_filter {
                            continue;
                        }
                        if !terms.is_empty() {
                            let hay = format!(
                                "{} {} {} {}",
                                ns.to_lowercase(),
                                ad.to_lowercase(),
                                baslik.to_lowercase(),
                                aciklama.to_lowercase()
                            );
                            if !terms.iter().any(|t| hay.contains(t)) {
                                continue;
                            }
                        }
                        tools.push(json!({
                            "ns": ns,
                            "ad": ad,
                            "baslik": baslik,
                            "aciklama": aciklama,
                            "kategori": kategori
                        }));
                    }
                }
            }
        }
    }
    json!({ "tools": tools, "namespaces": namespaces, "token_logs": [], "secim_logs": [] })
}

pub fn read_text_file_safe(root: &Path, rel: &str) -> Result<String, String> {
    let p = safe_resolve_under(root, rel).ok_or_else(|| "Geçersiz yol".to_string())?;
    fs::read_to_string(&p).map_err(|e| e.to_string())
}

pub fn write_text_file_safe(root: &Path, rel: &str, content: &str) -> Result<(), String> {
    let p = safe_resolve_under(root, rel).ok_or_else(|| "Geçersiz yol".to_string())?;
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&p, content).map_err(|e| e.to_string())
}

/// `ekran_mcp.py` sabit politikası: tam boyut görüntü (2560x1600), kullanıcı kilidi kapalı.
pub mod screen_policy {
    pub const MAX_IMAGE_WIDTH: u32 = 2560;
    pub const MAX_IMAGE_HEIGHT: u32 = 1600;
    pub const USER_CONTROL_LOCK_ENABLED: bool = false;
}

/// `arac_sistemi/kopru.py` çekirdek eşleşme ve semantik önbellek kuralları.
pub mod bridge {
    use std::collections::BTreeSet;

    /// `kopru.py`: `_SEMANTIK_ESIK = 0.40`
    pub const SEMANTIC_CACHE_THRESHOLD: f64 = 0.40;

    /// Token tabanlı Jaccard benzerliği (`kopru.py` semantik önbellek L2 katmanı).
    pub fn semantic_token_similarity(a: &str, b: &str) -> f64 {
        let ta: BTreeSet<String> = a
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 2)
            .map(|w| w.to_string())
            .collect();
        let tb: BTreeSet<String> = b
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 2)
            .map(|w| w.to_string())
            .collect();
        if ta.is_empty() && tb.is_empty() {
            return 1.0;
        }
        if ta.is_empty() || tb.is_empty() {
            return 0.0;
        }
        let inter = ta.intersection(&tb).count() as f64;
        let union = ta.union(&tb).count() as f64;
        inter / union
    }

    /// `kopru.py` (`takma_esler`): yalnızca tek kelimeli takma adlarda tam eşitlik veya ön-ek.
    pub fn alias_matches(word: &str, aliases: &[&str]) -> bool {
        let w = word.trim().to_lowercase();
        if w.is_empty() || w.contains(' ') {
            return false;
        }
        for a in aliases {
            let al = a.trim().to_lowercase();
            if al.is_empty() || al.contains(' ') {
                continue;
            }
            if al == w || al.starts_with(&w) || w.starts_with(&al) {
                return true;
            }
        }
        false
    }

    /// `arac_yukle` karşılığı: `arac-index.db` içinden tek bir aracın tam metadata kaydını getirir.
    /// Hem `ns.ad` hem de yalın `ad` biçimini destekler.
    pub fn get_tool_schema(arac_index_db: &std::path::Path, ns_and_name: &str) -> Option<serde_json::Value> {
        let key = ns_and_name.trim();
        if key.is_empty() || !arac_index_db.exists() {
            return None;
        }
        let conn = minus_memory::open_sqlite_ro(arac_index_db).ok()?;
        let row_mapper = |r: &rusqlite::Row<'_>| {
            Ok(serde_json::json!({
                "ns": r.get::<_, String>(0)?,
                "ad": r.get::<_, String>(1)?,
                "baslik": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                "aciklama": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                "kategori": r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            }))
        };
        if let Some((ns, ad)) = key.split_once('.') {
            conn.query_row(
                "SELECT ns, ad, baslik, aciklama, kategori FROM araclar WHERE ns = ?1 AND ad = ?2 LIMIT 1",
                [ns, ad],
                row_mapper,
            )
            .ok()
        } else {
            conn.query_row(
                "SELECT ns, ad, baslik, aciklama, kategori FROM araclar WHERE ad = ?1 LIMIT 1",
                [key],
                row_mapper,
            )
            .ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_blocks_llama_kill_and_port_18081() {
        assert!(guard::check_command("Stop-Process -Name llama-server -Force").is_err());
        assert!(guard::check_command("taskkill /F /PID 18081").is_err());
        assert!(guard::check_command("Get-Date").is_ok());
    }

    #[test]
    fn guard_blocks_unity_assets_delete() {
        let cmd = r#"Remove-Item "C:\Users\serve\Jarvis\OyunStudyo\projeler\Test\Assets\Foo.cs""#;
        assert!(guard::check_command(cmd).is_err());
        assert!(guard::check_command(r#"Remove-Item "C:\Temp\foo.txt""#).is_ok());
    }

    #[test]
    fn guard_suggests_posix_hints() {
        assert_eq!(
            guard::posix_hint("grep foo bar"),
            Some("grep yerine Select-String".to_string())
        );
        assert_eq!(guard::posix_hint("Get-ChildItem"), None);
    }

    #[test]
    fn hooks_clean_screen_params_rules() {
        let inp = json!({
            "use_annotation": true,
            "use_dom": true,
            "use_ui_tree": false,
            "mode": "None",
            "text": "None"
        });
        let out = hooks::clean_screen_params("ekran.Snapshot", &inp);
        assert_eq!(out["use_annotation"], json!(false));
        assert_eq!(out["use_ui_tree"], json!(true));
        assert_eq!(out["mode"], Value::Null);
        assert_eq!(out["text"], json!("None"));
    }

    #[test]
    fn hooks_strip_ps_noise() {
        let raw = "Boom\nBoom\nAt line:1 char:1\n+ foo\n+ ~~~\n+ CategoryInfo : ObjectNotFound\n+ FullyQualifiedErrorId : CmdNotFound\n";
        let clean = hooks::strip_ps_error_noise(raw);
        assert_eq!(clean, "Boom  (x2)");
    }

    #[test]
    fn hooks_unity_csharp_and_json_validation() {
        assert!(hooks::check_unity_csharp("var c = new CinemachineVirtualCamera();").is_some());
        assert!(hooks::check_unity_csharp("var c = new CinemachineCamera();").is_none());
        assert!(hooks::validate_file_syntax("ayar.json", "{bad}").is_some());
        assert!(hooks::validate_file_syntax("ayar.json", "{\"ok\":true}").is_none());
    }

    #[test]
    fn hooks_unwrap_redirect_param() {
        let u = hooks::unwrap_redirect_param("/l/?uddg=foo%2Fbar%3Fa%3D1&rut=1");
        assert_eq!(u, "foo/bar?a=1");
    }

    #[test]
    fn bridge_semantic_and_alias_rules() {
        let sim = bridge::semantic_token_similarity("ekran goruntusu al", "ekran goruntusu cek");
        assert!(sim >= bridge::SEMANTIC_CACHE_THRESHOLD);
        assert!(bridge::alias_matches("browser", &["tarayici", "browser_click"]));
        assert!(!bridge::alias_matches("browser", &["browser kapat"]));
    }

    #[test]
    fn screen_policy_constants() {
        assert_eq!(screen_policy::MAX_IMAGE_WIDTH, 2560);
        assert_eq!(screen_policy::MAX_IMAGE_HEIGHT, 1600);
        assert!(!screen_policy::USER_CONTROL_LOCK_ENABLED);
    }

    #[test]
    fn web_search_strip_tags_and_ddg_parse() {
        let html = r#"<a rel="nofollow" class="result__a" href="/l/?uddg=foo%2Fbar"><b>Rust</b> Guide</a><a class="result__snippet">Fast &amp; safe.</a>"#;
        let res = web_search::parse_ddg_html(html, 5);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0]["title"], json!("Rust Guide"));
        assert_eq!(res[0]["href"], json!("foo/bar"));
        assert_eq!(res[0]["snippet"], json!("Fast & safe."));
    }

    #[test]
    fn web_search_ddg_parse_survives_multibyte_utf8_at_3000_byte_boundary() {
        let padding = "ş".repeat(1505); // 3010 byte (2 byte/char) -> 3000. bayt sınırında UTF-8!
        let html = format!(
            r#"<a class="result__a" href="https://example.com">Türkçe Başlık</a>{padding}<a class="result__snippet">Özet</a>"#
        );
        let res = web_search::parse_ddg_html(&html, 5);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0]["title"], json!("Türkçe Başlık"));
    }

    #[test]
    fn phase3_security_regressions_guard_cache_audit_and_todos() {
        assert!(guard::check_command("Invoke-CimMethod -ClassName Win32_Process -MethodName Terminate -Filter \"Name='minus.exe'\"").is_err());
        assert!(guard::check_command("taskkill /F /IM qwen4-hiz-rust.exe").is_err());
        assert!(guard::check_command(r#"ri "C:\Users\serve\Jarvis\OyunStudyo\projeler\Demo\Assets\A.cs""#).is_err());

        assert!(!tool_cache::is_readonly_shell_command("git status\nRemove-Item foo.txt"));
        assert!(!tool_cache::is_readonly_shell_command("dir\r\ndel secret.txt"));

        let tmp = std::env::temp_dir().join(format!("minus_tools_p3_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        assert!(audit_and_maintenance::append_audit_log(&tmp, "../kacis", &json!({"a": 1})).is_err());

        let tf = tmp.join("todos.json");
        todos::save_todos(&tf, &[json!({"id": "todo_5", "aciklama": "eski", "durum": "bitti"})]).unwrap();
        let next = todos::add_todo(&tf, "yeni").unwrap();
        assert_eq!(next["id"], json!("todo_6"), "silinmiş aralık sonrası ID çakışmamalı");
        let _ = fs::remove_dir_all(&tmp);
    }
}

