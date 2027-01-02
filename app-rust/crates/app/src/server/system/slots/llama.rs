//! Slot durumu: llama.cpp.

use super::*;

/// llama.cpp motorunun `/slots` ve `/metrics` uçlarından.
pub(super) async fn llama_slots(state: &AppState, active_stream_sessions: &[String], bg_jobs_running: usize, bg_recall_seq: u64, bg_jobs_list: &[Value]) -> Json<Value> {
    let worker_port = find_llama_worker_port(&state.paths.logs_dir);
    let target_base = match worker_port {
        Some(p) => minus_core::local_url(p),
        None => state.paths.llama_base(),
    };
    let req_slots = state
        .http
        .get(format!("{target_base}/slots"))
        .timeout(Duration::from_millis(800))
        .send();
    let req_metrics = state
        .http
        .get(format!("{target_base}/metrics"))
        .timeout(Duration::from_millis(800))
        .send();
    let (slots_res, metrics_res) = tokio::join!(req_slots, req_metrics);

    let slots = match slots_res {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.unwrap_or(json!([])),
        _ => json!([]),
    };
    let log_metrics = parse_tail_llama_out_log(&state.paths.logs_dir);

    let first_slot = slots.as_array().and_then(|arr| {
        arr.iter()
            .find(|s| s.get("is_processing").and_then(|v| v.as_bool()).unwrap_or(false))
            .or_else(|| {
                arr.iter().max_by_key(|s| {
                    s.get("n_past").and_then(|v| v.as_u64()).unwrap_or(0)
                })
            })
            .or_else(|| arr.first())
    });
    let is_processing = first_slot
        .and_then(|s| s.get("is_processing"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let n_ctx = first_slot
        .and_then(|s| s.get("n_ctx"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_past = first_slot
        .and_then(|s| s.get("n_past"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_prompt_tokens = first_slot
        .and_then(|s| s.get("n_prompt_tokens").or_else(|| s.get("n_prompt_tokens_total")))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_prompt_tokens_cache = first_slot
        .and_then(|s| s.get("n_prompt_tokens_cache"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_prompt_tokens_processed = first_slot
        .and_then(|s| s.get("n_prompt_tokens_processed"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_decoded = decoded_tokens(first_slot, is_processing, &log_metrics);

    let metrics_val = metrics_totals(metrics_res).await;
    Json(json!({
        "ok": true,
        "llama_running": true,
        "worker_port": worker_port,
        "slots": slots,
        "is_processing": is_processing,
        "n_ctx": n_ctx,
        "n_past": n_past,
        "n_prompt_tokens": n_prompt_tokens,
        "n_prompt_tokens_cache": n_prompt_tokens_cache,
        "n_prompt_tokens_processed": n_prompt_tokens_processed,
        "n_decoded": n_decoded,
        "metrics": metrics_val,
        "log_metrics": log_metrics,
        "active_stream_sessions": active_stream_sessions,
        "bg_jobs_running": bg_jobs_running,
        "bg_recall_seq": bg_recall_seq,
        "bg_jobs": bg_jobs_list
    }))
}

fn decoded_tokens(first_slot: Option<&Value>, is_processing: bool, log_metrics: &Value) -> u64 {
    
    first_slot
        .and_then(|s| {
            s.get("n_decoded")
                .and_then(|v| v.as_u64())
                .filter(|&n| n > 0)
                .or_else(|| {
                    s.get("next_token")
                        .and_then(|nt| nt.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|item| item.get("n_decoded"))
                        .and_then(|v| v.as_u64())
                })
        })
        .unwrap_or_else(|| {
            if is_processing {
                log_metrics.get("n_gen").and_then(|v| v.as_u64()).unwrap_or(0)
            } else {
                0
            }
        })
}

/// llama-server sayaçlarının toplamı.
async fn metrics_totals(metrics_res: reqwest::Result<reqwest::Response>) -> Value {
    let metrics_text = metrics_res
        .ok()
        .filter(|r| r.status().is_success());
    let mut metrics_totals: std::collections::HashMap<&'static str, f64> =
        std::collections::HashMap::new();
    if let Some(r) = metrics_text
        && let Ok(txt) = r.text().await {
            for line in txt.lines() {
                let line = line.trim();
                if line.starts_with('#') || line.is_empty() {
                    continue;
                }
                let metric_name = line
                    .split(|c: char| c.is_whitespace() || c == '{')
                    .next()
                    .unwrap_or("");
                for key in [
                    "llamacpp:prompt_tokens_total",
                    "llamacpp:prompt_tokens_cached_total",
                    "llamacpp:prompt_seconds_total",
                    "llamacpp:tokens_predicted_total",
                    "llamacpp:tokens_predicted_seconds_total",
                ] {
                    if metric_name == key
                        && let Some(val_str) = line.split_whitespace().last()
                            && let Ok(v) = val_str.parse::<f64>()
                            && v.is_finite() {
                                let short = key.strip_prefix("llamacpp:").unwrap_or(key);
                                *metrics_totals.entry(short).or_insert(0.0) += v;
                            }
                }
            }
        }
    
    if metrics_totals.is_empty() {
        Value::Null
    } else {
        let mut metrics = Map::new();
        for (k, v) in metrics_totals {
            metrics.insert(k.to_string(), json!(v));
        }
        Value::Object(metrics)
    }
}
