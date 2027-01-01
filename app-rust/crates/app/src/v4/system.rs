//! Scheduler, Ses, CDP Tarayıcı, Araştırma, Git, MCP Sunucusu, Uzaktan Erişim ve Eval rotaları.

pub use super::ops_remote::*;

use axum::{
    extract::{Path as AxumPath, State},
    Json,
};
use minus_agent::AppState;
use minus_audio::{start_audio_tts_server_with_opts, start_whisper_server, DEFAULT_AUDIO_TTS_PORT, DEFAULT_WHISPER_PORT};
use minus_scheduler::{ScheduledTaskStore, ToolTaskQueue};
use minus_tools::sandbox::FileHistory;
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
    FH.get_or_init(|| Arc::new(FileHistory::default()))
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

fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path) -> usize {
    copy_dir_recursive_inner(src, dst, 0)
}

fn copy_dir_recursive_inner(src: &std::path::Path, dst: &std::path::Path, depth: usize) -> usize {
    if depth > MAX_FS_WALK_DEPTH {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(src) else { return 0 };
    let _ = std::fs::create_dir_all(dst);
    let mut count = 0usize;
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            count += copy_dir_recursive_inner(&p, &target, depth + 1);
        } else if meta.is_file() && std::fs::copy(&p, &target).is_ok() {
            count += 1;
        }
    }
    count
}

fn compress_file_zstd(src: &std::path::Path, dst_zst: &std::path::Path) -> Result<u64, String> {
    let reader = std::fs::File::open(src).map_err(|e| e.to_string())?;
    let writer = std::fs::File::create(dst_zst).map_err(|e| e.to_string())?;
    zstd::stream::copy_encode(reader, writer, 3).map_err(|e| e.to_string())?;
    std::fs::metadata(dst_zst)
        .map(|m| m.len())
        .map_err(|e| e.to_string())
}

/// Log dosyasını önce aynı dizinde geçici bir ada atomik olarak yeniden adlandırır,
/// ardından zstd ile arşivleyip geçici dosyayı siler; böylece sıkıştırma sırasında
/// eşzamanlı eklenen yeni satırların kesilip kaybedilmesi önlenir.
fn rotate_and_compress_log(
    log_path: &std::path::Path,
    arsiv_dir: &std::path::Path,
    name: &str,
) -> bool {
    let ts = minus_core::now_ms();
    let Some(parent) = log_path.parent() else {
        return false;
    };
    let staging = parent.join(format!("{name}.rotating.{ts}"));
    if std::fs::rename(log_path, &staging).is_err() {
        return false;
    }
    if std::fs::create_dir_all(arsiv_dir).is_err() {
        if !log_path.exists() {
            let _ = std::fs::rename(&staging, log_path);
        }
        return false;
    }
    let dst = arsiv_dir.join(format!("{name}-{ts}.zst"));
    match compress_file_zstd(&staging, &dst) {
        Ok(_) => {
            let _ = std::fs::remove_file(&staging);
            true
        }
        Err(_) => {
            let _ = std::fs::remove_file(&dst);
            if !log_path.exists() {
                let _ = std::fs::rename(&staging, log_path);
            }
            false
        }
    }
}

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

fn rotate_backup_dirs(yedekler_dir: &std::path::Path, keep_max: usize) -> usize {
    let Ok(entries) = std::fs::read_dir(yedekler_dir) else { return 0 };
    let mut dirs: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let p = e.path();
            if p.is_dir() && name.starts_with("tam-yedek-") {
                Some((name, p))
            } else {
                None
            }
        })
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    let mut removed = 0usize;
    for (_, p) in dirs.into_iter().skip(keep_max) {
        if std::fs::remove_dir_all(&p).is_ok() {
            removed += 1;
        }
    }
    removed
}

pub fn run_auto_maintenance(paths: &minus_core::AppPaths) -> Value {
    // 1. 24 saatten eski base64 ekran görüntülerini session.db'den temizle
    let images_cleaned = if paths.session_db.exists() {
        minus_memory::clean_old_images(&paths.session_db, 24.0, None)
    } else {
        json!({ "ok": true, "cleaned": 0 })
    };

    // 2. %TEMP%\minus (tool-outputs dahil) ve eski data/veri/tmp-attach içindeki 6 saatten eski geçici dosyaları temizle
    let max_temp_age = std::time::Duration::from_secs(6 * 3600);
    let mut temp_files_removed = remove_old_files(&minus_core::minus_temp_dir(), max_temp_age);
    let tool_outputs_dir = minus_core::minus_temp_dir().join("tool-outputs");
    if tool_outputs_dir.is_dir() {
        temp_files_removed += remove_old_files(&tool_outputs_dir, max_temp_age);
    }
    let legacy_tmp = paths.data_dir.join("veri").join("tmp-attach");
    if legacy_tmp.is_dir() {
        temp_files_removed += remove_old_files(&legacy_tmp, std::time::Duration::from_secs(0));
    }

    // 2b. Süresi dolmuş tool önbellek kayıtlarını temizle (1 saatten eski)
    let tool_cache_db = {
        let p1 = paths.data_dir.join("veri").join("tool-onbellek.db");
        if p1.exists() {
            p1
        } else {
            paths.root.join("veri").join("tool-onbellek.db")
        }
    };
    let tool_cache_pruned =
        minus_tools::tool_cache::prune_expired(&tool_cache_db, 3600.0).unwrap_or(0);

    // 3. CDP Chrome önbelleği 50 MB'ı aşarsa sadece Cache ve Code Cache'i temizle (çerez/eklenti/oturumlara DOKUNMA!)
    let cdp_default = paths.data_dir.join("veri").join("cdp-profile").join("Default");
    let cache_dirs = [cdp_default.join("Cache"), cdp_default.join("Code Cache")];
    let combined_bytes: u64 = cache_dirs.iter().map(|d| dir_size_bytes(d)).sum();
    let mut cdp_cache_mb_freed: f64 = 0.0;
    if combined_bytes > 50 * 1024 * 1024 {
        for d in &cache_dirs {
            if d.is_dir() {
                let sz = dir_size_bytes(d);
                if std::fs::remove_dir_all(d).is_ok() {
                    cdp_cache_mb_freed += (sz as f64) / (1024.0 * 1024.0);
                }
            }
        }
    }

    // 4. logs/*.log > 10 MB ise zstd ile arsivle (maks 3 arsiv sakla)
    let mut logs_archived = 0usize;
    let arsiv_dir = paths.logs_dir.join("arsiv");
    if let Ok(entries) = std::fs::read_dir(&paths.logs_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if !(name.ends_with(".log") || name.ends_with(".jsonl")) {
                continue;
            }
            // Windows'ta açık alt-süreç log dosyalarını canlıyken kesme (sparse/kilit hatasını önler).
            if matches!(
                name.as_str(),
                "llama-server.log" | "llama-server.out.log" | "strata-server.log"
            ) {
                continue;
            }
            let sz = e.metadata().map(|m| m.len()).unwrap_or(0);
            if sz > 10 * 1024 * 1024 && rotate_and_compress_log(&p, &arsiv_dir, &name) {
                logs_archived += 1;
            }
        }
    }
    if arsiv_dir.is_dir() {
        let mut zsts: Vec<(String, PathBuf)> = std::fs::read_dir(&arsiv_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                if n.ends_with(".zst") {
                    Some((n, e.path()))
                } else {
                    None
                }
            })
            .collect();
        zsts.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, p) in zsts.into_iter().skip(3) {
            let _ = std::fs::remove_file(p);
        }
    }

    // 5. SQLite WAL dosyalarını küçült (TRUNCATE) + eski istatistik/çalışma kayıtlarını buda
    let mut wal_checkpointed = 0usize;
    let rag_db = paths.data_dir.join("veri").join("rag.db");
    let profile_stats_db = paths.data_dir.join("veri").join("profile_stats.db");
    let gen_runs_db = paths.data_dir.join("veri").join("chat_generation_runs.db");
    let cutoff_30d_ms = minus_core::now_ms().saturating_sub(30 * 86_400 * 1000);
    if profile_stats_db.exists()
        && let Err(e) = minus_engine::ProfileStatsStore::new(&paths.data_dir).prune_old_records(90, 50_000)
    {
        eprintln!("[minus] bakım profile_stats temizleme hatası: {e}");
    }
    if gen_runs_db.exists()
        && let Err(e) = minus_memory::with_db_write(&gen_runs_db, |conn| {
            let has_cp: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='run_checkpoints')",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap_or(0)
                != 0;
            if has_cp {
                conn.execute(
                    "DELETE FROM run_checkpoints WHERE updated_at_ms < ?1",
                    rusqlite::params![cutoff_30d_ms],
                )?;
            }
            let has_pq: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='prompt_queue')",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap_or(0)
                != 0;
            if has_pq {
                conn.execute(
                    "DELETE FROM prompt_queue WHERE status != 'queued' AND created_at_ms < ?1",
                    rusqlite::params![cutoff_30d_ms],
                )?;
            }
            Ok(())
        })
    {
        eprintln!("[minus] bakım chat_generation_runs temizleme hatası: {e}");
    }
    let memories_merged = minus_memory::consolidate_memories(&paths.memory_db)
        .ok()
        .and_then(|v| v.get("merged").and_then(|x| x.as_u64()))
        .unwrap_or(0);
    let _yedek_pruned = rotate_backup_dirs(&paths.data_dir.join("yedekler"), 4)
        + rotate_backup_dirs(&paths.root.join("yedekler"), 4);
    for db in [&paths.session_db, &paths.memory_db, &rag_db, &profile_stats_db, &gen_runs_db] {
        if db.exists()
            && minus_memory::with_db_write(db, |conn| {
                conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            })
            .is_ok()
        {
            wal_checkpointed += 1;
        }
    }

    json!({
        "ok": true,
        "images_cleaned": images_cleaned,
        "temp_files_removed": temp_files_removed,
        "tool_cache_pruned": tool_cache_pruned,
        "cdp_cache_mb_freed": (cdp_cache_mb_freed * 10.0).round() / 10.0,
        "logs_archived": logs_archived,
        "memories_merged": memories_merged,
        "wal_checkpointed": wal_checkpointed,
        "temp_dir": minus_core::minus_temp_dir().to_string_lossy()
    })
}

pub async fn api_maintenance_auto_clean(State(state): State<Arc<AppState>>) -> Json<Value> {
    let paths = state.paths.clone();
    let res = tokio::task::spawn_blocking(move || run_auto_maintenance(&paths))
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub async fn api_maintenance_backup_all(State(state): State<Arc<AppState>>) -> Json<Value> {
    let paths = state.paths.clone();
    let res = tokio::task::spawn_blocking(move || {
        let stamp = minus_core::now_ms();
        let yedekler_dir = paths.data_dir.join("yedekler");
        let backup_dir = yedekler_dir.join(format!("tam-yedek-{stamp}"));
        if let Err(e) = std::fs::create_dir_all(&backup_dir) {
            return json!({ "ok": false, "error": e.to_string() });
        }
        let rag_db = paths.data_dir.join("veri").join("rag.db");
        let tool_cache_db = {
            let p1 = paths.data_dir.join("veri").join("tool-onbellek.db");
            if p1.is_file() { p1 } else { paths.root.join("veri").join("tool-onbellek.db") }
        };
        let mcp_db = paths.data_dir.join("mcp_servers.db");

        let mut files_copied = 0usize;
        let mut total_bytes = 0u64;

        let persistent_dbs: Vec<(&str, PathBuf)> = vec![
            ("minus-memory.db", paths.memory_db.clone()),
            ("web-session.db", paths.session_db.clone()),
            ("rag.db", rag_db),
            ("arac-index.db", paths.arac_index_db.clone()),
            ("tool-onbellek.db", tool_cache_db),
            ("mcp_servers.db", mcp_db),
        ];
        for (name, db_path) in persistent_dbs {
            if !db_path.is_file() {
                continue;
            }
            let tmp_vacuum = backup_dir.join(format!("{name}.vacuum.tmp"));
            let _ = std::fs::remove_file(&tmp_vacuum);
            let vacuum_sql = format!(
                "VACUUM INTO '{}';",
                tmp_vacuum.to_string_lossy().replace('\'', "''")
            );
            let vacuum_ok = minus_memory::with_db_write(&db_path, |conn| {
                conn.execute_batch(&vacuum_sql)
            })
            .is_ok();
            let src_for_zst = if vacuum_ok && tmp_vacuum.is_file() {
                &tmp_vacuum
            } else {
                &db_path
            };
            let dst_zst = backup_dir.join(format!("{name}.zst"));
            if let Ok(sz) = compress_file_zstd(src_for_zst, &dst_zst) {
                files_copied += 1;
                total_bytes = total_bytes.saturating_add(sz);
            }
            let _ = std::fs::remove_file(&tmp_vacuum);
        }

        let single_files: Vec<(&str, PathBuf)> = vec![
            ("kurallar.md", paths.kurallar_md.clone()),
            ("modeller.ini", paths.modeller_ini.clone()),
            ("qwen4.yaml", paths.qwen_yaml.clone()),
            ("todos.json", paths.todos_json.clone()),
        ];
        for (name, src) in single_files {
            if src.is_file() {
                let dst_zst = backup_dir.join(format!("{name}.zst"));
                if let Ok(sz) = compress_file_zstd(&src, &dst_zst) {
                    files_copied += 1;
                    total_bytes = total_bytes.saturating_add(sz);
                }
            }
        }
        // embed-config.json yedeklenirken API anahtarını redakte et; bozuk JSON varsa ham sırrı asla yedekleme (fail-closed)
        let embed_cfg_path = paths.data_dir.join("embed-config.json");
        if embed_cfg_path.is_file()
            && let Ok(raw) = std::fs::read_to_string(&embed_cfg_path)
            && let Ok(mut v) = serde_json::from_str::<Value>(&raw)
        {
            if let Some(obj) = v.as_object_mut() {
                for k in ["api_key", "cf_api_token", "token", "secret"] {
                    if obj.get(k).and_then(|x| x.as_str()).is_some_and(|s| !s.is_empty()) {
                        obj.insert(k.to_string(), Value::String("[REDACTED]".to_string()));
                    }
                }
            }
            if let Ok(sanitized) = serde_json::to_string_pretty(&v) {
                let tmp_embed = backup_dir.join("embed-config.sanitized.json");
                if std::fs::write(&tmp_embed, sanitized).is_ok() {
                    let dst_zst = backup_dir.join("embed-config.json.zst");
                    if let Ok(sz) = compress_file_zstd(&tmp_embed, &dst_zst) {
                        files_copied += 1;
                        total_bytes = total_bytes.saturating_add(sz);
                    }
                    let _ = std::fs::remove_file(&tmp_embed);
                }
            }
        }
        files_copied += copy_dir_recursive(&paths.skills_dir, &backup_dir.join("beceriler"));
        files_copied += copy_dir_recursive(&paths.notes_dir, &backup_dir.join("notlar"));
        let old_backups_removed = rotate_backup_dirs(&yedekler_dir, 4);
        json!({
            "ok": true,
            "backup_dir": backup_dir.to_string_lossy(),
            "files_copied": files_copied,
            "compressed_zstd": true,
            "total_bytes": total_bytes,
            "old_backups_removed": old_backups_removed
        })
    })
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

        let dst = std::env::temp_dir().join(format!("minus_sys_dst_{}", minus_core::now_ms()));
        assert_eq!(copy_dir_recursive_inner(&tmp, &dst, MAX_FS_WALK_DEPTH + 1), 0);
        assert!(!dst.exists());

        assert_eq!(
            remove_old_files_inner(&tmp, std::time::Duration::from_secs(0), MAX_FS_WALK_DEPTH + 1),
            0
        );
        assert!(sample.exists());

        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&dst);
    }

    #[test]
    fn rotate_and_compress_log_renames_before_compression() {
        let root = std::env::temp_dir().join(format!("minus_sys_rot_{}", minus_core::now_ms()));
        let arsiv = root.join("arsiv");
        std::fs::create_dir_all(&root).unwrap();
        let log_path = root.join("app.log");
        std::fs::write(&log_path, b"line1\nline2\n").unwrap();

        assert!(rotate_and_compress_log(&log_path, &arsiv, "app.log"));
        assert!(!log_path.exists());

        let zsts: Vec<_> = std::fs::read_dir(&arsiv)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".zst"))
            .collect();
        assert_eq!(zsts.len(), 1);

        let leftover_staging: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".rotating."))
            .collect();
        assert!(leftover_staging.is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}

