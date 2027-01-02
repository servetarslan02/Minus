//! Modelin istediği araçları denetimden geçirip çalıştırır.

use minus_core::tool_names as tool;
use super::*;

pub(super) async fn run(c: &TurnCtx, s: &mut TurnState, round: usize, round_text: String, mut calls_to_run: Vec<(String, String, Value, Option<String>)>, round_live_ctx: u64) {
if let Some((_, last_name, _, _)) = calls_to_run.last() {
    s.last_tool_name = last_name.clone();
}
for (_, tname, _, _) in &calls_to_run {
    if !s.turn_tools_used.iter().any(|x| x == tname) && s.turn_tools_used.len() < 20 {
        s.turn_tools_used.push(tname.clone());
    }
}
let round_call_snapshot: Vec<(String, String, Value)> = calls_to_run
    .iter()
    .map(|(cid, name, args, _)| (cid.clone(), name.clone(), args.clone()))
    .collect();
let prev_hist_len = s.db_tool_history.len();

    refuse_unsafe(c, s, &mut calls_to_run).await;
let before_tools = if c.review_on {
    let (st, sid, calls) = (c.state_bg.clone(), c.sid_bg.clone(), round_call_snapshot.clone());
    tokio::task::spawn_blocking(move || self_review::look_before(&st, &sid, &calls)).await.unwrap_or_default()
} else {
    Default::default()
};
let ctx_usage_pct = round_live_ctx
    .saturating_mul(100)
    .checked_div(c.ctx_size)
    .unwrap_or(0);
run_round_tools(
    &c.state_bg,
    &c.job_bg,
    &c.sid_bg,
    &c.backend_base,
    &c.request_model,
    c.use_strata,
    c.cloud_provider.as_ref(),
    c.ctx_size,
    ctx_usage_pct,
    c.web_enabled_bg,
    calls_to_run,
    &round_text,
    &mut s.messages,
    &mut s.db_tool_history,
)
.await;
if c.review_on {
    s.turn_log.record(before_tools, &round_call_snapshot, &s.db_tool_history[prev_hist_len..]);
}
if s.db_tool_history.len() == prev_hist_len {
    // Araç başlamadan durduruldu: bu bölümün metni başka hiçbir yerde kalmaz.
    s.final_round_text = round_text.clone();
}

    after_tools(c, s, &round_call_snapshot, prev_hist_len).await;
    note_written(c, s, &round_call_snapshot, prev_hist_len);
if let Some(r) = s.review.as_mut() {
    if s.turn_log.last_fix() > r.last_fix {
        (r.last_fix, r.last_fix_round) = (s.turn_log.last_fix(), round + 1);
    }
    if let Some(reason) = r.limit(round) {
        s.forced_finish.get_or_insert_with(|| reason.to_string());
    }
}
if round + 1 == c.max_agent_rounds {
    s.forced_finish.get_or_insert_with(|| format!("Maksimum araç turu sınırına ({} tur) ulaşıldı", c.max_agent_rounds));
    }
}

/// Denetimin kalkanı ve Windows görevi kuralı çağrıları çalışmadan önce eler.
async fn refuse_unsafe(c: &TurnCtx, s: &mut TurnState, calls_to_run: &mut Vec<(String, String, Value, Option<String>)>) {
// Denetim, kullanıcının öteki dosyalarına ve hesaplarına dokunamaz.
for (_, tool, args, refused) in calls_to_run.iter_mut().filter(|c| c.3.is_none()) {
    *refused = tools_schedule::windows_task_refusal(tool, args, &c.content_bg);
}
if let Some((g, watch)) = s.guard.take() {
    let (log, st, sid, mut calls) = (std::mem::take(&mut s.turn_log), c.state_bg.clone(), c.sid_bg.clone(), calls_to_run.clone());
    let checked = tokio::task::spawn_blocking(move || {
        for (_, tool, args, refused) in calls.iter_mut().filter(|c| c.3.is_none()) {
            *refused = g.check(tool, args, self_review::write_target(&st, &sid, tool, args), &log).err();
        }
        (g, log, calls)
    })
    .await;
    if let Ok((g, log, calls)) = checked {
        (s.guard, s.turn_log, *calls_to_run) = (Some((g, watch)), log, calls);
    }
}
// Kalkan çökerse denetim kalkansız sürmez.
if s.review.is_some() && s.guard.is_none() {
    calls_to_run.iter_mut().for_each(|c| c.3 = Some(format!("{} denetim kalkanı çalışmadı", self_review::REFUSED)));
}

}

/// Sonuçlara bakar: ilerleme, yan etki, proje kuralları, geç deneme notu ve kayıt.
async fn after_tools(c: &TurnCtx, s: &mut TurnState, round_call_snapshot: &[(String, String, Value)], prev_hist_len: usize) {
let verdict = {
    let observed: Vec<ToolObservation<'_>> = s.db_tool_history[prev_hist_len..]
        .iter()
        .filter(|m| m.get("role").and_then(|v| v.as_str()) == Some("tool"))
        .filter_map(|m| {
            let id = m.get("tool_call_id")?.as_str()?;
            let (_, name, args) = round_call_snapshot.iter().find(|(cid, _, _)| cid == id)?;
            Some(ToolObservation {
                name,
                args,
                result: m.get("content")?.as_str()?,
                is_error: m.pointer("/tool_meta/is_error").and_then(|v| v.as_bool()) == Some(true),
            })
        })
        .collect();
    s.progress.observe_round(&observed)
};
match verdict {
    ProgressVerdict::Continue => {}
    // Uyarı, KV-cache öneki bozulmasın diye son araç sonucunun sonuna eklenir (canlı bağlam ve kayıt aynı kalır).
    ProgressVerdict::Nudge(note) => {
        for list in [&mut s.messages, &mut s.db_tool_history] {
            if let Some(m) = list.iter_mut().rev().find(|m| m.get("role").and_then(|v| v.as_str()) == Some("tool"))
                && let Some(Value::String(c)) = m.get_mut("content")
            {
                c.push_str("\n\n");
                c.push_str(&note);
            }
        }
    }
    ProgressVerdict::Stop(reason) => s.forced_finish = Some(reason),
}
// Çalıştırılan program işe ait olmayan bir dosyayı değiştirdiyse model bunu kullanıcıya söyler.
if let Some((_, slot)) = s.guard.as_mut()
    && let Some(mut watch) = slot.take()
{
    let own = s.turn_log.own_files(&session_workspace(&c.state_bg, Some(&c.sid_bg)));
    let (watch, changed) = tokio::task::spawn_blocking(move || { let changed = watch.changed(&own); (watch, changed) }).await.map_or((None, Vec::new()), |(w, c)| (Some(w), c));
    *slot = watch;
    if !changed.is_empty() {
        let note = self_review::side_effect_note(&changed);
        for list in [&mut s.messages, &mut s.db_tool_history] {
            if let Some(Value::String(c)) = list.iter_mut().rev().find(|m| m["role"] == "tool").and_then(|m| m.get_mut("content")) {
                c.push_str(&note);
            }
        }
        s.review_changed.extend(changed);
    }
}
// Model yeni bir projeye girdiyse oranın kuralları ve projeye ait hafıza araç sonucuna eklenir.
let rules = {
    let (st, calls) = (c.state_bg.clone(), round_call_snapshot.to_vec());
    let said = context_prep::headings_in(&s.messages);
    tokio::task::spawn_blocking(move || project_rules::for_calls(&st, &calls, &|line| said.contains(line))).await.unwrap_or_default()
};
if !rules.is_empty() {
    for list in [&mut s.messages, &mut s.db_tool_history] {
        if let Some(Value::String(c)) = list.iter_mut().rev().find(|m| m["role"] == "tool").and_then(|m| m.get_mut("content")) {
            c.push_str(&format!("\n\n{rules}"));
        }
    }
}
// İş, isteğin sözünden anlaşılmayan gerçek bir kod işine dönüştüyse deneme notu bir kez burada verilir.
if c.review_on && !s.work_noted && s.review.is_none() && round_call_snapshot.iter().any(|(_, tool, _)| matches!(tool.as_str(), tool::WRITE_FILE | tool::EDIT_FILE)) {
    let (log, request) = (std::mem::take(&mut s.turn_log), c.content_bg.clone());
    let (log, real) = tokio::task::spawn_blocking(move || { let real = log.is_real_work(&request); (log, real) }).await.unwrap_or_default();
    s.turn_log = log;
    if real {
        s.work_noted = true;
        for list in [&mut s.messages, &mut s.db_tool_history] {
            if let Some(Value::String(c)) = list.iter_mut().rev().find(|m| m["role"] == "tool").and_then(|m| m.get_mut("content")) {
                c.push_str(&format!("\n\n{}", self_review::late_note()));
            }
        }
    }
}
// Her tamamlanan araç turunu anında SQLite'a yaz: kullanıcı durdursa veya Minus'u
// hemen kapatsa bile o ana kadar tamamlanan adımlar sohbet geçmişinde görünür.
if c.user_msg_persisted_in_db && s.db_tool_history.len() > prev_hist_len {
    let db_path = c.state_bg.paths.session_db.clone();
    let sid_t = c.sid_bg.clone();
    let ag_t = c.agent_name.clone();
    let mod_t = c.active_model.clone();
    let new_items = s.db_tool_history[prev_hist_len..].to_vec();
    let _ = tokio::task::spawn_blocking(move || {
        append_turn_tool_items(&db_path, &sid_t, &ag_t, &mod_t, &new_items)
    })
    .await;
}

}

/// Hatasız yazılan ve düzenlenen dosyaları tur sonu doğrulama listesine ekler.
fn note_written(c: &TurnCtx, s: &mut TurnState, round_call_snapshot: &[(String, String, Value)], prev_hist_len: usize) {
// Yalnızca hata vermeden tamamlanan dosya yazma/düzenleme çağrılarını doğrulama listesine ekle
let succeeded_ids: std::collections::HashSet<&str> = s.db_tool_history
    .iter()
    .skip(prev_hist_len)
    .filter(|m| m.get("role").and_then(|v| v.as_str()) == Some("tool"))
    .filter(|m| m.pointer("/tool_meta/is_error").and_then(|v| v.as_bool()) != Some(true))
    .filter_map(|m| m.get("tool_call_id").and_then(|v| v.as_str()))
    .collect();
let succeeded_vals: Vec<Value> = round_call_snapshot
    .iter()
    .filter(|(cid, _, _)| succeeded_ids.contains(cid.as_str()))
    .map(|(_, name, args)| json!({ "name": name, "arguments": args }))
    .collect();
let turn_workspace = session_workspace(&c.state_bg, Some(&c.sid_bg));
let round_mutated = minus_tools::verifier::extract_mutated_paths_from_tool_calls(
    &succeeded_vals,
    &turn_workspace,
);
let sb_dir = session_sandbox_dir(&c.state_bg.paths.root, &c.sid_bg);
for p in round_mutated {
    if p.exists() {
        s.turn_mutated_paths.push(p);
        continue;
    }
    if let (Some(sb), Ok(rel)) = (sb_dir.as_ref(), p.strip_prefix(&turn_workspace)) {
        let real_p = sb.join(sandbox_category_for_file(&rel.to_string_lossy())).join(rel);
        if real_p.is_file() {
            s.turn_mutated_paths.push(real_p);
            continue;
        }
    }
    s.turn_mutated_paths.push(p);
}

}
