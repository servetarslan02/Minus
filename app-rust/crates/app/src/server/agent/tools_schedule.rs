//! Modelin `schedule_task` aracı: Minus'un kendi zamanlayıcısını kullanır, Windows Görev Zamanlayıcı'yı değil.

use minus_core::tool_names as tool;
use super::*;
use crate::v4::system::create_scheduled_task;
use chrono::{Duration as Span, Local, NaiveDateTime, NaiveTime, TimeZone};
use minus_scheduler::{Schedule, ScheduledTask, ScheduledTaskStore};

const USAGE: &str = "create needs name, prompt and one of: in_minutes (number), at (\"YYYY-MM-DD HH:MM\" or \"HH:MM\", local time, runs once), cron (5 fields, repeats). delete, pause, resume and run need id; list needs nothing.";

fn local(ms: i64) -> String {
    Local.timestamp_millis_opt(ms).single().map_or_else(|| "never again".into(), |t| t.format("%Y-%m-%d %H:%M").to_string())
}

/// Modelin verdiği zamanı depodaki ifadeye çevirir.
fn when(args: &Value, now: chrono::DateTime<Local>) -> Result<String, String> {
    let text = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    // Hem ilk tarih hem düzen verildiyse iş yinelenendir.
    if let Some(cron) = text("cron").or_else(|| text("schedule")) {
        return Ok(cron.to_string());
    }
    let minutes = args.get("in_minutes").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
    if let Some(m) = minutes {
        if !(0.0..=5_256_000.0).contains(&m) {
            return Err("Error: in_minutes must be between 0 and 5256000.".into());
        }
        // Dakikanın başında çalışır; "2 dakika sonra" 2 dakikadan önce gelmesin.
        let at = now.timestamp_millis() + (m * 60_000.0) as i64 + 59_999;
        return Schedule::once_at(at).ok_or_else(|| "Error: invalid time.".into());
    }
    if let Some(at) = text("at") {
        let clean = at.replace('T', " ");
        let day = ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S"].iter().find_map(|f| NaiveDateTime::parse_from_str(&clean, f).ok());
        let time = || {
            let t = NaiveTime::parse_from_str(&clean, "%H:%M").ok()?;
            let today = now.date_naive().and_time(t);
            Some(if today > now.naive_local() { today } else { today + Span::days(1) })
        };
        let at = day.or_else(time).ok_or_else(|| format!("Error: could not read at=\"{at}\". Use YYYY-MM-DD HH:MM or HH:MM."))?;
        return Local.from_local_datetime(&at).earliest().and_then(|t| Schedule::once_at(t.timestamp_millis())).ok_or_else(|| "Error: this local time does not exist.".into());
    }
    Err(format!("Error: no time given. {USAGE}"))
}

/// Windows'ta görev açan komut, kullanıcı Windows'u adıyla istemediyse çalıştırılmaz: görev Minus'un ekranında görünmez,
/// kaldırılması da unutulur. Model aynı adımda doğru aracın çağrısını görür.
pub(super) fn windows_task_refusal(tool: &str, args: &Value, request: &str) -> Option<String> {
    if !matches!(tool, tool::POWERSHELL | "shell" | tool::RUN_BACKGROUND_JOB) {
        return None;
    }
    let command = args.get("command").and_then(Value::as_str)?.to_ascii_lowercase();
    let words: Vec<&str> = command.split(|c: char| c.is_whitespace() || "\"';|&(){}".contains(c)).collect();
    let schtasks = words.iter().any(|w| matches!(w.rsplit(['\\', '/']).next(), Some("schtasks" | "schtasks.exe"))) && words.contains(&"/create");
    if !schtasks && !words.iter().any(|w| matches!(*w, "register-scheduledtask" | "register-scheduledjob")) {
        return None;
    }
    let asked = minus_memory::normalize_tr_lower(request);
    if ["windows", "schtasks", "task scheduler", "görev zamanlayici", "gorev zamanlayici", "scheduledtask"].iter().any(|w| asked.contains(w)) {
        return None;
    }
    Some(format!("Not run: Minus has its own scheduler and the user did not ask for Windows Task Scheduler. Call call_expert_tool(tool=\"schedule_task\", args={{action: \"create\", name: \"...\", prompt: \"what to do or say at that time\", in_minutes: 2}}). {USAGE} No script is needed; delete one you wrote only for this."))
}

fn line(t: &ScheduledTask) -> String {
    let next = if t.enabled { format!("next run {}", if t.next_run_ms > 0 { local(t.next_run_ms) } else { "soon".into() }) } else { "paused".into() };
    let last = if t.last_run_ms > 0 { format!(", last run {} ({})", local(t.last_run_ms), t.last_status) } else { String::new() };
    format!("#{} {} [{}] {next}{last}", t.id, t.name, t.schedule)
}

pub(super) fn schedule_task(state: &Arc<AppState>, args: &Value) -> String {
    let store = ScheduledTaskStore::new(&state.paths.data_dir);
    let id = || args.get("id").and_then(|v| v.as_i64().or_else(|| v.as_str()?.trim().trim_start_matches('#').parse().ok())).ok_or_else(|| "Error: id is required; get it with action=list.".to_string());
    let found = |ok: bool, done: &str| if ok { Ok(done.to_string()) } else { Err("Error: no task with this id; get it with action=list.".to_string()) };
    let work = || -> Result<String, String> {
        // Ad ve istem verilip `action` unutulduysa istenen yeni görevdir.
        let action = args.get("action").and_then(Value::as_str).map_or("", str::trim);
        let new_task = action.is_empty() && args.get("id").is_none() && args.get("prompt").is_some() && args.get("name").is_some();
        match if new_task { "create" } else { action } {
            "create" => {
                if args.get("name").and_then(Value::as_str).is_none_or(|n| n.trim().is_empty()) {
                    return Err(format!("Error: name is required. {USAGE}"));
                }
                let id = create_scheduled_task(&state.paths.data_dir, &json!({ "name": args["name"], "prompt": args["prompt"], "schedule": when(args, Local::now())? }))?;
                let task = store.tasks()?.into_iter().find(|t| t.id == id).ok_or("Error: the task was not saved.")?;
                Ok(format!("Saved and verified: {}. Minus runs it itself while it is open (a time missed while closed runs at the next start); the answer appears in a chat named after the task and in Otomasyon. No further check is needed.", line(&task)))
            }
            "list" => {
                let tasks = store.tasks()?;
                Ok(if tasks.is_empty() { "No scheduled tasks.".into() } else { tasks.iter().map(line).collect::<Vec<_>>().join("\n") })
            }
            "delete" => found(store.delete(id()?)?, "Deleted."),
            "pause" => found(store.set_enabled(id()?, false)?, "Paused."),
            "resume" => found(store.set_enabled(id()?, true)?, "Resumed."),
            "run" => {
                let id = id()?;
                tokio::runtime::Handle::try_current().map_err(|e| e.to_string())?.block_on(background::run_task_now(state, id))?;
                Ok("Started. It waits for this chat to finish, then its answer appears in the task's own chat.".into())
            }
            _ => Err(format!("Error: action must be create, list, delete, pause, resume or run. {USAGE}")),
        }
    };
    work().unwrap_or_else(|e| if e.starts_with("Error") { e } else { format!("Error: {e}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_read_the_way_a_person_says_it() {
        let now = Local.with_ymd_and_hms(2027, 1, 1, 15, 20, 30).unwrap();
        let read = |v: Value| when(&v, now);
        assert_eq!(read(json!({ "in_minutes": 2 })).unwrap(), "@2027-01-01T15:23");
        assert_eq!(read(json!({ "in_minutes": "10" })).unwrap(), "@2027-01-01T15:31");
        assert_eq!(read(json!({ "at": "18:00" })).unwrap(), "@2027-01-01T18:00");
        assert_eq!(read(json!({ "at": "09:00" })).unwrap(), "@2027-01-02T09:00");
        assert_eq!(read(json!({ "at": "2027-03-04T09:05" })).unwrap(), "@2027-03-04T09:05");
        assert_eq!(read(json!({ "cron": "0 9 * * 1-5", "at": "2027-01-04 09:00" })).unwrap(), "0 9 * * 1-5");
        assert!(read(json!({})).unwrap_err().contains("in_minutes") && read(json!({ "at": "yarın" })).is_err());
    }

    #[test]
    fn windows_tasks_need_the_users_word() {
        let run = |c: &str, asked: &str| windows_task_refusal("powershell", &json!({ "command": c }), asked).is_some();
        assert!(run("schtasks /Create /TN \"Su\" /SC ONCE", "zamanlanmış görev kur") && run("$t=New-ScheduledTaskTrigger -Once; Register-ScheduledTask -TaskName Su", "hatırlat"));
        assert!(run("C:\\Windows\\System32\\schtasks.exe /create /tn x", "hatırlat"));
        assert!(!run("schtasks /Create /TN x", "Windows Görev Zamanlayıcı'ya ekle") && !run("schtasks /Query", "görevleri göster") && !run("git log", "hatırlat"));
    }

    #[test]
    fn the_model_creates_lists_pauses_and_deletes() {
        let (state, _dir) = crate::server::tests::make_test_state("arac_zaman");
        let run = |v: Value| schedule_task(&state, &v);
        assert!(run(json!({ "action": "list" })).contains("No scheduled"));
        assert!(run(json!({ "action": "create", "name": "su", "in_minutes": 5 })).starts_with("Error"), "işi olmayan görev");
        let made = run(json!({ "action": "create", "name": "su", "prompt": "Su iç de", "in_minutes": 5 }));
        assert!(made.starts_with("Saved") && made.contains("#1 su"), "{made}");
        assert!(run(json!({ "action": "create", "name": "x", "prompt": "y", "at": "2020-01-01 10:00" })).contains("geçti"));
        assert!(run(json!({ "action": "pause", "id": "#1" })) == "Paused." && run(json!({ "action": "list" })).contains("paused"));
        assert!(run(json!({ "action": "delete", "id": 1 })) == "Deleted." && run(json!({ "action": "delete", "id": 1 })).starts_with("Error"));
    }
}
