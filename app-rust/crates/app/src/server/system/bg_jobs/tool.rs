//! Modelin arka plan işi aracı.

use minus_core::tool_names as tool;
use super::*;

pub(super) fn text_arg<'a>(args: &'a Value, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| args.get(name)?.as_str()).map(str::trim).filter(|s| !s.is_empty())
}

pub(super) fn job_arg(args: &Value) -> Result<Arc<BgJob>, String> {
    let id = text_arg(args, &["job_id", "id"]).ok_or("job_id gerekli")?;
    find_job(id).ok_or_else(|| format!("Arka plan işi bulunamadı: {id}"))
}

pub(super) fn start_report(state_arc: Option<&Arc<AppState>>, state: &AppState, sid: Option<&str>, args: &Value) -> Result<Value, String> {
    let job = start_job(state_arc, state, sid, args)?;
    let mut report = first_report(&job, sid);
    report.insert("recall".to_string(), json!(state_arc.is_some() && sid.is_some()));
    if report["ok"] == false { Err(Value::Object(report).to_string()) } else { Ok(Value::Object(report)) }
}

/// Başlatılan işin ilk hâli; hemen hatayla çıkan iş başarısız başlatmadır.
pub(super) fn first_report(job: &BgJob, sid: Option<&str>) -> Map<String, Value> {
    job.first_look();
    let mut report = job.report(sid, RECALL_OUTPUT_CHARS);
    report.insert("ok".to_string(), json!(report["status"] != "failed"));
    report
}

pub(super) fn view_report(sid: Option<&str>, args: &Value) -> Result<Value, String> {
    let job = job_arg(args)?;
    let wait_ms = args.get("wait_ms").and_then(Value::as_u64).unwrap_or(0).min(10_000);
    let tail_chars = args.get("tail_chars").and_then(Value::as_u64).unwrap_or(8000).clamp(500, 32_000) as usize;
    drop(job.finished.wait_timeout_while(locked(&job.state), Duration::from_millis(wait_ms), |s| s.status == Status::Running));
    let mut report = job.report(sid, tail_chars);
    report.insert("ok".to_string(), json!(true));
    Ok(Value::Object(report))
}

pub(super) fn list_report() -> Value {
    let jobs: Vec<Value> = all_jobs()
        .iter()
        .map(|job| {
            let mut s = job.summary();
            s.insert("command".to_string(), json!(truncate_utf8_chars(&job.command, 200)));
            Value::Object(s)
        })
        .collect();
    json!({ "ok": true, "count": jobs.len(), "jobs": jobs })
}

pub(super) fn stop_report(args: &Value) -> Result<Value, String> {
    let job = job_arg(args)?;
    let stopped = job.stop();
    let mut report = json!({ "ok": true, "job_id": job.id, "pid": job.pid, "status": job.summary()["status"] });
    if !stopped {
        report["note"] = json!("İş zaten bitmişti; durdurulacak süreç yok.");
    }
    Ok(report)
}

#[cfg(test)]
pub(in super::super) fn try_exec_bg_job_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    run_bg_job_tool(None, state, None, name, args).map(|result| result.unwrap_or_else(|e| e))
}

/// Arka plan işi araçları; ad bunlardan biri değilse `None`. Hata da modele aynı JSON biçiminde gider.
pub(in super::super) fn run_bg_job_tool(state_arc: Option<&Arc<AppState>>, state: &AppState, sid: Option<&str>, name: &str, args: &Value) -> Option<Result<String, String>> {
    let report = match name {
        tool::RUN_BACKGROUND_JOB => start_report(state_arc, state, sid, args),
        tool::VIEW_BACKGROUND_JOB => view_report(sid, args),
        tool::LIST_BACKGROUND_JOBS => Ok(list_report()),
        tool::STOP_BACKGROUND_JOB | "kill_background_job" => stop_report(args),
        _ => return None,
    };
    Some(report.map(|v| v.to_string()).map_err(|e| if e.starts_with('{') { e } else { minus_core::fail(e).to_string() }))
}
