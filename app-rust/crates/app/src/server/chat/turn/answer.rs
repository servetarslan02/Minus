//! Araç çağırmayan yanıtı teslimden önce sınar.

use super::*;

/// `Break` yanıtın teslim edileceğini, `Continue` modelin bir kez daha çalışacağını söyler.
pub(super) async fn deliver(c: &TurnCtx, s: &mut TurnState, round: usize, round_text: String) -> Flow {
let pending_recalls = crate::server::bg_jobs::take_pending_bg_recalls(&c.sid_bg);
if !pending_recalls.is_empty() {
    keep_text(c, &mut s.db_tool_history, &round_text, None).await;
    if !round_text.trim().is_empty() {
        s.messages.push(json!({ "role": "assistant", "content": round_text }));
    }
    for recall_txt in pending_recalls {
        append_user_message_merged(&mut s.messages, &recall_txt);
    }
    return Flow::Continue;
}
// Yalnız düşünüp duran model kullanıcıyı yanıtsız bırakmaz: bir kez geri döner.
let cancelled = c.job_bg.inner.locked().cancelled;
if round_text.trim().is_empty() && !s.silence_returned && !cancelled && s.review.is_none() && s.returned_draft.is_none() && round + 1 < c.max_agent_rounds {
    s.silence_returned = true;
    append_user_message_merged(&mut s.messages, "[SİSTEM]: Son adımında ne araç çağırdın ne de yanıt yazdın. İş bitmediyse gereken aracı çağır; bittiyse sonucu kullanıcıya yaz.");
    return Flow::Continue;
}

    let failed_checks = match verify_written(c, s, &round_text).await {
        Ok(failed) => failed,
        Err(flow) => return flow,
    };
    if matches!(check_display(c, s, round, &round_text).await, Flow::Continue) {
        return Flow::Continue;
    }
    let round_text = mend_draft(c, s, round_text).await;
    if matches!(self_review_step(c, s, round, &round_text, failed_checks).await, Flow::Continue) {
        return Flow::Continue;
    }
    s.final_round_text = round_text;
    Flow::Break
}

/// Turda yazılan dosyaları doğrular; bozuksa geri bildirimle modeli bir daha çalıştırır.
async fn verify_written(c: &TurnCtx, s: &mut TurnState, round_text: &str) -> Result<Vec<String>, Flow> {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
let mut failed_checks: Vec<String> = Vec::new();
// Deterministic Task Verification Gate: tur boyunca yazılan/düzenlenen dosyaları doğrula
if !s.turn_mutated_paths.is_empty() {
    // Yazması başarılı olup artık yerinde olmayan dosyayı sonraki bir adım silmiş ya da taşımıştır.
    let paths_for_verify: Vec<PathBuf> = s.turn_mutated_paths.iter().filter(|p| p.exists()).cloned().collect();
    let job_verify = c.job_bg.clone();
    let report = tokio::task::spawn_blocking(move || {
        // Derleyici sürerken "durdur" basılırsa beklenmez.
        let cancelled = || job_verify.inner.locked().cancelled;
        minus_tools::verifier::verify_turn_artifacts(&paths_for_verify, &cancelled)
    })
    .await
    .unwrap_or_else(|_| minus_tools::verifier::VerificationReport::empty());
    s.files_verified = report.passed;
    if !report.items.is_empty() {
        let ev_v = json!({
            "type": "verification_result",
            "passed": report.passed,
            "checked": report.checked,
            "failed": report.failed,
            "unchecked": report.unchecked,
            "attempt": s.verification_retries + 1,
            "details": report.items,
        });
        push(Bytes::from(minus_core::sse_data(&ev_v)));
        if !report.passed && s.verification_retries < 2 {
            s.verification_retries += 1;
            if c.is_adaptive_effort {
                s.effective_effort = escalate_effort(&s.effective_effort);
                if !c.local_auto {
                    s.sent_effort = s.effective_effort.clone();
                }
            }
            keep_text(c, &mut s.db_tool_history, round_text, None).await;
            if !round_text.trim().is_empty() {
                s.messages.push(json!({ "role": "assistant", "content": round_text }));
            }
            let feedback = report.format_failure_feedback(s.verification_retries, 2);
            append_user_message_merged(&mut s.messages, &feedback);
            return Err(Flow::Continue);
        }
        failed_checks.extend(report.items.iter().filter(|i| !i.ok).map(|i| format!("{}: {}", i.path, i.message)));
    }
}

    Ok(failed_checks)
}

/// Yanıtta gösterilmek istenen dosya görünmeyecekse model bir kez uyarılır.
async fn check_display(c: &TurnCtx, s: &mut TurnState, round: usize, round_text: &str) -> Flow {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
// Yanıtta gösterilmek istenen dosya görünmeyecekse model bir kez uyarılır.
let stopped = c.job_bg.inner.locked().cancelled;
if !s.display_checked && !stopped && round + 1 < c.max_agent_rounds && !round_text.trim().is_empty() {
    s.display_checked = true;
    let (root, sid, text) = (c.state_bg.paths.root.clone(), c.sid_bg.clone(), round_text.to_string());
    let found = tokio::task::spawn_blocking(move || display_check::check(&root, &sid, &text)).await.ok().flatten();
    if let Some(draft) = found {
        let row = s.db_tool_history.len();
        keep_text(c, &mut s.db_tool_history, round_text, None).await;
        if let Some(sentence) = s.sentence_buf.flush() {
            push(Bytes::from(minus_core::sse_data(json!({ "type": "tts_sentence", "sentence": sentence }))));
        }
        s.messages.push(json!({ "role": "assistant", "content": round_text }));
        append_user_message_merged(&mut s.messages, &draft.message);
        s.returned_draft = Some((row, draft));
        return Flow::Continue;
    }
}

    Flow::Next
}

/// Geri gönderilen yanıtın düzeltmesi, denetime bütün hâliyle girer.
async fn mend_draft(c: &TurnCtx, s: &mut TurnState, mut round_text: String) -> String {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
let stopped = c.job_bg.inner.locked().cancelled;
// Düzeltilen yanıt denetime bütün hâliyle girer.
if let Some((row, draft)) = s.returned_draft.take_if(|_| !stopped) {
    s.display_mended = true;
    let asked = json!(draft.message);
    let settled = draft.settle(&c.state_bg, &c.sid_bg, &mut s.db_tool_history, row, &round_text, true).await;
    if let Some(ev) = settled.event {
        push(Bytes::from(minus_core::sse_data(&ev)));
    }
    if let Some(head) = settled.head {
        if let Some(at) = s.messages.iter().rposition(|m| m["role"] == "user" && m["content"] == asked) {
            s.messages.truncate(at.saturating_sub(1));
        }
        round_text = [head.as_str(), round_text.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    }
}

    round_text
}

/// Gerçek iş teslimden önce bir kez denetlenir.
async fn self_review_step(c: &TurnCtx, s: &mut TurnState, round: usize, round_text: &str, failed_checks: Vec<String>) -> Flow {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
let stopped = c.job_bg.inner.locked().cancelled;
let may_go_on = c.review_on && !stopped && round + 1 < c.max_agent_rounds;
// Denetimden sonra "denedim" diyen ama son değişiklikten beri hiçbir şey çalıştırmamış yanıt bir kez geri döner.
if let Some(r) = s.review.as_mut().filter(|r| may_go_on && !r.claim_returned && s.turn_log.claim_is_empty(round_text)) {
    r.claim_returned = true;
    let note = self_review::EMPTY_CLAIM_NOTE;
    keep_text(c, &mut s.db_tool_history, round_text, Some(note)).await;
    s.messages.push(json!({ "role": "assistant", "content": round_text }));
    append_user_message_merged(&mut s.messages, note);
    return Flow::Continue;
}
// Gerçek iş teslimden önce bir kez denetlenir; gerek olup olmadığına turda olanların kaydı karar verir.
if may_go_on && s.review.is_none() {
    let (log, request, answer, st, sid) = (std::mem::take(&mut s.turn_log), c.content_bg.clone(), round_text.to_string(), c.state_bg.clone(), c.sid_bg.clone());
    let planned = tokio::task::spawn_blocking(move || {
        let plan = todos::load_todos(&session_todos_path(&st, Some(&sid)));
        let open = plan.iter().filter(|t| t["durum"] != "bitti").filter_map(|t| t["aciklama"].as_str().map(String::from)).collect::<Vec<_>>();
        let trials = self_review::trial_dir(&st, &sid);
        let mut check = log.plan(&request, &answer, &open, &failed_checks, &trials);
        let guard = check.is_some().then(|| {
            let folder = session_workspace(&st, Some(&sid));
            // Kendi çalışma klasörü olmayan sohbet Minus'un klasöründedir; orada sürekli yazılır, izlenmez.
            let watch = (folder != st.paths.root).then(|| review_guard::Watch::start(&folder, &log.own_files(&folder)));
            (review_guard::Guard::new(trials.clone(), folder), watch)
        });
        let trials = (!trials.exists()).then_some(trials);
        // Kullanıcının aynı adlı bir klasörü varsa içine bir şey konmaz.
        if let (Some((review_level::Level::Thorough, note)), Some(dir)) = (check.as_mut(), trials.as_deref()) {
            let folder = session_workspace(&st, Some(&sid));
            note.push_str(&self_review::prepare_trial(dir, &folder, &log.own_files(&folder)));
        }
        (log, check, trials, guard)
    })
    .await;
    let (log, check, trials, new_guard) = planned.unwrap_or_default();
    (s.turn_log, s.guard) = (log, new_guard);
    if let Some((level, note)) = check {
        s.review = Some(self_review::Review {
            level,
            answer: round_text.to_string(),
            note: note.clone(),
            first_round: round + 1,
            mark: s.turn_log.mark(),
            last_fix_round: round + 1,
            last_fix: s.turn_log.last_fix(),
            tokens_before: s.total_gen_tok,
            row: s.db_tool_history.len(),
            trial_dir: trials,
            claim_returned: false,
            started: std::time::Instant::now(),
        });
        keep_text(c, &mut s.db_tool_history, round_text, Some(&note)).await;
        s.messages.push(json!({ "role": "assistant", "content": round_text }));
        append_user_message_merged(&mut s.messages, &note);
        // Düzeltmeden sonra aynı komutu yeniden çalıştırmak tekrar sayılmaz.
        s.progress.reset_seen();
        s.rep_guard.reset_calls();
        if let Some(sentence) = s.sentence_buf.flush() {
            push(Bytes::from(minus_core::sse_data(json!({ "type": "tts_sentence", "sentence": sentence }))));
        }
        push(Bytes::from(minus_core::sse_data(json!({ "type": "self_review", "phase": "started", "level": level.name() }))));
        return Flow::Continue;
    }
}

    Flow::Next
}
