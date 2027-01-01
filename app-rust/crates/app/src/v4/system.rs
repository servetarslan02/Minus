//! Scheduler, Ses, CDP Tarayıcı, Araştırma, Git, MCP Sunucusu, Uzaktan Erişim ve Eval rotaları.

pub use super::ops_remote::*;

use axum::{
    extract::{Path as AxumPath, State},
    Json,
};
use minus_agent::AppState;
use minus_audio::{start_audio_tts_server_with_opts, start_whisper_server, DEFAULT_AUDIO_TTS_PORT, DEFAULT_WHISPER_PORT};
use minus_scheduler::{ScheduledTaskStore, ToolTaskQueue};
use minus_tools::{audit_and_maintenance, sandbox::FileHistory};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

pub fn global_tool_tasks() -> &'static Arc<ToolTaskQueue> {
    static Q: OnceLock<Arc<ToolTaskQueue>> = OnceLock::new();
    Q.get_or_init(ToolTaskQueue::new)
}

pub async fn api_tool_tasks_cancel(AxumPath(id): AxumPath<String>) -> Json<Value> {
    let stopped_bg = crate::server::bg_jobs::stop_bg_job_by_id(&id);
    let cancelled_task = if stopped_bg {
        true
    } else {
        global_tool_tasks().cancel(&id)
    };
    Json(json!({ "ok": true, "id": id, "cancelled": cancelled_task, "stopped_bg_job": stopped_bg }))
}

pub fn global_file_history() -> &'static Arc<FileHistory> {
    static FH: OnceLock<Arc<FileHistory>> = OnceLock::new();
    FH.get_or_init(|| {
        // Testler kullanıcının gerçek geçmişine yazmaz.
        if cfg!(test) {
            return Arc::new(FileHistory::default());
        }
        let data = minus_core::AppPaths::from_env().data_dir;
        Arc::new(FileHistory::open(&data.join("veri").join("dosya-gecmisi.db")))
    })
}

pub async fn api_file_history_list() -> Json<Value> {
    let res = tokio::task::spawn_blocking(|| {
        let fh = global_file_history();
        let items = fh.list_snapshots();
        let total_snapshots: usize = items
            .iter()
            .filter_map(|v| v.get("path").and_then(|p| p.as_str()))
            .map(|p| fh.snapshot_count(std::path::Path::new(p)))
            .sum();
        json!({
            "ok": true,
            "snapshot_count": total_snapshots,
            "items": items
        })
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub async fn api_file_history_undo(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let path_str = body
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if path_str.is_empty() {
        return Json(json!({ "ok": false, "error": "Dosya yolu gerekli." }));
    }
    let raw_pb = PathBuf::from(&path_str);
    let pb = if raw_pb.is_absolute() {
        raw_pb
    } else {
        state.paths.root.join(raw_pb)
    };
    if crate::server::is_protected_windows_path(&pb) {
        return Json(json!({ "ok": false, "restored": false, "error": "Güvenlik engeli: korumalı sistem veya sır yolu." }));
    }
    let root = state.paths.root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let Ok(canon_root) = std::fs::canonicalize(&root) else {
            return json!({ "ok": false, "restored": false, "error": "Çalışma alanı kökü çözülemedi." });
        };
        if let Ok(meta) = std::fs::symlink_metadata(&pb)
            && meta.file_type().is_symlink()
        {
            return json!({ "ok": false, "restored": false, "error": "Güvenlik engeli: sembolik bağ (symlink) geri yüklenemez." });
        }
        let canon_target = if pb.exists() {
            std::fs::canonicalize(&pb).ok()
        } else {
            pb.parent().and_then(|p| std::fs::canonicalize(p).ok()).map(|cp| {
                cp.join(pb.file_name().unwrap_or_default())
            })
        };
        let Some(canon_pb) = canon_target else {
            return json!({ "ok": false, "restored": false, "error": "Yol doğrulanamadı." });
        };
        if !canon_pb.starts_with(&canon_root) || crate::server::is_protected_windows_path(&canon_pb) {
            return json!({ "ok": false, "restored": false, "error": "Güvenlik engeli: yalnızca çalışma alanı kökü içindeki dosyalar geri yüklenebilir." });
        }
        match global_file_history().undo_last_edit(&canon_pb) {
            Ok(true) => json!({ "ok": true, "restored": true, "path": path_str }),
            Ok(false) => json!({ "ok": false, "restored": false, "error": "Geri alınacak kayıt bulunamadı." }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

const MAX_FS_WALK_DEPTH: usize = 64;

fn dir_size_bytes(dir: &std::path::Path) -> u64 {
    dir_size_bytes_inner(dir, 0)
}

fn dir_size_bytes_inner(dir: &std::path::Path, depth: usize) -> u64 {
    if depth > MAX_FS_WALK_DEPTH {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut total = 0u64;
    for e in entries.flatten() {
        let p = e.path();
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if m.file_type().is_symlink() {
            continue;
        }
        if m.is_dir() {
            total = total.saturating_add(dir_size_bytes_inner(&p, depth + 1));
        } else if m.is_file() {
            total = total.saturating_add(m.len());
        }
    }
    total
}

fn remove_old_files(dir: &std::path::Path, max_age: std::time::Duration) -> usize {
    remove_old_files_inner(dir, max_age, 0)
}

fn remove_old_files_inner(
    dir: &std::path::Path,
    max_age: std::time::Duration,
    depth: usize,
) -> usize {
    if depth > MAX_FS_WALK_DEPTH {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut removed = 0usize;
    let now = std::time::SystemTime::now();
    for e in entries.flatten() {
        let p = e.path();
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if m.file_type().is_symlink() {
            continue;
        }
        if m.is_dir() {
            removed += remove_old_files_inner(&p, max_age, depth + 1);
            if std::fs::read_dir(&p).map(|mut it| it.next().is_none()).unwrap_or(false) {
                let _ = std::fs::remove_dir(&p);
            }
        } else if m.is_file() {
            let old = m
                .modified()
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .map(|d| d >= max_age)
                .unwrap_or(false);
            if old && std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Otuz günden eski üretim kayıtları ve kuyruktan çıkmış istemler.
fn prune_generation_runs(db: &std::path::Path) -> Result<(), String> {
    let before = minus_core::now_ms() - 30 * 86_400_000;
    minus_memory::with_db_write(db, |conn| {
        for (table, old) in [("run_checkpoints", "updated_at_ms < ?1"), ("prompt_queue", "status != 'queued' AND created_at_ms < ?1")] {
            if conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |r| r.get::<_, i64>(0))? > 0 {
                conn.execute(&format!("DELETE FROM {table} WHERE {old}"), [before])?;
            }
        }
        Ok(())
    })
}

/// Açılışta ve altı saatte bir çalışır. Bir adımın hatası ötekileri durdurmaz, `error` alanında söylenir.
pub fn run_auto_maintenance(paths: &minus_core::AppPaths) -> Value {
    use std::time::Duration;
    let store = paths.data_dir.join("veri");
    let mut errors: Vec<String> = Vec::new();

    // Temizlikten önce alınır; silinen de yedekte durur.
    let backup = super::backup::back_up_daily(paths);
    if let Some(error) = backup.as_ref().and_then(|b| b["error"].as_str()) {
        errors.push(error.to_string());
    }
    if let Some(error) = backup.as_ref().and_then(|b| b["second_copy_error"].as_str()) {
        errors.push(error.to_string());
    }

    let mut images_cleaned = json!({ "ok": true, "images_removed": 0 });
    if paths.session_db.exists() {
        images_cleaned = minus_memory::clean_old_images(&paths.session_db, 24.0, None, minus_memory::Images::FromTools);
        if let Some(error) = images_cleaned["error"].as_str() {
            errors.push(format!("eski görseller: {error}"));
        }
    }

    let mut temp_files_removed = remove_old_files(&minus_core::minus_temp_dir(), Duration::from_secs(6 * 3600));
    temp_files_removed += remove_old_files(&store.join("tmp-attach"), Duration::ZERO);

    let tool_cache_db = [store.join("tool-onbellek.db"), paths.root.join("veri").join("tool-onbellek.db")].into_iter().find(|db| db.exists());
    let tool_cache_pruned = tool_cache_db.map_or(0, |db| {
        minus_tools::tool_cache::prune_expired(&db, 3600.0).unwrap_or_else(|e| {
            errors.push(format!("araç önbelleği: {e}"));
            0
        })
    });

    // Yalnızca önbellek; çerez, eklenti ve oturumlara dokunulmaz.
    let browser = store.join("cdp-profile").join("Default");
    let caches = [browser.join("Cache"), browser.join("Code Cache")].map(|dir| (dir_size_bytes(&dir), dir));
    let mut cache_bytes_freed = 0;
    if caches.iter().map(|(size, _)| size).sum::<u64>() > 50 * 1024 * 1024 {
        cache_bytes_freed = caches.iter().filter(|(_, dir)| std::fs::remove_dir_all(dir).is_ok()).map(|(size, _)| size).sum();
    }

    let logs_archived = audit_and_maintenance::rotate_large_logs(&paths.logs_dir, audit_and_maintenance::LOG_ROTATE_MAX_BYTES).len();

    let profile_stats_db = store.join("profile_stats.db");
    if profile_stats_db.exists()
        && let Err(e) = minus_engine::ProfileStatsStore::new(&paths.data_dir).prune_old_records(90, 50_000)
    {
        errors.push(format!("hız istatistikleri: {e}"));
    }
    let gen_runs_db = store.join("chat_generation_runs.db");
    if gen_runs_db.exists()
        && let Err(e) = prune_generation_runs(&gen_runs_db)
    {
        errors.push(format!("üretim kayıtları: {e}"));
    }
    let memories_merged = if paths.memory_db.exists() {
        minus_memory::consolidate_memories(&paths.memory_db).map_or_else(
            |e| {
                errors.push(format!("hafıza: {e}"));
                0
            },
            |done| done["merged"].as_u64().unwrap_or(0),
        )
    } else {
        0
    };

    let mut wal_checkpointed = 0usize;
    for db in [&paths.session_db, &paths.memory_db, &store.join("rag.db"), &profile_stats_db, &gen_runs_db] {
        // Okuyan varsa günlük kısalmaz; sonraki bakım yeniden dener.
        let shrink = |conn: &mut rusqlite::Connection| conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get::<_, i64>(0));
        if db.exists() && minus_memory::with_db_write(db, shrink).is_ok_and(|busy| busy == 0) {
            wal_checkpointed += 1;
        }
    }

    for error in &errors {
        eprintln!("[minus] bakım: {error}");
    }
    let mut report = json!({
        "ok": errors.is_empty(),
        "backup": backup,
        "images_cleaned": images_cleaned,
        "temp_files_removed": temp_files_removed,
        "tool_cache_pruned": tool_cache_pruned,
        "cdp_cache_mb_freed": (cache_bytes_freed as f64 / 104_857.6).round() / 10.0,
        "logs_archived": logs_archived,
        "memories_merged": memories_merged,
        "wal_checkpointed": wal_checkpointed,
        "temp_dir": minus_core::minus_temp_dir().to_string_lossy()
    });
    if !errors.is_empty() {
        report["error"] = errors.join("; ").into();
    }
    report
}

pub async fn api_maintenance_auto_clean(State(state): State<Arc<AppState>>) -> Json<Value> {
    let paths = state.paths.clone();
    let res = tokio::task::spawn_blocking(move || run_auto_maintenance(&paths))
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub async fn api_scheduled_tasks_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let store = ScheduledTaskStore::new(&state.paths.data_dir);
    let listed = tokio::task::spawn_blocking(move || -> Result<Vec<Value>, String> {
        store.tasks()?.into_iter().map(|task| {
            let mut row = json!(task);
            row["running"] = store.is_running(task.id).into();
            // Arayüz bu alanı olduğu gibi gösterir; hatanın nedeni de görünsün.
            if task.last_status == "error" && let Some(run) = store.runs(task.id, 1)?.pop() {
                row["last_status"] = json!(format!("hata: {}", run.output.trim().chars().take(160).collect::<String>()));
            }
            Ok(row)
        }).collect()
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    Json(match listed {
        Ok(tasks) => json!({ "ok": true, "tasks": tasks }),
        Err(e) => json!({ "ok": false, "tasks": [], "error": e }),
    })
}

pub async fn api_scheduled_tasks_run(State(state): State<Arc<AppState>>, AxumPath(id): AxumPath<i64>) -> Json<Value> {
    Json(match crate::server::background::run_task_now(&state, id).await {
        Ok(()) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": e }),
    })
}

/// Görevin bitmiş çalışmaları ve çıktıları, en yenisi başta.
pub async fn api_scheduled_tasks_runs(State(state): State<Arc<AppState>>, AxumPath(id): AxumPath<i64>) -> Json<Value> {
    let store = ScheduledTaskStore::new(&state.paths.data_dir);
    let runs = tokio::task::spawn_blocking(move || store.runs(id, 50)).await.unwrap_or_else(|e| Err(e.to_string()));
    Json(match runs {
        Ok(runs) => json!({ "ok": true, "runs": runs }),
        Err(e) => json!({ "ok": false, "runs": [], "error": e }),
    })
}

pub async fn api_scheduled_tasks_create(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Görev");
    let schedule = body
        .get("schedule")
        .or_else(|| body.get("cron"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("0 * * * *");
    if !minus_scheduler::is_valid_cron(schedule) {
        return Json(json!({
            "ok": false,
            "error": "Geçersiz cron ifadesi (5 alan gerekli: dk sa gün ay haftanın_günü)."
        }));
    }
    let action_kind = body
        .get("action_kind")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("prompt");
    let payload = if let Some(p) = body.get("payload").filter(|v| v.is_object()) {
        p.clone()
    } else {
        let mut obj = serde_json::Map::new();
        if let Some(pr) = body.get("prompt").and_then(|v| v.as_str()) {
            obj.insert("prompt".into(), json!(pr.trim()));
        }
        if let Some(rt) = body.get("root").and_then(|v| v.as_str()) {
            obj.insert("root".into(), json!(rt.trim()));
        }
        Value::Object(obj)
    };
    // Çalışamayacak görev zamanı gelince değil, kaydedilirken geri çevrilir.
    let has_prompt = payload.get("prompt").and_then(|v| v.as_str()).is_some_and(|p| !p.trim().is_empty());
    let problem = match action_kind {
        "prompt" if !has_prompt => Some("Komut görevi için yapılacak işi yazın.".to_string()),
        "prompt" | "rag_sync" | "health" => None,
        other => Some(format!("Bilinmeyen görev türü: {other}")),
    };
    if let Some(error) = problem {
        return Json(json!({ "ok": false, "error": error }));
    }
    let store = ScheduledTaskStore::new(&state.paths.data_dir);
    match store.create(name, schedule, action_kind, &payload) {
        Ok(id) => Json(json!({ "ok": true, "id": id })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_scheduled_tasks_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Json<Value> {
    let store = ScheduledTaskStore::new(&state.paths.data_dir);
    match store.delete(id) {
        Ok(true) => Json(json!({ "ok": true })),
        Ok(false) => Json(json!({ "ok": false, "error": "Görev bulunamadı." })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_scheduled_tasks_toggle(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let enabled = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
    let store = ScheduledTaskStore::new(&state.paths.data_dir);
    match store.set_enabled(id, enabled) {
        Ok(true) => Json(json!({ "ok": true, "id": id, "enabled": enabled })),
        Ok(false) => Json(json!({ "ok": false, "error": "Görev bulunamadı." })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_tool_tasks_list() -> Json<Value> {
    let bg_jobs = crate::server::bg_jobs::list_bg_jobs_for_ui();
    Json(json!({
        "ok": true,
        "tasks": global_tool_tasks().list(),
        "bg_jobs": bg_jobs
    }))
}

pub async fn api_audio_control(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let service = body.get("service").and_then(|v| v.as_str()).unwrap_or("whisper");
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("start");
    match (service, action) {
        ("whisper", "start") => {
            let paths = state.paths.clone();
            let sup = state.supervisor.clone();
            let model_path = body.get("model_path").and_then(|v| v.as_str()).map(String::from);
            let res = tokio::task::spawn_blocking(move || {
                start_whisper_server(&paths, &sup, model_path.as_deref(), DEFAULT_WHISPER_PORT)
            })
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        ("whisper", "stop") => {
            let sup = state.supervisor.clone();
            let stopped = tokio::task::spawn_blocking(move || sup.stop_child("whisper-server"))
            .await
            .unwrap_or(false);
            Json(json!({ "ok": true, "stopped": stopped }))
        }
        ("tts", "start") => {
            let paths = state.paths.clone();
            let sup = state.supervisor.clone();
            let config_path = body.get("config_path").and_then(|v| v.as_str()).map(String::from);
            let model_path = body.get("model_path").and_then(|v| v.as_str()).map(String::from);
            let family = body.get("family").and_then(|v| v.as_str()).map(String::from);
            let use_ui = body.get("ui").and_then(|v| v.as_bool()).unwrap_or(false);
            let res = tokio::task::spawn_blocking(move || {
                start_audio_tts_server_with_opts(
                    &paths,
                    &sup,
                    DEFAULT_AUDIO_TTS_PORT,
                    config_path.as_deref(),
                    model_path.as_deref(),
                    family.as_deref(),
                    use_ui,
                )
            })
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        ("tts", "stop") => {
            let sup = state.supervisor.clone();
            let stopped = tokio::task::spawn_blocking(move || sup.stop_child("audiocpp-server"))
            .await
            .unwrap_or(false);
            Json(json!({ "ok": true, "stopped": stopped }))
        }
        _ => Json(json!({ "ok": false, "error": "Bilinmeyen ses servisi/aksiyonu" })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fs_walk_helpers_stop_at_max_depth() {
        let tmp = std::env::temp_dir().join(format!("minus_sys_depth_{}", minus_core::now_ms()));
        let _ = std::fs::create_dir_all(&tmp);
        let sample = tmp.join("a.txt");
        std::fs::write(&sample, b"hello").unwrap();

        assert_eq!(dir_size_bytes_inner(&tmp, MAX_FS_WALK_DEPTH + 1), 0);
        assert_eq!(dir_size_bytes_inner(&tmp, MAX_FS_WALK_DEPTH), 5);

        assert_eq!(
            remove_old_files_inner(&tmp, std::time::Duration::from_secs(0), MAX_FS_WALK_DEPTH + 1),
            0
        );
        assert!(sample.exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

