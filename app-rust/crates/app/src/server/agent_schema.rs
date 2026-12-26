use super::*;
pub(super) fn save_direct_turn_to_session_db(
    session_db: &std::path::Path,
    sid: &str,
    agent_name: &str,
    model: &str,
    user_text: &str,
    tool_history: &[Value],
    assistant_text: &str,
    reasoning_text: &str,
    input_tokens: i64,
    output_tokens: i64,
) {
    let _ = with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        let title_snippet: String = user_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(64)
            .collect();
        let _ = tx.execute(
            "INSERT OR IGNORE INTO sessions (id, created_at, title, working_dir) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?2, '')",
            params![sid, title_snippet],
        );
        let mut next_pos: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM session_items WHERE session_id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0);

        if !title_snippet.is_empty() {
            let _ = tx.execute(
                "UPDATE sessions SET title = ?1 WHERE id = ?2 AND (title IS NULL OR TRIM(title) = '')",
                params![title_snippet, sid],
            );
        }

        let user_msg = json!({ "role": "user", "content": user_text });
        let _ = tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', '', ?3, '', '', '')",
            params![sid, next_pos, user_msg.to_string()],
        );
        next_pos += 1;

        for th in tool_history {
            let _ = tx.execute(
                "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, '', ?5, '')",
                params![sid, next_pos, agent_name, th.to_string(), model],
            );
            next_pos += 1;
        }

        let assistant_msg = if reasoning_text.is_empty() {
            json!({ "role": "assistant", "content": assistant_text })
        } else {
            json!({
                "role": "assistant",
                "content": assistant_text,
                "reasoning_content": reasoning_text
            })
        };
        let usage_json = json!({
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "context_length": input_tokens + output_tokens
        });
        let _ = tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, '', ?5, ?6)",
            params![
                sid,
                next_pos,
                agent_name,
                assistant_msg.to_string(),
                model,
                usage_json.to_string()
            ],
        );

        let _ = tx.execute(
            "UPDATE sessions SET input_tokens = COALESCE(input_tokens, 0) + ?1, output_tokens = COALESCE(output_tokens, 0) + ?2 WHERE id = ?3",
            params![input_tokens, output_tokens, sid],
        );
        tx.commit()
    });
}

pub(super) fn extract_message_content_text(v: &Value) -> String {
    if let Some(s) = v.get("content").and_then(|x| x.as_str()) {
        if !s.is_empty() {
            return s.to_string();
        }
    }
    let arr = v
        .get("content")
        .and_then(|x| x.as_array())
        .or_else(|| v.get("multi_content").and_then(|x| x.as_array()));
    if let Some(parts) = arr {
        let mut texts = Vec::new();
        for p in parts {
            if let Some(t) = p.get("text").and_then(|x| x.as_str()) {
                if !t.trim().is_empty() {
                    texts.push(t);
                }
            }
        }
        return texts.join("\n");
    }
    String::new()
}

pub(super) fn load_recent_session_messages(
    session_db: &std::path::Path,
    sid: &str,
    max_items: i64,
) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(conn) = open_sqlite_ro(session_db) else {
        return out;
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT message_json FROM session_items WHERE session_id = ?1 AND item_type = 'message' ORDER BY position DESC LIMIT ?2",
    ) else {
        return out;
    };
    let Ok(rows) = stmt.query_map(params![sid, max_items], |r| r.get::<_, Option<String>>(0)) else {
        return out;
    };
    for row in rows.flatten().flatten() {
        if let Ok(v) = serde_json::from_str::<Value>(&row) {
            let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
            let content = extract_message_content_text(&v);
            if (role == "user" || role == "assistant") && !content.is_empty() {
                out.push(json!({ "role": role, "content": content }));
            }
        }
    }
    out.reverse();
    out
}

pub(super) fn builtin_agent_tools_schema() -> Value {
    // KV-Cache-Safe Sabit Çekirdek Araç Şeması (14 çekirdek + 1 uzman_arac_cagir ağ geçidi):
    // Oturum boyunca %100 byte-identical kalır; uzman araçlar şema şişirmeden ağ geçidiyle çağrılır.
    json!([
        {
            "type": "function",
            "function": {
                "name": "powershell",
                "description": "Windows PowerShell 5.1 komutu çalıştırır. 60 saniyeyi aşan komutlar iptal edilmez, otomatik arka plan işine (job_id) dönüşür ve bitince sonucu kendiliğinden bildirir.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "PowerShell komutu" },
                        "cwd": { "type": "string", "description": "Çalışma klasörü" },
                        "timeout_secs": { "type": "integer", "description": "Otomatik arka plana geçiş süresi (sn, varsayılan 60)" }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "run_background_job",
                "description": "Uzun süren PowerShell komutunu (dev sunucu, derleme, indirme vb.) arka planda başlatır ve job_id döndürür. recall: true aktiftir; iş bitince sonuç kendiliğinden bildirilir, sürekli beklemene gerek yoktur.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "Arka planda çalışacak PowerShell komutu" },
                        "cwd": { "type": "string", "description": "Çalışma klasörü" }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "view_background_job",
                "description": "Arka plan işinin durumunu (running/done/failed/killed), çıkış kodunu ve canlı çıktısını okur.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "job_id": { "type": "string", "description": "İş ID (ör. job_1)" },
                        "wait_ms": { "type": "integer", "description": "Opsiyonel bekleme süresi (ms, en fazla 10000)" },
                        "tail_chars": { "type": "integer", "description": "Çıktının son kaç karakteri dönsün (varsayılan 8000)" }
                    },
                    "required": ["job_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_background_jobs",
                "description": "Çalışan ve tamamlanan tüm arka plan işlerini listeler.",
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "stop_background_job",
                "description": "Çalışan bir arka plan işini ve alt süreçlerini sonlandırır.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "job_id": { "type": "string", "description": "Durdurulacak iş ID (ör. job_1)" }
                    },
                    "required": ["job_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "dosya_oku",
                "description": "Dosya okur. Büyük dosyalarda start_line/end_line kullan.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "start_line": { "type": "integer" },
                        "end_line": { "type": "integer" }
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "dosya_duzenle",
                "description": "Mevcut dosyada tam eşleşmeli cerrahi düzenleme yapar (otomatik zstd geri alma yedeği).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "old_text": { "type": "string" },
                        "new_text": { "type": "string" },
                        "replace_all": { "type": "boolean" }
                    },
                    "required": ["path", "old_text", "new_text"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "dosya_yaz",
                "description": "Yeni dosya oluşturur veya dosyayı baştan yazar.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "dosya_ara",
                "description": "Çalışma alanında saf-Rust hızlı metin araması yapar.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "path": { "type": "string" },
                        "ext": { "type": "string" },
                        "max_results": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "dizin_listele",
                "description": "Klasör içeriğini listeler.",
                "parameters": {
                    "type": "object",
                    "properties": { "path": { "type": "string" } },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "web_search",
                "description": "DuckDuckGo ile güncel web araması yapar.",
                "parameters": {
                    "type": "object",
                    "properties": { "query": { "type": "string" } },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "web_fetch_content",
                "description": "HTTP/HTTPS web sayfasının temiz metin içeriğini okur.",
                "parameters": {
                    "type": "object",
                    "properties": { "url": { "type": "string" } },
                    "required": ["url"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "tarayici_kontrol",
                "description": "Sağdaki 60 FPS canlı gömülü tarayıcıyı doğrudan kontrol eder. Araçlar: browser_navigate(url), browser_snapshot() [numaralı ref listesi], browser_click(ref|selector|text|x,y), browser_type(ref|selector?,text,submit?), browser_select(ref|selector,value|label), browser_wait_for(text|selector,timeout_ms?), browser_console(), browser_network(), browser_screenshot(badges?), browser_scroll(deltaY), browser_back(), browser_forward(), browser_reload(), browser_press_key(key), browser_eval(code), browser_new_tab(url?), browser_tabs(), browser_switch_tab(id), browser_close_tab(id), browser_home(), parallel_fetch(urls).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "tool": { "type": "string" },
                        "args": { "type": "object" }
                    },
                    "required": ["tool"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "masaustu_kontrol",
                "description": "Windows masaüstü uygulamalarını ve UI öğelerini saf-Rust Terminator MCP (UI Automation) ile yüksek hızda kontrol eder. Önce get_applications_and_windows_list veya get_window_tree ile öğeleri oku; sonra click_element, type_into_element, set_value, invoke_element, activate_element, select_option, scroll_element, press_key, press_key_global, open_application, highlight_element, stop_highlighting, execute_sequence veya gerekirse capture_screenshot kullan.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "tool": { "type": "string", "description": "Terminator MCP araç adı (ör. get_applications_and_windows_list, get_window_tree, click_element, type_into_element)" },
                        "args": { "type": "object", "description": "Araç parametreleri" }
                    },
                    "required": ["tool"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "rag_search",
                "description": "Hibrit vektör + FTS5 RAG deposunda arama yapar.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "limit": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "hafiza_ara",
                "description": "Kalıcı hafızada kayıt arar.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "sorgu": { "type": "string" },
                        "kategori": { "type": "string" }
                    },
                    "required": ["sorgu"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "hafiza_ekle",
                "description": "Kalıcı hafızaya tekilleştirmeli bilgi ekler.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "icerik": { "type": "string" },
                        "kategori": { "type": "string" }
                    },
                    "required": ["icerik"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "arac_bul",
                "description": "Araç indeksinde uzman araç ve şema arar.",
                "parameters": {
                    "type": "object",
                    "properties": { "sorgu": { "type": "string" } },
                    "required": ["sorgu"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "beceri_oku",
                "description": "3-kademeli beceri (SKILL.md veya references/scripts alt dosyası) okur.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "ad": { "type": "string" },
                        "dosya": { "type": "string" }
                    },
                    "required": ["ad"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "todo_yonet",
                "description": "Ekrandaki canlı görev listesini (Todo) yönetir. Çok adımlı işlerde önce toplu_olustur veya ekle ile adımları oluştur, her adım ilerledikçe guncelle(id, durum: 'bekliyor'|'devam'|'bitti') ile işaretle.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "islem": { "type": "string", "enum": ["listele", "ekle", "toplu_olustur", "guncelle", "sil", "temizle"] },
                        "id": { "type": "string", "description": "Görev ID (ör. todo_1)" },
                        "aciklama": { "type": "string", "description": "Yeni görev açıklaması" },
                        "durum": { "type": "string", "enum": ["bekliyor", "devam", "bitti"] },
                        "gorevler": { "type": "array", "items": { "type": "string" }, "description": "toplu_olustur için görev açıklamaları listesi" },
                        "degistir": { "type": "boolean", "description": "toplu_olustur'da mevcut listeyi sıfırla" }
                    },
                    "required": ["islem"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "uzman_arac_cagir",
                "description": "Uzman araçları şema şişirmeden çalıştırır: proje_analiz, ast_ara, beceri_olustur, sculta_cagir, unity_araclar, unity_cagir, mcp_listele, mcp_cagir, hafiza_guncelle, hafiza_graf_ekle, hafiza_graf_ara, hafiza_durum, not_listele, not_oku, not_yaz, list_sessions, read_session, directory_tree, rag_ingest, spawn_subagent, tarayici_ac, arac_yukle, beceri_ara.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "arac": { "type": "string", "description": "Çağrılacak uzman araç adı" },
                        "args": { "type": "object", "description": "Araç argümanları" }
                    },
                    "required": ["arac"]
                }
            }
        }
    ])
}
pub(super) fn suggest_matching_skill(skills_dir: &Path, user_text: &str) -> Option<String> {
    let low = user_text.to_lowercase().replace('\u{0307}', "");
    if low.starts_with('/') || low.chars().count() < 15 {
        return None;
    }
    const STOP: &[&str] = &[
        "bir", "ve", "bu", "için", "ile", "olan", "var", "nasıl", "nedir", "daha", "çok",
        "gibi", "ama", "the", "and", "for", "with", "that", "this", "use", "skill",
    ];
    let q_tokens: Vec<String> = low
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(w))
        .map(ToString::to_string)
        .collect();
    if q_tokens.len() < 2 {
        return None;
    }
    let catalog = build_skill_catalog(skills_dir, 4000);
    let mut best: Option<(usize, String)> = None;
    for line in catalog.lines().skip(1) {
        let Some(rest) = line.strip_prefix("- ") else { continue };
        let Some((name, desc)) = rest.split_once(':') else { continue };
        let hay = format!("{} {}", name.trim(), desc.trim())
            .to_lowercase()
            .replace('\u{0307}', "");
        let mut hits = 0usize;
        for t in &q_tokens {
            if hay.contains(t) {
                hits += 1;
            }
        }
        if hits >= 2 && best.as_ref().map(|b| hits > b.0).unwrap_or(true) {
            best = Some((hits, name.trim().to_string()));
        }
    }
    best.map(|(_, n)| n)
}

pub(super) fn truncate_utf8_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}\n...[kırpıldı]")
    } else {
        out
    }
}

pub(super) fn strip_html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len().min(32768));
    let mut in_tag = false;
    let mut skip_end: Option<&str> = None;
    let mut i = 0usize;
    let len = html.len();
    while i < len {
        if !html.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if let Some(end_tag) = skip_end {
            if lower[i..].starts_with(end_tag) {
                i += end_tag.len();
                skip_end = None;
                continue;
            }
            let ch = html[i..].chars().next().unwrap_or(' ');
            i += ch.len_utf8();
            continue;
        }
        if lower[i..].starts_with("<script") {
            skip_end = Some("</script>");
            i += 7;
            continue;
        }
        if lower[i..].starts_with("<style") {
            skip_end = Some("</style>");
            i += 6;
            continue;
        }
        let ch = html[i..].chars().next().unwrap_or(' ');
        if ch == '<' {
            in_tag = true;
            out.push(' ');
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

