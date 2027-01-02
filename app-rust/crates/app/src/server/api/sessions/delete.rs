//! Sohbeti ve ona bağlı kayıtları siler.

use super::*;

pub(in super::super) fn cleanup_session_generation_runs(data_dir: &Path, sid: &str) {
    let db_path = data_dir.join("veri").join("chat_generation_runs.db");
    if !db_path.exists() {
        return;
    }
    let _ = with_db_write(&db_path, |conn| {
        let _ = conn.execute("DELETE FROM prompt_queue WHERE session_id = ?1", params![sid]);
        let _ = conn.execute("DELETE FROM run_checkpoints WHERE session_id = ?1", params![sid]);
        Ok(())
    });
}

pub(in super::super) fn session_exists_in_db(db_path: &Path, sid: &str) -> bool {
    if !db_path.exists() || sid.trim().is_empty() {
        return false;
    }
    let Ok(conn) = open_sqlite_ro(db_path) else {
        return false;
    };
    conn.query_row(
        "SELECT 1 FROM sessions WHERE id = ?1 LIMIT 1",
        params![sid],
        |_| Ok(()),
    )
    .is_ok()
}

pub(in super::super) async fn api_delete_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if is_session_compacting(&sid) {
        return crate::server::api_error(StatusCode::CONFLICT, "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin.");
    }
    // Aktif akış varsa hemen iptal et ve kapanmasını bekle ki arka plan görevi silinen oturumu yeniden oluşturmasın.
    let active_job = state
        .active_streams
        .locked()
        .get(&sid)
        .cloned();
    if !stop_stream_and_wait(active_job).await {
        return crate::server::api_error(StatusCode::CONFLICT, "Aktif akış durdurulurken zaman aşımı oluştu; birkaç saniye sonra tekrar deneyin.");
    }
    let delete_files = q
        .get("delete_files")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    // Önce DB'den transaction ile sil; DB hatasında dosya/metrik silme (hayalet oturum önlemi).
    if state.paths.session_db.exists() {
        let db_path = state.paths.session_db.clone();
        let sid_db = sid.clone();
        let db_res = tokio::task::spawn_blocking(move || delete_session_from_db(&db_path, &sid_db))
            .await
            .map_err(|e| format!("Veritabanı silme görevi başarısız: {e}"))
            .and_then(|r| r);
        if let Err(err) = db_res {
            return crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, err);
        }
    }
    chat::invalidate_session_prefix_cache(&sid);
    crate::server::bg_jobs::clear_pending_bg_recalls(&sid);
    {
        // Silinen sohbet belge aramasında da bulunmamalı.
        let (data_dir, doc) = (state.paths.data_dir.clone(), minus_rag::conversation_path(&sid));
        let _ = tokio::task::spawn_blocking(move || RagStore::new(&data_dir).forget(&doc)).await;
    }
    {
        let _g = state.metrics_lock.locked();
        let mut m = load_web_metrics(&state.paths.web_metrics_json);
        if m.remove(&sid).is_some() {
            save_web_metrics(&state.paths.web_metrics_json, &m);
        }
    }
    cleanup_session_generation_runs(&state.paths.data_dir, &sid);
    forget_session_summaries(&state.paths, std::slice::from_ref(&sid));
    // Oturuma ait yapılacaklar dosyası varsa temizle (genel todos.json'a dokunma).
    if !sid.trim().is_empty() {
        let todos_p = session_todos_path(&state, Some(&sid));
        if todos_p != state.paths.todos_json {
            let _ = fs::remove_file(&todos_p);
        }
    }
    let mut deleted_files = false;
    let mut delete_files_error: Option<String> = None;
    if delete_files {
        let root = state.paths.root.clone();
        let sid_clone = sid.clone();
        match tokio::task::spawn_blocking(move || remove_session_sandbox_dir(&root, &sid_clone)).await {
            Ok(Ok(removed)) => deleted_files = removed,
            Ok(Err(err)) => delete_files_error = Some(err),
            Err(err) => delete_files_error = Some(format!("Klasör silme görevi başarısız: {err}")),
        }
    } else if let Some(dir) = session_sandbox_dir(&state.paths.root, &sid) {
        // Dosyaları koru, ancak klasör ağacı tamamen boşsa (0 dosya) yetim bırakma.
        let root = state.paths.root.clone();
        let sid_clone = sid.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if dir.is_dir() && dir_stats_recursive(&dir).0 == 0 {
                let _ = remove_session_sandbox_dir(&root, &sid_clone);
            }
        })
        .await;
    }
    let mut payload = json!({
        "ok": true,
        "deleted_files": deleted_files
    });
    if let Some(err) = delete_files_error {
        payload["delete_files_error"] = Value::String(err);
    }
    Json(payload).into_response()
}

/// Süren akışı iptal edip kapanmasını bekler; zaman aşımında `false`.
async fn stop_stream_and_wait(active_job: Option<std::sync::Arc<crate::server::StreamJob>>) -> bool {
    if let Some(job) = active_job {
        job.inner.locked().cancelled = true;
        job.notify.notify_waiters();
        let wait_res = tokio::time::timeout(Duration::from_millis(2500), async {
            loop {
                let notified = job.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if job.inner.locked().done {
                    break;
                }
                notified.await;
            }
        })
        .await;
        if wait_res.is_err() {
            return false;
        }
    }
    true
}

/// Silinen sohbetlerin hafızadaki özetleri de gider; yoksa model artık olmayan sohbeti hatırlar.
pub(in super::super) fn forget_session_summaries(paths: &AppPaths, ids: &[String]) {
    if let Err(e) = minus_memory::forget_session_episodes(&paths.memory_db, ids) {
        eprintln!("[minus] silinen sohbetin özeti hafızadan kaldırılamadı: {e}");
    }
}

pub(super) fn delete_session_from_db(db_path: &Path, sid: &str) -> Result<(), String> {
    with_db_write(db_path, |conn| {
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM session_items WHERE session_id = ?1", params![sid])?;
        tx.execute("DELETE FROM sessions WHERE id = ?1", params![sid])?;
        minus_memory::compactions::delete_compactions(&tx, sid)?;
        tx.commit()?;
        Ok(())
    })
}
