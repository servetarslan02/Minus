use super::*;

mod strata_metrics;
use strata_metrics::*;
mod strata_monitor;
use strata_monitor::*;
mod strata_counters;
use strata_counters::*;
mod llama;
use llama::*;

/// Strata'nın kendi `serve/web/app.js` (`contextParts`, satır 820–837) formülünün birebir Rust karşılığı.
pub(super) fn compute_strata_context_fill(m: &Value) -> Option<Value> {
    let live = m.get("live")?;
    let eng = m.get("engine")?;
    let last = m
        .get("requests")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .or_else(|| m.get("last"));

    let ctx = eng.get("max_context").and_then(|v| v.as_u64()).unwrap_or(0);
    if ctx == 0 {
        return None;
    }
    let state_str = live.get("state").and_then(|v| v.as_str()).unwrap_or("idle");
    let mut cached: u64 = 0;
    let mut reading: u64 = 0;
    let mut answer: u64 = 0;

    if state_str == "reading" || state_str == "generating" {
        let p = live.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let reused = live.get("reused").and_then(|v| v.as_u64()).unwrap_or(0);
        cached = reused.min(p);
        if state_str == "generating" {
            reading = p.saturating_sub(cached);
            answer = live.get("generated").and_then(|v| v.as_u64()).unwrap_or(0);
        } else {
            let prompt_read = live.get("prompt_read").and_then(|v| v.as_u64()).unwrap_or(0);
            reading = prompt_read.saturating_sub(cached).min(p.saturating_sub(cached));
        }
    } else if state_str == "idle"
        && let Some(l) = last {
            let eng_gen = eng.get("gen").and_then(|v| v.as_u64());
            let last_gen = l.get("gen").and_then(|v| v.as_u64());
            let same_gen = match (eng_gen, last_gen) {
                (Some(eg), Some(lg)) => eg == lg,
                _ => true,
            };
            if same_gen {
                let lp = l.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                let lo = l.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                cached = lp.saturating_add(lo);
            }
        }

    let used = cached.saturating_add(reading).saturating_add(answer);
    let free = ctx.saturating_sub(used);
    let pct = (((used as f64 / ctx as f64).min(1.0)) * 100.0).round() as u64;
    Some(json!({
        "source": "strata-metrics",
        "state": state_str,
        "max_context": ctx,
        "used": used,
        "pct": pct,
        "cached": cached,
        "reading": reading,
        "answer": answer,
        "free": free
    }))
}

pub(super) async fn api_slots(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let fresh = q.get("fresh").map(|v| v == "1" || v == "true").unwrap_or(false);
    let active_stream_sessions: Vec<String> = state
        .active_streams
        .locked()
        .iter()
        .filter_map(|(sid, job)| {
            let is_done = job.inner.lock().map(|g| g.done).unwrap_or(true);
            if !is_done { Some(sid.clone()) } else { None }
        })
        .collect();
    let (bg_jobs_running, bg_recall_seq, bg_jobs_list) = crate::server::bg_jobs::bg_telemetry_snapshot();
    let strata_port = state.paths.strata_port;
    let llama_port = state.paths.llama_port;
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (strata_up, llama_up, ctx_size) = tokio::task::spawn_blocking(move || {
        let su = port_open(strata_port);
        let lu = port_open(llama_port);
        let ctx = if su {
            read_active_model_from_yaml(&qwen_yaml).2
        } else {
            0
        };
        (su, lu, ctx)
    })
    .await
    .unwrap_or((false, false, 0));
    if strata_up {
        // Her iki kaynağı paralel çek: 18500/metrics gerçek context_fill verir, 47831/api/monitor kabuk yedeğidir.
        let (mon_opt, metrics_opt) = tokio::join!(
            fetch_strata_monitor_json_fresh(&state.http, strata_port, fresh),
            fetch_strata_metrics_json(&state.http, strata_port, fresh),
        );

        // Gerçek Strata motoru (/metrics) yanıt verdiyse birebir Strata Monitor formülüyle dön.
        if let Some(m) = metrics_opt {
            return strata_metrics_slots(m, llama_up, ctx_size, &active_stream_sessions, bg_jobs_running, bg_recall_seq, &bg_jobs_list);
        }

        if let Some(m) = mon_opt {
            return strata_monitor_slots(&state, m, llama_up, ctx_size, strata_port, &active_stream_sessions, bg_jobs_running, bg_recall_seq, &bg_jobs_list).await;
        }

        return strata_counter_slots(&state, llama_up, ctx_size, &active_stream_sessions, bg_jobs_running, bg_recall_seq, &bg_jobs_list);
    }
    if !llama_up {
        return Json(json!({
            "ok": false,
            "llama_running": false,
            "strata_running": false,
            "slots": [],
            "is_processing": false,
            "phase": "idle",
            "n_ctx": 0,
            "n_past": 0,
            "n_prompt_tokens": 0,
            "n_prompt_tokens_cache": 0,
            "n_prompt_tokens_processed": 0,
            "n_decoded": 0,
            "metrics": Value::Null,
            "log_metrics": Value::Null,
            "active_stream_sessions": active_stream_sessions,
            "bg_jobs_running": bg_jobs_running,
            "bg_recall_seq": bg_recall_seq,
            "bg_jobs": bg_jobs_list
        }));
    }
    llama_slots(&state, &active_stream_sessions, bg_jobs_running, bg_recall_seq, &bg_jobs_list).await
}
