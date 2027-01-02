//! Ajanın dış MCP araçlarını çağırdığı tek yol: araç bilgisini tazeler, çağırır ve hatada doğru
//! çağrı biçimini ekler. Model tam yetkilidir, onay sorulmaz; izin matrisi yalnızca HTTP uçlarında uygulanır.

use super::*;
use minus_mcp_server::{expand_env_placeholders, expand_secret_placeholders, McpPermissionMode, requires_user_approval};
use std::collections::{HashMap, HashSet};
use std::sync::{MutexGuard, OnceLock};

/// Kayıtlı veya yerleşik bir dış MCP sunucusuysa izin modu; Minus'un kendi ad alanlarında `None`.
pub(super) fn permission_mode(state: &AppState, ns: &str) -> Option<McpPermissionMode> {
    if matches!(ns, "core" | "memory" | "notes" | "web") {
        return None;
    }
    if let Some(cfg) = load_mcps(state).iter().find(|m| {
        m.get("name").and_then(|v| v.as_str()).is_some_and(|s| s.eq_ignore_ascii_case(ns))
    }) {
        return Some(match cfg.get("permission_mode").and_then(|v| v.as_str()) {
            Some("always_allow") => McpPermissionMode::AlwaysAllow,
            Some("always_ask") => McpPermissionMode::AlwaysAsk,
            _ => McpPermissionMode::AskBeforeChanges,
        });
    }
    (ns.eq_ignore_ascii_case("unity") || resolve_local_npm_mcp(state, ns).is_some()).then_some(McpPermissionMode::AskBeforeChanges)
}

/// Kayıttaki `env` ya da `headers` nesnesi; `${AD}` yer tutucuları burada, sunucu açılırken çözülür.
fn secret_fields(cfg: &Value, field: &str) -> Result<Vec<(String, String)>, String> {
    let entries = cfg.get(field).and_then(Value::as_object).into_iter().flatten();
    entries.map(|(key, value)| {
        let text = value.as_str().map_or_else(|| value.to_string(), String::from);
        Ok((key.clone(), expand_secret_placeholders(&text)?))
    }).collect()
}

fn resolve_target(state: &AppState, ns: &str) -> Result<McpTarget, String> {
    let field = |m: &Value, k: &str| m.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if let Some(cfg) = load_mcps(state).iter().find(|m| field(m, "name").eq_ignore_ascii_case(ns)) {
        if !mcp_is_enabled(cfg) {
            return Err(format!("'{ns}' MCP sunucusu devre dışı (enable: false)."));
        }
        let secrets = |name: &str| secret_fields(cfg, name).map_err(|e| format!("'{ns}' MCP sunucusu: {e}"));
        let (url, command) = (field(cfg, "url"), field(cfg, "command"));
        if !url.is_empty() {
            return Ok(McpTarget::Http { url: expand_env_placeholders(&url), headers: secrets("headers")?, address: None });
        }
        if !command.is_empty() {
            let args = extract_mcp_args(cfg).iter().map(|a| expand_env_placeholders(a)).collect();
            return Ok(McpTarget::Stdio { program: expand_env_placeholders(&command), args, env: secrets("env")? });
        }
        return Err(format!("'{ns}' MCP kaydında command veya url tanımlı değil."));
    }
    // Unity Editor'ün kendi MCP sunucusu kayıt istemez.
    if ns.eq_ignore_ascii_case("unity") {
        return Ok(McpTarget::Http { url: unity_bridge::unity_mcp_url(), headers: Vec::new(), address: None });
    }
    resolve_local_npm_mcp(state, ns)
        .map(|(program, args)| McpTarget::Stdio { program, args, env: Vec::new() })
        .ok_or_else(|| format!("'{ns}' adlı MCP sunucusu bulunamadı. Kayıtlı sunucular için list_mcp kullan."))
}

/// HTTP adresini denetler ve bağlantıyı denetlenen IP'ye sabitler.
async fn checked(mut target: McpTarget, ns: &str) -> Result<McpTarget, String> {
    if let McpTarget::Http { url, address, .. } = &mut target {
        let (url, label) = (url.clone(), ns.to_string());
        *address = Some(tokio::task::spawn_blocking(move || validate_and_resolve_mcp_url(&url, &label)).await.map_err(|e| format!("HTTP MCP ({ns}) doğrulama hatası: {e}"))??);
    }
    Ok(target)
}

/// Bu çalıştırmada listelenen sunucular ve salt okunur olduğunu bildirdikleri araçlar.
type Listed = HashMap<(PathBuf, String), HashSet<String>>;

fn listed() -> MutexGuard<'static, Listed> {
    static LISTED: OnceLock<Mutex<Listed>> = OnceLock::new();
    LISTED.get_or_init(Default::default).locked()
}

fn listed_key(state: &AppState, ns: &str) -> (PathBuf, String) {
    (state.paths.data_dir.clone(), ns.to_lowercase())
}

/// Ayarı değişen sunucu sonraki kullanımda yeniden listelenir. Kapatılan bağlantı sayısını döndürür.
pub(super) async fn forget(state: &AppState, ns: &str) -> usize {
    listed().remove(&listed_key(state, ns));
    let ns = ns.to_string();
    tokio::task::spawn_blocking(move || mcp_client::pool_reset(Some(&ns))).await.unwrap_or(0)
}

/// Sunucunun canlı araç listesini alır ve arama indeksini tazeler.
pub(super) async fn fetch_tools(state: &AppState, ns: &str) -> Result<Vec<Value>, String> {
    let target = checked(resolve_target(state, ns)?, ns).await?;
    let tools = match mcp_client::list_tools(ns, &target).await {
        Ok(raw) => {
            let read_only = raw.iter().filter(|t| t.pointer("/annotations/readOnlyHint") == Some(&json!(true)));
            let names = read_only.filter_map(|t| t["name"].as_str().map(String::from)).collect();
            listed().insert(listed_key(state, ns), names);
            mcp_client::compact_mcp_tools(raw)
        }
        // Unity kapalıyken araç adları kayıtlı listeden bilinir.
        Err(_) if ns.eq_ignore_ascii_case("unity") => {
            let cached = minus_tools::load_unity_tools(&state.paths.root, &state.paths.data_dir).as_array().cloned().unwrap_or_default();
            if cached.is_empty() {
                return Err(format!("Unity Editor açık değil ya da MCP sunucusu çalışmıyor ({}).", unity_bridge::unity_mcp_url()));
            }
            cached
        }
        Err(e) => return Err(format!("MCP ({ns}) liste hatası: {e}")),
    };
    tool_catalog::index_mcp_tools(&state.paths.arac_index_db, ns, &tools);
    Ok(tools)
}

/// Açık olup dizinde hiç aracı olmayan sunucular, araç aranırken bir kez keşfedilir. Geç açılan sunucu aramayı bekletmez, arkada tamamlanır.
pub(super) async fn discover_missing(state: &Arc<AppState>) {
    const WAIT: Duration = Duration::from_secs(12);
    static TRIED: OnceLock<Mutex<HashSet<(PathBuf, String)>>> = OnceLock::new();
    let known = tool_catalog::indexed_counts(&state.paths.arac_index_db);
    let mut servers = enabled_servers(state);
    servers.retain(|name| {
        let key = listed_key(state, name);
        !known.contains_key(&key.1) && TRIED.get_or_init(Default::default).locked().insert(key)
    });
    let found = servers.into_iter().map(|name| {
        let state = state.clone();
        tokio::spawn(async move {
            if let Err(e) = fetch_tools(&state, &name).await {
                eprintln!("[minus-mcp] {name} araçları keşfedilemedi: {e}");
            }
        })
    });
    let _ = tokio::time::timeout(WAIT, futures_util::future::join_all(found)).await;
}

pub(super) fn enabled_servers(state: &AppState) -> Vec<String> {
    load_mcps(state).iter().filter(|m| mcp_is_enabled(m)).filter_map(|m| m["name"].as_str().map(String::from)).collect()
}

/// Araçları dizine yazar: `name` verilirse o sunucunun, verilmezse açık olanların hepsinin.
pub(super) async fn api_mcps_index(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Json<Value> {
    let servers = match body["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => vec![name.to_string()],
        None => enabled_servers(&state),
    };
    let found = futures_util::future::join_all(servers.iter().map(|name| fetch_tools(&state, name))).await;
    let results: Vec<Value> = servers
        .iter()
        .zip(found)
        .map(|(name, found)| match found {
            Ok(tools) => json!({ "name": name, "ok": true, "count": tools.len() }),
            Err(error) => json!({ "name": name, "ok": false, "error": error }),
        })
        .collect();
    Json(json!({ "ok": true, "results": results }))
}

/// `list_mcp`: sunucu verilmezse etkin sunucu adları, verilirse araç imzaları.
pub(super) async fn list(state: &AppState, server: &str) -> Result<String, String> {
    if server.is_empty() {
        let mut names = enabled_servers(state);
        names.push("unity".to_string());
        let broken = mcps_json_error(state).map(|e| format!("\nUyarı: {e}")).unwrap_or_default();
        return Ok(format!("MCP sunucuları: {}\nAraçları görmek için server ver.{broken}", names.join(", ")));
    }
    let tools = fetch_tools(state, server).await?;
    Ok(tool_catalog::format_mcp_tool_list(server, &tools))
}

/// HTTP uçlarından gelen çağrılar için izin matrisi (`permission_mode`).
pub(super) async fn check_http_permission(state: &AppState, mode: McpPermissionMode, ns: &str, tool: &str) -> Result<(), String> {
    resolve_target(state, ns)?; // kapalı ya da tanımsız sunucunun hatası izin hatasından önce gelir
    // Sunucunun salt okunur beyanı yalnızca karar ona bağlıysa sorulur.
    let could_pass = !requires_user_approval(mode, tool, true);
    let read_only = could_pass && requires_user_approval(mode, tool, false) && {
        list_once(state, ns).await?;
        listed().get(&listed_key(state, ns)).is_some_and(|tools| tools.contains(tool))
    };
    if requires_user_approval(mode, tool, read_only) {
        return Err(format!("ONAY GEREKLİ: '{ns}.{tool}' aracı izin matrisi gereği HTTP ucundan çalıştırılamaz."));
    }
    Ok(())
}

/// Dış MCP aracını çalıştırır; `_` ile başlayan alanlar sunucuya iletilmez.
pub(super) async fn invoke(
    state: &AppState,
    ns: &str,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    let target = resolve_target(state, ns)?;
    let mut args = args.clone();
    if let Some(obj) = args.as_object_mut() {
        obj.retain(|k, _| !k.starts_with('_'));
    }
    let unity = ns.eq_ignore_ascii_case("unity");
    // C# yazan çağrılar Unity'ye gitmeden denetlenir.
    if unity && let Some(warning) = unity_bridge::check_unity_tool_args(tool, &args) {
        return Err(warning);
    }
    let result = mcp_client::call_tool(ns, &checked(target, ns).await?, tool, args).await.map_err(|e| {
        if unity { format!("{e} (Unity Editor açık ve MCP sunucusu çalışıyor olmalı)") } else { e.to_string() }
    })?;
    if result.get("isError").and_then(|v| v.as_bool()) == Some(true) {
        return Err(result_text(&result));
    }
    Ok(result)
}

/// Sunucunun araçlarını bu çalıştırmada ilk kullanımda bir kez listeler (bağlantıyı ısıtır, arama indeksini tazeler).
async fn list_once(state: &AppState, ns: &str) -> Result<(), String> {
    if !listed().contains_key(&listed_key(state, ns)) {
        fetch_tools(state, ns).await?;
    }
    Ok(())
}

/// Ajanın MCP çağrısı; hatada doğru çağrı biçimini ekler.
pub(super) async fn call(state: &Arc<AppState>, chat: Option<&str>, ns: &str, tool: &str, args: &Value) -> Result<Value, String> {
    if permission_mode(state, ns).is_none() {
        // Minus'un kendi ad alanları ve tanınmayan sunucular.
        return dispatch_universal_tool(state, ns, tool, args).await;
    }
    if !ns.eq_ignore_ascii_case("unity") {
        list_once(state, ns).await?;
    }
    let (result, home) = (invoke(state, ns, tool, args).await, FileHome::new(&state.paths.root, chat));
    let text = match result {
        // Modele görselin base64'ü değil, kaydedildiği yer verilir.
        Ok(v) if v.get("content").is_some_and(Value::is_array) => {
            let label = format!("{ns} görseli");
            tokio::task::spawn_blocking(move || Ok(json!({ "text": mcp_content_text(&home, &v, None, "mcp", &label) }))).await.unwrap_or_else(|e| Err(format!("MCP görev hatası: {e}")))
        }
        other => other,
    };
    text.map_err(|e| format!("{e}{}", tool_catalog::mcp_usage_hint(&state.paths.arac_index_db, ns, tool)))
}

/// MCP yanıtındaki metin parçalarını düz metin yapar; metin dışı içerik varsa JSON'a düşer.
pub(super) fn result_text(v: &Value) -> String {
    if let Some(parts) = v.get("content").and_then(|c| c.as_array())
        && !parts.is_empty()
        && parts.iter().all(|p| p.get("text").is_some_and(|t| t.is_string()))
    {
        return parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n");
    }
    if let (Some(t), Some(1)) = (v.get("text").and_then(|t| t.as_str()), v.as_object().map(|o| o.len())) {
        return t.to_string();
    }
    serde_json::to_string_pretty(v).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minus'un kendi `/mcp` ucu, dış bir HTTP MCP sunucusu olarak kaydedilir: iki taraf birbirini gerçekten anlar.
    #[tokio::test]
    async fn an_http_server_is_listed_called_and_judged_by_its_read_only_hints() {
        let (state, dir) = crate::server::tests::make_test_state("mcp_http");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let app = axum::Router::new().route("/mcp", axum::routing::post(crate::v4::ops_remote::api_mcp_server_endpoint)).with_state(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        fs::write(mcps_json_path(&state), json!([{ "name": "uzak", "url": url }]).to_string()).unwrap();

        let listing = list(&state, "uzak").await.unwrap();
        assert!(listing.contains("rag_search"), "{listing}");
        let mode = McpPermissionMode::AskBeforeChanges;
        assert_eq!(check_http_permission(&state, mode, "uzak", "rag_search").await, Ok(()));
        for tool in ["memory_add", "olmayan"] {
            assert!(check_http_permission(&state, mode, "uzak", tool).await.unwrap_err().contains("ONAY GEREKLİ"));
        }
        assert!(check_http_permission(&state, McpPermissionMode::AlwaysAsk, "uzak", "rag_search").await.is_err());

        let answer = call(&state, None, "uzak", "notes_list", &json!({ "_gizli": 1 })).await.unwrap();
        assert!(answer["text"].is_string(), "{answer}");
        let error = call(&state, None, "uzak", "olmayan", &json!({})).await.unwrap_err();
        assert!(error.contains("Bilinmeyen MCP aracı"), "{error}");
        assert_eq!(forget(&state, "uzak").await, 1);
        server.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_variable_is_named_instead_of_sent_empty() {
        let (state, dir) = crate::server::tests::make_test_state("mcp_env");
        let save = |env: Value| fs::write(mcps_json_path(&state), json!([{ "name": "s", "command": "${USERPROFILE}/x.exe", "env": env }]).to_string()).unwrap();
        save(json!({ "API_KEY": "${MINUS_TANIMSIZ_ANAHTAR}" }));
        let error = resolve_target(&state, "s").err().unwrap();
        assert!(error.contains("MINUS_TANIMSIZ_ANAHTAR"), "{error}");
        save(json!({ "API_KEY": "${MINUS_TANIMSIZ_ANAHTAR:-yedek}", "SAYI": 3 }));
        let Ok(McpTarget::Stdio { env, program, .. }) = resolve_target(&state, "s") else { panic!() };
        assert_eq!(env, [("API_KEY".to_string(), "yedek".to_string()), ("SAYI".to_string(), "3".to_string())]);
        assert!(!program.contains("${"), "{program}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn images_become_files_and_embedded_documents_become_text() {
        let (state, dir) = crate::server::tests::make_test_state("mcp_gorsel");
        let text = |v: Value| mcp_content_text(&FileHome::new(&state.paths.root, Some("s1")), &v, None, "mcp", "Görsel");
        let image = text(json!({ "content": [{ "type": "text", "text": "bak" }, { "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" }] }));
        let path = image.split_once("](").unwrap().1.trim_end_matches(')');
        assert!(image.starts_with("bak\n") && !image.contains("iVBOR"), "{image}");
        assert_eq!(fs::read(path).unwrap(), b"\x89PNG\r\n\x1a\n");
        let parts = json!({ "content": [{ "type": "resource", "resource": { "uri": "a://b", "text": "gömülü" } }, { "type": "resource_link", "name": "Ek", "uri": "a://c" }] });
        assert_eq!(text(parts), "gömülü\nEk: a://c");
        assert!(text(json!({ "content": [], "structuredContent": { "derece": 21 } })).contains("21"));
        let _ = fs::remove_dir_all(&dir);
    }
}
