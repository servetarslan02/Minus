use super::*;

pub(super) async fn api_tools_health(State(state): State<Arc<AppState>>) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let items = tokio::task::spawn_blocking(move || {
        minus_tools::health::ToolHealthStore::for_data_dir(&data_dir).list_all()
    })
    .await
    .unwrap_or_default();
    let count = items.len();
    Json(json!({
        "ok": true,
        "count": count,
        "items": items
    }))
}

pub(super) async fn api_tools_call(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let raw_name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    if raw_name.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "name gerekli" }))).into_response();
    }
    let explicit_ns = body
        .get("ns")
        .or_else(|| body.get("namespace"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let (resolved_ns, tool_name): (String, String) = if let Some((left, right)) = raw_name.split_once('.') {
        (left.trim().to_string(), right.trim().to_string())
    } else if !explicit_ns.is_empty() {
        (explicit_ns.to_string(), raw_name.to_string())
    } else {
        let db = state.paths.arac_index_db.clone();
        let rn = raw_name.to_string();
        let found_ns = tokio::task::spawn_blocking(move || lookup_tool_ns(&db, &rn))
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| "core".to_string());
        (found_ns, raw_name.to_string())
    };

    let args = body.get("args").cloned().unwrap_or(json!({}));
    let res = dispatch_universal_tool(&state, &resolved_ns, &tool_name, &args).await;
    let mut log = json!({ "arac": tool_name, "ns": resolved_ns, "onbellek": false, "hata": res.is_err() });
    if let Err(e) = &res {
        log["mesaj"] = json!(e);
    }
    let _ = audit_and_maintenance::append_audit_log(&state.paths.logs_dir, &utc_year_month_str(now_ms()), &log);
    match res {
        Ok(v) => Json(json!({ "ok": true, "ns": resolved_ns, "name": tool_name, "result": v })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "ns": resolved_ns, "name": tool_name, "error": e }))).into_response(),
    }
}

pub(super) async fn api_tools_cache_stats(State(state): State<Arc<AppState>>) -> Json<Value> {
    let db = tool_cache_db_path(&state);
    let out = tokio::task::spawn_blocking(move || tool_cache::stats(&db))
        .await
        .unwrap_or_else(|_| json!({ "entries": 0, "hits": 0, "misses": 0, "hit_rate_pct": 0.0, "by_tool": [] }));
    Json(out)
}

pub(super) async fn api_tools_cache_clear(State(state): State<Arc<AppState>>) -> Json<Value> {
    let db = tool_cache_db_path(&state);
    let res = tokio::task::spawn_blocking(move || tool_cache::clear_all(&db))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(removed) => Json(json!({ "ok": true, "removed": removed })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

/// Yalnızca ağ maliyeti olan çağrılar, birebir aynı argümanla önbellekten döner: `(ns, anahtar, ttl_sn)`.
/// Yerel okuma, beceri ve kabuk çağrıları milisaniyelik olduğundan her zaman taze çalışır.
pub(super) fn agent_tool_cache_spec(name: &str, args: &Value) -> Option<(&'static str, String, f64)> {
    let (ns, ttl) = match name {
        "web_search" | "web_fetch_content" => ("agent_web", 300.0),
        _ => return None,
    };
    Some((ns, format!("agent.{name}::{args}"), ttl))
}

fn check_mcp_ip(ip: std::net::IpAddr, label: &str) -> Result<(), String> {
    let check_v4 = |v4: std::net::Ipv4Addr| -> Result<(), String> {
        let oct = v4.octets();
        let is_cgnat = oct[0] == 100 && (oct[1] & 0xc0) == 64;
        if v4.is_link_local() || v4.is_unspecified() || v4.is_broadcast() || v4.is_multicast() || is_cgnat {
            return Err(format!("HTTP MCP ({label}) link-local / metadata / CGNAT IP adresine erişim engellendi."));
        }
        Ok(())
    };
    match ip {
        std::net::IpAddr::V4(v4) => check_v4(v4),
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                check_v4(v4)
            } else {
                let seg0 = v6.segments()[0];
                let is_link_local = (seg0 & 0xffc0) == 0xfe80;
                if is_link_local || v6.is_unspecified() || v6.is_multicast() {
                    return Err(format!("HTTP MCP ({label}) geçersiz/link-local IPv6 adresine erişim engellendi."));
                }
                Ok(())
            }
        }
    }
}

pub(super) fn validate_and_resolve_mcp_url(url: &str, label: &str) -> Result<(String, Vec<std::net::SocketAddr>), String> {
    let parsed = reqwest::Url::parse(url.trim())
        .map_err(|_| format!("HTTP MCP ({label}) geçersiz URL biçimi."))?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!("HTTP MCP ({label}) geçersiz URL şeması."));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!("HTTP MCP ({label}) URL içinde kimlik bilgisi (@) kullanılamaz."));
    }
    let Some(host_raw) = parsed.host_str() else {
        return Err(format!("HTTP MCP ({label}) URL geçerli host içermeli."));
    };
    let host_trimmed = host_raw.trim_matches(|c| c == '[' || c == ']');
    let port = parsed
        .port_or_known_default()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    match host_trimmed.parse::<std::net::IpAddr>() {
        Ok(ip) => {
            check_mcp_ip(ip, label)?;
            Ok((host_trimmed.to_string(), vec![std::net::SocketAddr::new(ip, port)]))
        }
        Err(_) => {
            let dl = host_trimmed.to_ascii_lowercase();
            if dl == "metadata.google.internal" || dl.ends_with(".internal") || dl.ends_with(".local") {
                return Err(format!("HTTP MCP ({label}) bulut metadata/yerel alan adına erişim engellendi."));
            }
            let host_owned = host_trimmed.to_string();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let res = std::net::ToSocketAddrs::to_socket_addrs(&(host_owned.as_str(), port))
                    .map(|iter| iter.collect::<Vec<_>>())
                    .map_err(|e| format!("DNS çözümlenemedi: {e}"));
                let _ = tx.send(res);
            });
            let addrs = match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(Ok(a)) if !a.is_empty() => a,
                Ok(Ok(_)) => return Err(format!("HTTP MCP ({label}) DNS boş adres döndürdü.")),
                Ok(Err(e)) => return Err(format!("HTTP MCP ({label}) {e}")),
                Err(_) => return Err(format!("HTTP MCP ({label}) DNS çözümlemesi zaman aşımına uğradı.")),
            };
            for sa in &addrs {
                check_mcp_ip(sa.ip(), label)?;
            }
            Ok((host_trimmed.to_string(), addrs))
        }
    }
}

pub(super) async fn api_mcp_call(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let ns = body
        .get("ns")
        .or_else(|| body.get("server"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let tool = body.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if ns.is_empty() || tool.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "ns (veya server) ve tool gerekli" })),
        )
            .into_response();
    }
    // Güvenlik (P0-1): Yalnızca mcps.json veya mcp_servers.db içinde kayıtlı ve etkin sunucular çağrılabilir;
    // istemciden gelen keyfi 'command' asla doğrudan çalıştırılmaz.
    let st_mcps = state.clone();
    let configured = tokio::task::spawn_blocking(move || load_mcps(&st_mcps))
        .await
        .unwrap_or_default();
    let Some(mcp_cfg) = configured
        .iter()
        .find(|m| m.get("name").and_then(|v| v.as_str()).is_some_and(|s| s.eq_ignore_ascii_case(&ns)))
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": format!("'{ns}' adlı kayıtlı MCP sunucusu bulunamadı.") })),
        )
            .into_response();
    };
    if !mcp_is_enabled(mcp_cfg) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": format!("'{ns}' MCP sunucusu devre dışı (enable: false).") })),
        )
            .into_response();
    }
    let reg_cmd = mcp_cfg.get("command").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if let Some(req_cmd) = body.get("command").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty())
        && req_cmd != reg_cmd
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": format!("'{ns}' için belirtilen command kayıtlı profille eşleşmiyor.") })),
        )
            .into_response();
    }
    let Some(mode) = mcp_call::permission_mode(&state, &ns) else {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": format!("'{ns}' bu uçtan çağrılamaz.") }))).into_response();
    };
    // Güvenlik: onay ve read_only bayrakları ASLA HTTP gövdesinden okunmaz; izin matrisi fail-closed uygulanır.
    if let Err(error) = mcp_call::check_http_permission(&state, mode, &ns, &tool).await {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "ok": false,
                "approval_required": true,
                "tool": tool,
                "ns": ns,
                "error": error
            })),
        )
            .into_response();
    }
    let tool_args = body.get("tool_args").or_else(|| body.get("arguments")).cloned().unwrap_or(json!({}));
    let res = mcp_call::invoke(&state, &ns, &tool, &tool_args).await;
    let mut log = json!({ "arac": tool, "ns": ns, "onbellek": false, "hata": res.is_err() });
    if let Err(e) = &res {
        log["mesaj"] = json!(e);
    }
    let _ = audit_and_maintenance::append_audit_log(&state.paths.logs_dir, &utc_year_month_str(now_ms()), &log);
    match res {
        Ok(v) => Json(json!({ "ok": true, "tool": tool, "result": v })).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "ok": false, "error": format!("MCP ({ns}.{tool}) hatası: {e}") }))).into_response(),
    }
}

pub(super) async fn api_maintenance_rotate_logs(State(state): State<Arc<AppState>>) -> Json<Value> {
    let logs_dir = state.paths.logs_dir.clone();
    let rotated = tokio::task::spawn_blocking(move || {
        audit_and_maintenance::rotate_large_logs(
            &logs_dir,
            audit_and_maintenance::LOG_ROTATE_MAX_BYTES,
        )
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "rotated": rotated }))
}

fn utc_year_month_str(ms: i64) -> String {
    let days = ms.max(0) / 1000 / 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{build_api_router, tests::make_test_state};

    #[tokio::test]
    async fn backups_are_listed_restored_and_wait_for_a_running_answer() {
        let (state, dir) = make_test_state("yedek_http");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api", listener.local_addr().unwrap());
        let server = tokio::spawn(axum::serve(listener, build_api_router(state.clone())).into_future());
        let client = Client::new();
        let post = async |path: &str, body: Value| -> (u16, Value) {
            let res = client.post(format!("{base}/{path}")).json(&body).send().await.unwrap();
            (res.status().as_u16(), res.json().await.unwrap())
        };
        with_db_write(&state.paths.session_db, |c| c.execute("INSERT INTO sessions (id, title, created_at) VALUES ('s1', 'Şişli', '2026-01-01T00:00:00Z')", [])).unwrap();
        with_db_write(&state.paths.session_db, |c| c.execute("INSERT INTO session_items (session_id, position, item_type, message_json) VALUES ('s1', 0, 'message', '{}')", [])).unwrap();
        for sid in ["s1", "s2"] {
            minus_memory::record_memory_episode(&state.paths.memory_db, sid, "Başlık", "Özet").unwrap();
        }
        let episodes = || -> Vec<String> {
            let conn = open_sqlite_ro(&state.paths.memory_db).unwrap();
            conn.prepare("SELECT session_id FROM episodes").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };

        let (_, made) = post("maintenance/backup-all", json!({})).await;
        assert_eq!(made["ok"], true, "{made}");
        let deleted: Value = client.delete(format!("{base}/sessions/s1")).send().await.unwrap().json().await.unwrap();
        assert_eq!(deleted["ok"], true);
        assert_eq!(episodes(), ["s2"], "silinen sohbetin özeti hafızada kalmamalı");

        let job = Arc::new(StreamJob {
            inner: Mutex::new(StreamJobInner { events: Vec::new(), done: false, cancelled: false, local: false, start_ts: now_ms(), user_text: String::new() }),
            notify: Notify::new(),
        });
        state.active_streams.lock().unwrap().insert("s2".into(), job);
        assert_eq!(post("maintenance/restore", json!({})).await.0, 409);
        state.active_streams.lock().unwrap().clear();

        let list: Value = client.get(format!("{base}/maintenance/backups")).send().await.unwrap().json().await.unwrap();
        let (_, seen) = post("maintenance/restore/preview", json!({ "backup": list["backups"][0]["name"] })).await;
        assert_eq!(seen["parts"][0]["returned"], json!({ "count": 1, "names": ["Şişli"] }), "{seen}");
        assert_eq!(post("maintenance/restore", json!({ "parts": "chats" })).await.0, 400);
        assert_eq!(episodes(), ["s2"]);
        let (_, back) = post("maintenance/restore", json!({ "backup": list["backups"][0]["name"] })).await;
        assert_eq!(back["ok"], true, "{back}");
        let sessions: Value = client.get(format!("{base}/sessions")).send().await.unwrap().json().await.unwrap();
        assert!(sessions.to_string().contains("Şişli"), "{sessions}");
        assert_eq!(episodes(), ["s1", "s2"]);

        // Bir adımın hatası gizlenmez, ötekiler yine çalışır.
        fs::write(&state.paths.memory_db, b"cop".repeat(4000)).unwrap();
        fs::create_dir_all(&state.paths.logs_dir).unwrap();
        fs::write(state.paths.logs_dir.join("eski.log"), vec![b'x'; 11 << 20]).unwrap();
        let (_, cleaned) = post("maintenance/auto-clean", json!({})).await;
        assert_eq!((&cleaned["ok"], &cleaned["logs_archived"]), (&json!(false), &json!(1)), "{cleaned}");
        assert!(cleaned["error"].as_str().unwrap().contains("hafıza"), "{cleaned}");
        server.abort();
        let _ = fs::remove_dir_all(&dir);
    }


    #[test]
    fn utc_year_month_is_deterministic() {
        let dec_2025_ms = 20_452i64 * 86_400 * 1000;
        assert_eq!(utc_year_month_str(dec_2025_ms), "2025-12");
        assert_eq!(utc_year_month_str(0), "1970-01");
    }
}

