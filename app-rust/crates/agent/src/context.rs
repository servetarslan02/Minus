//! Bağlam mühendisliği (`context.rs`):
//! - `AGENTS.md` / `CLAUDE.md` talimat keşfi ve enjeksiyonu
//! - Prefix-Stable Prompt Caching (`prefix_boundary`: sabit önek vs dinamik sonek ayrımı)
//! - İki kademeli compaction (Kademe 1: Micro-Compaction / eski araç çıktısı budama, Kademe 2: Structured LLM Compaction)
//! - Paralel salt-okunur araç sınıflandırması (`is_read_only_tool`)
//! - `chat_generation_runs.db` checkpoint/resume + Prompt Queue deposu

use crate::{estimate_tokens, trim_head_tail};
use minus_core::now_ms;
use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Global (`data/AGENTS.md`) ve çalışma klasöründeki (`AGENTS.md`, `CLAUDE.md`)
/// talimat dosyalarını deterministik sırada okur.
pub fn load_instruction_files(data_dir: &Path, working_dir: Option<&Path>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let global_agents = data_dir.join("AGENTS.md");
    let global_canon = fs::canonicalize(&global_agents).unwrap_or_else(|_| global_agents.clone());
    if let Ok(raw) = fs::read_to_string(&global_agents) {
        let t = raw.trim();
        if !t.is_empty() {
            parts.push(format!("[GLOBAL AGENTS.md]\n{}", trim_head_tail(t, 4000)));
        }
    }
    if let Some(wd) = working_dir {
        for fname in ["AGENTS.md", "CLAUDE.md"] {
            let p = wd.join(fname);
            let p_canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if p_canon == global_canon {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&p) {
                let t = raw.trim();
                if !t.is_empty() {
                    parts.push(format!("[PROJE {fname}]\n{}", trim_head_tail(t, 4000)));
                }
            }
        }
    }
    parts.join("\n\n")
}

/// Sabit önek (`system`) ile tur bazlı dinamik bağlamı (`prompt_ctx`, RAG, tarih) ayırır.
/// Böylece ardışık turlarda `system` mesajı byte-identical kalır ve KV/Prompt Cache isabeti ≥%85 olur.
pub struct PrefixStablePrompt {
    pub system_prefix: String,
    pub dynamic_turn_context: String,
}

impl PrefixStablePrompt {
    pub fn build(
        rules_md: &str,
        agents_md: &str,
        session_start_memory: &str,
        tool_instructions: &str,
        dynamic_prompt_memory: &str,
        rag_snippets: &str,
    ) -> Self {
        let mut sys_parts = Vec::new();
        for block in [rules_md, agents_md, session_start_memory, tool_instructions] {
            let b = block.trim();
            if !b.is_empty() {
                sys_parts.push(b.to_string());
            }
        }
        let mut dyn_parts = Vec::new();
        for block in [dynamic_prompt_memory, rag_snippets] {
            let b = block.trim();
            if !b.is_empty() {
                dyn_parts.push(b.to_string());
            }
        }
        Self {
            system_prefix: sys_parts.join("\n\n"),
            dynamic_turn_context: dyn_parts.join("\n\n"),
        }
    }

    /// Dinamik bağlamı `prefix_boundary` sonrasına (son kullanıcı mesajının sonuna) güvenli şekilde ekler.
    /// Kullanıcının asıl isteği daima en başta kalır; otomatik çekilen hafıza/RAG bloğu açıkça ayrılmış
    /// `<sistem_arka_plan_baglami>` etiketi içinde sonda verilir ki model bunu kullanıcının yapıştırdığı
    /// yeni bir konu sanmasın ve zamirleri (`bu`, `onu`, `bunu`) aktif sohbet geçmişine bağlasın.
    pub fn wrap_user_message(&self, user_text: &str) -> String {
        if self.dynamic_turn_context.is_empty() {
            user_text.to_string()
        } else {
            format!(
                "{user_text}\n\n<sistem_arka_plan_baglami>\n[SİSTEM NOTU: Aşağıdaki kayıtlar sistem tarafından otomatik çekilmiş isteğe bağlı arka plan bilgisidir; kullanıcı tarafından yapıştırılmamıştır. Aktif sohbetteki mevcut konu ve son mesajlarla doğrudan ilgili değilse TAMAMEN YOK SAY. Kullanıcının \"bu\", \"onu\", \"bunu\", \"şunu\" gibi ifadeleri daima bu sohbetteki önceki mesajlara atıfta bulunur, aşağıdaki kayıtlara değil.]\n{}\n</sistem_arka_plan_baglami>",
                self.dynamic_turn_context
            )
        }
    }
}

/// Read-only, side-effect-free tools that can safely run in parallel via `tokio::JoinSet`.
pub fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name,
        // Canonical English tool names
        "read_file"
            | "search_files"
            | "list_directory"
            | "directory_tree"
            | "web_search"
            | "web_fetch_content"
            | "find_tool"
            | "list_tools"
            | "load_tool"
            | "search_skills"
            | "read_skill"
            | "memory_search"
            | "memory_context"
            | "memory_status"
            | "memory_graph_query"
            | "note_read"
            | "notes_list"
            | "list_todos"
            | "unity_tools"
            | "list_mcp"
            | "analyze_project"
            | "ast_search"
            | "list_sessions"
            | "read_session"
            | "rag_search"
            | "doc_query"
            | "view_image"
            | "search_images"
            | "git_status"
            | "git_diff"
            | "git_log"
            // Legacy Turkish aliases (dual-alias compatibility)
            | "dosya_oku"
            | "dosya_ara"
            | "dizin_listele"
            | "arac_bul"
            | "arac_listele"
            | "arac_yukle"
            | "beceri_ara"
            | "beceri_oku"
            | "hafiza_ara"
            | "hafiza_baglam"
            | "hafiza_durum"
            | "hafiza_graf_ara"
            | "not_oku"
            | "not_listele"
            | "todo_listele"
            | "unity_araclar"
            | "mcp_listele"
            | "proje_analiz"
            | "ast_ara"
    )
}

/// Anthropic tarzı Tool Result Clearing & Thinking Clearing (Kademe 0.5):
/// Eski (son `keep_recent` mesajdan önceki) büyük araç çıktılarını tek satırlık mezar taşına indirger,
/// varsa `[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: ...]` referansını korur ve eski `assistant` mesajlarındaki
/// `reasoning_content` alanını temizler.
pub fn clear_old_tool_results(
    messages: &mut [Value],
    keep_recent: usize,
    min_chars: usize,
) -> usize {
    let cutoff = messages.len().saturating_sub(keep_recent);
    let mut cleared = 0usize;
    for msg in messages.iter_mut().take(cutoff) {
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
        if role == "assistant" {
            if let Some(obj) = msg.as_object_mut() {
                if obj.remove("reasoning_content").is_some() {
                    cleared += 1;
                }
            }
            continue;
        }
        if role != "tool" {
            continue;
        }
        let Some(content) = msg.get("content").and_then(|v| v.as_str()) else {
            continue;
        };
        if content.starts_with("[Temizlendi:") {
            continue;
        }
        let char_count = content.chars().count();
        if char_count <= min_chars {
            continue;
        }
        let tool_name = msg
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("arac");
        let offloaded_line = content
            .lines()
            .rev()
            .find(|l| l.contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:"));
        let tombstone = match offloaded_line {
            Some(line) => format!(
                "[Temizlendi: {tool_name} çıktısı ({char_count} krk) — özet bağlamda korundu; gerekirse yeniden çağır]\n{line}"
            ),
            None => format!(
                "[Temizlendi: {tool_name} çıktısı ({char_count} krk) — özet bağlamda korundu; gerekirse yeniden çağır]"
            ),
        };
        msg["content"] = json!(tombstone);
        cleared += 1;
    }
    cleared
}

/// Kademe 1 Micro-Compaction: LLM çağrısı yapmadan, eski (son `keep_recent` mesajdan önceki)
/// büyük `tool` sonuçlarını baş+son korumalı kırpar. Önek (system) bozulmaz.
pub fn micro_compact_tool_results(
    messages: &mut [Value],
    keep_recent: usize,
    max_old_tool_chars: usize,
) -> usize {
    let cutoff = messages.len().saturating_sub(keep_recent);
    let mut compacted = 0usize;
    for msg in messages.iter_mut().take(cutoff) {
        if msg.get("role").and_then(|v| v.as_str()) != Some("tool") {
            continue;
        }
        let Some(content) = msg.get("content").and_then(|v| v.as_str()) else {
            continue;
        };
        if content.chars().count() > max_old_tool_chars {
            let trimmed = trim_head_tail(content, max_old_tool_chars);
            msg["content"] = json!(trimmed);
            compacted += 1;
        }
    }
    compacted
}

fn sanitize_output_slug(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
            if out.len() >= 40 {
                break;
            }
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "tool".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Büyük araç/shell çıktılarını `%TEMP%\minus\tool-outputs\` altına kaydedip
/// LLM bağlamına yalnızca kısa baş+son önizleme + dosya yolu referansı döndürür.
pub fn offload_large_tool_output(
    tool_name: &str,
    call_id: &str,
    raw_output: &str,
    threshold_chars: usize,
    preview_chars: usize,
) -> (String, Option<PathBuf>) {
    let total_chars = raw_output.chars().count();
    if total_chars <= threshold_chars {
        return (raw_output.to_string(), None);
    }
    let safe_tool = sanitize_output_slug(tool_name);
    let safe_id = sanitize_output_slug(call_id);
    let out_dir = minus_core::jarvis_temp_dir().join("tool-outputs");
    if fs::create_dir_all(&out_dir).is_err() {
        return (trim_head_tail(raw_output, preview_chars), None);
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file_path = out_dir.join(format!("{safe_tool}_{safe_id}_{}_{seq}.txt", now_ms()));
    if fs::write(&file_path, raw_output).is_err() {
        return (trim_head_tail(raw_output, preview_chars), None);
    }
    prune_old_tool_outputs(&out_dir, 100, 7 * 86_400);
    let total_lines = raw_output.lines().count();
    let preview = trim_head_tail(raw_output, preview_chars);
    let compact = format!(
        "{preview}\n\n[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: {} ({total_chars} karakter, {total_lines} satır). Detay gerekirse dosya_oku ile okuyabilirsin.]",
        file_path.display()
    );
    (compact, Some(file_path))
}

fn prune_old_tool_outputs(out_dir: &std::path::Path, max_files: usize, max_age_secs: u64) {
    let Ok(entries) = fs::read_dir(out_dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if let Ok(age) = now.duration_since(mtime) {
            if age.as_secs() > max_age_secs {
                let _ = fs::remove_file(&p);
                continue;
            }
        }
        files.push((p, mtime));
    }
    if files.len() > max_files {
        files.sort_by(|a, b| b.1.cmp(&a.1));
        for (old_path, _) in files.into_iter().skip(max_files) {
            let _ = fs::remove_file(old_path);
        }
    }
}

/// Mesaj dizisinin tahmini toplam token sayısı (string + multimodal array + reasoning + tool_calls + şablon çerçevesi).
pub fn estimate_messages_tokens(messages: &[Value]) -> u64 {
    messages
        .iter()
        .map(|m| {
            // Her mesajın chat şablonu başlık/kapanış maliyeti (~4 token)
            let mut t: usize = 4;
            t += match m.get("content") {
                Some(Value::String(s)) => estimate_tokens(s),
                Some(Value::Array(arr)) => arr
                    .iter()
                    .map(|part| {
                        if let Some(txt) = part.get("text").and_then(|v| v.as_str()) {
                            estimate_tokens(txt)
                        } else if part.get("image_url").is_some()
                            || part.get("type").and_then(|v| v.as_str()) == Some("image")
                        {
                            256
                        } else {
                            0
                        }
                    })
                    .sum(),
                _ => 0,
            };
            if let Some(rc) = m.get("reasoning_content").and_then(|v| v.as_str()) {
                t += estimate_tokens(rc);
            }
            if let Some(tcs) = m.get("tool_calls") {
                t += estimate_tokens(&tcs.to_string());
            }
            t
        })
        .sum::<usize>() as u64
}

/// Bağlam doluluk yüzdesine göre araç çıktısı offload eşiğini ve önizleme tavanını dinamik belirler.
/// Dönen değer: `(threshold_chars, preview_chars)`.
pub fn dynamic_offload_limits(ctx_usage_pct: u64) -> (usize, usize) {
    if ctx_usage_pct >= 80 {
        (1200, 600)
    } else if ctx_usage_pct >= 60 {
        (2400, 1200)
    } else {
        (4500, 2200)
    }
}

/// Kademe 3 — Acil Taşma Bariyeri (Hard Context Clamp):
/// Sistem öneki (`messages[0]`) ve son mesajı koruyarak bağlamı `target_tokens` altına çeker.
/// Az mesajda dev içerik (`messages.len() <= 8`) veya Kademe 2 sonrası hâlâ taşan durumlarda çalışır.
pub fn hard_clamp_context(messages: &mut Vec<Value>, target_tokens: u64) -> usize {
    if target_tokens == 0 || messages.len() <= 1 || estimate_messages_tokens(messages) <= target_tokens {
        return 0;
    }
    let mut changes = 0usize;

    // 1) Önce son 2 mesaj hariç tüm eski araç çıktılarını ve düşünme bloklarını temizle.
    changes += clear_old_tool_results(messages, 2, 400);
    if estimate_messages_tokens(messages) <= target_tokens {
        return changes;
    }

    // 1.5) Son 2 mesajın dışındaki kalan araç çıktılarını da baş+son korumalı micro-compact et.
    changes += micro_compact_tool_results(messages, 2, 600);
    if estimate_messages_tokens(messages) <= target_tokens {
        return changes;
    }

    // 2) Sistem mesajı (index 0) hariç aşırı büyük metin ve multimodal array içeriklerini kırp.
    let last_idx = messages.len().saturating_sub(1);
    for idx in 1..messages.len() {
        let limit_chars = if idx == last_idx { 3200 } else { 1400 };
        let trimmed_opt = messages[idx]
            .get("content")
            .and_then(|v| v.as_str())
            .filter(|c| c.chars().count() > limit_chars)
            .map(|content| {
                let offloaded_line = content
                    .lines()
                    .rev()
                    .find(|l| l.contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:"))
                    .map(|s| s.to_string());
                let mut trimmed = trim_head_tail(content, limit_chars);
                if let Some(line) = offloaded_line {
                    if !trimmed.contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:") {
                        trimmed.push('\n');
                        trimmed.push_str(&line);
                    }
                }
                trimmed
            });
        if let Some(trimmed) = trimmed_opt {
            messages[idx]["content"] = json!(trimmed);
            changes += 1;
        } else if let Some(arr) = messages[idx].get_mut("content").and_then(|v| v.as_array_mut()) {
            for part in arr.iter_mut() {
                if let Some(txt) = part.get("text").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                    if txt.chars().count() > limit_chars {
                        part["text"] = json!(trim_head_tail(&txt, limit_chars));
                        changes += 1;
                    }
                }
            }
        }
        if estimate_messages_tokens(messages) <= target_tokens {
            return changes;
        }
    }

    // 3) Hâlâ tavanın üzerindeyse sistem (0) + son 2 mesajı koruyarak en eski ara mesajları düşür.
    // OpenAI/Strata şablonları yetim `tool` mesajını HTTP 400 ile reddettiği için
    // bir `assistant(tool_calls)` mesajı düştüğünde peşindeki `tool` yanıtlarını da birlikte düşür.
    // Düşürülen mesajlar körü körüne silinmez; yapılandırılmış özet üretilip bağlamın başına eklenir.
    let mut dropped_msgs: Vec<Value> = Vec::new();
    while messages.len() > 3 && estimate_messages_tokens(messages) > target_tokens {
        dropped_msgs.push(messages.remove(1));
        changes += 1;
        while messages.len() > 2
            && messages
                .get(1)
                .and_then(|m| m.get("role"))
                .and_then(|v| v.as_str())
                == Some("tool")
        {
            dropped_msgs.push(messages.remove(1));
            changes += 1;
        }
    }
    if !dropped_msgs.is_empty() {
        let dropped = dropped_msgs.len();
        let current_tok = estimate_messages_tokens(messages);
        let headroom_tok = target_tokens.saturating_sub(current_tok).saturating_sub(32);
        let summary_budget = ((headroom_tok as usize) * 2).clamp(160, 2600);
        let structured_summary = crate::build_compaction_summary(&dropped_msgs, summary_budget);
        let notice = format!(
            "[ACİL BAĞLAM BARİYERİ — {dropped} eski mesaj bağlamdan çıkarıldı, yapılandırılmış özet korundu]\n{structured_summary}"
        );
        // Sıradaki mesaj zaten string `user` ise ayrı bir `user` mesajı eklemek yerine başına birleştir
        // (katı rol-dönüşümlü Jinja şablonlarında ardışık user hatasını önler).
        if messages.get(1).and_then(|m| m.get("role")).and_then(|v| v.as_str()) == Some("user") {
            if let Some(existing) = messages[1].get("content").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                messages[1]["content"] = json!(format!("{notice}\n\n{existing}"));
            } else {
                messages.insert(1, json!({ "role": "user", "content": notice }));
            }
        } else {
            messages.insert(1, json!({ "role": "user", "content": notice }));
        }
    }

    // 4) Son güvenlik sıkılaştırması: bariyer notu veya dev tek mesaj yüzünden hâlâ tavan aşılıyorsa
    // önce bariyer sonrası mesajları, yetmezse kalanları orantılı kısalt.
    if estimate_messages_tokens(messages) > target_tokens {
        for pass_limit in [900usize, 450, 220] {
            for idx in (1..messages.len()).rev() {
                if let Some(c) = messages[idx].get("content").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                    if c.chars().count() > pass_limit {
                        messages[idx]["content"] = json!(trim_head_tail(&c, pass_limit));
                        changes += 1;
                    }
                } else if let Some(arr) = messages[idx].get_mut("content").and_then(|v| v.as_array_mut()) {
                    for part in arr.iter_mut() {
                        if let Some(txt) = part.get("text").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                            if txt.chars().count() > pass_limit {
                                part["text"] = json!(trim_head_tail(&txt, pass_limit));
                                changes += 1;
                            }
                        }
                    }
                }
                if estimate_messages_tokens(messages) <= target_tokens {
                    return changes;
                }
            }
        }
    }
    changes
}

/// Strata / llama.cpp / OpenAI uyumlu backend'den dönen HTTP hatasının bağlam taşması olup olmadığını tespit eder.
pub fn is_context_overflow_error(status: u16, body: &str) -> bool {
    if !matches!(status, 400 | 413 | 422 | 500) {
        return false;
    }
    let lower = body.to_ascii_lowercase();
    lower.contains("context length")
        || lower.contains("context_length_exceeded")
        || lower.contains("exceeds the available context")
        || lower.contains("maximum context")
        || lower.contains("too many tokens")
        || lower.contains("prompt is too long")
        || (lower.contains("n_ctx") && (lower.contains("exceed") || lower.contains("overflow") || lower.contains("limit")))
}

/// `chat_generation_runs.db` — Prompt Queue + ajan turu Checkpoint/Resume deposu.
#[derive(Clone, Debug)]
pub struct GenerationRunStore {
    db_path: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueuedPrompt {
    pub id: i64,
    pub session_id: String,
    pub content: String,
    pub status: String,
    pub created_at_ms: i64,
}

impl GenerationRunStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("chat_generation_runs.db");
        let _ = Self::ensure_schema(&db_path);
        Self { db_path }
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS prompt_queue (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT NOT NULL,
                    content TEXT NOT NULL,
                    status TEXT NOT NULL DEFAULT 'queued',
                    created_at_ms INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS run_checkpoints (
                    run_id TEXT PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    round INTEGER NOT NULL,
                    status TEXT NOT NULL,
                    state_json TEXT NOT NULL,
                    updated_at_ms INTEGER NOT NULL
                );",
            )
        })
    }

    pub fn enqueue_prompt(&self, session_id: &str, content: &str) -> Result<i64, String> {
        let _ = Self::ensure_schema(&self.db_path);
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO prompt_queue (session_id, content, status, created_at_ms) VALUES (?1, ?2, 'queued', ?3)",
                params![session_id, content, now_ms()],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    pub fn list_queued(&self, session_id: &str) -> Vec<QueuedPrompt> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, session_id, content, status, created_at_ms FROM prompt_queue WHERE session_id = ?1 AND status = 'queued' ORDER BY id ASC",
        ) {
            if let Ok(rows) = stmt.query_map(params![session_id], |r| {
                Ok(QueuedPrompt {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    content: r.get(2)?,
                    status: r.get(3)?,
                    created_at_ms: r.get(4)?,
                })
            }) {
                for row in rows.flatten() {
                    out.push(row);
                }
            }
        }
        out
    }

    pub fn mark_prompt_status(&self, id: i64, status: &str) -> Result<(), String> {
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "UPDATE prompt_queue SET status = ?1 WHERE id = ?2",
                params![status, id],
            )?;
            Ok(())
        })
    }

    pub fn save_checkpoint(
        &self,
        run_id: &str,
        session_id: &str,
        round: u32,
        status: &str,
        state: &Value,
    ) -> Result<(), String> {
        let _ = Self::ensure_schema(&self.db_path);
        let state_json = serde_json::to_string(state).unwrap_or_else(|_| "{}".into());
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO run_checkpoints (run_id, session_id, round, status, state_json, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(run_id) DO UPDATE SET round = excluded.round, status = excluded.status,
                 state_json = excluded.state_json, updated_at_ms = excluded.updated_at_ms",
                params![run_id, session_id, round as i64, status, state_json, now_ms()],
            )?;
            Ok(())
        })
    }

    pub fn load_latest_checkpoint(&self, session_id: &str) -> Option<Value> {
        if !self.db_path.exists() {
            return None;
        }
        let conn = open_sqlite_ro(&self.db_path).ok()?;
        conn.query_row(
            "SELECT run_id, round, status, state_json, updated_at_ms FROM run_checkpoints
             WHERE session_id = ?1 ORDER BY updated_at_ms DESC, rowid DESC LIMIT 1",
            params![session_id],
            |r| {
                let raw: String = r.get(3)?;
                let st = serde_json::from_str::<Value>(&raw).unwrap_or(json!({}));
                Ok(json!({
                    "run_id": r.get::<_, String>(0)?,
                    "round": r.get::<_, i64>(1)?,
                    "status": r.get::<_, String>(2)?,
                    "state": st,
                    "updated_at_ms": r.get::<_, i64>(4)?,
                }))
            },
        )
        .ok()
    }
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
