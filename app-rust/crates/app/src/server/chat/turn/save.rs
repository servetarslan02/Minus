//! Yanıtı sohbete kaydeder ve akışın bittiğini bildirir.

use super::*;

/// Kaydedilecek ve canlı geçmişe eklenecek metni belirler.
pub(super) async fn settle_text(c: &TurnCtx, s: &mut TurnState) -> (String, String) {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);

let was_cancelled = c.job_bg.inner.locked().cancelled;
let assistant_to_save = if s.db_tool_history.is_empty() && !s.display_mended { s.full_text.clone() } else { std::mem::take(&mut s.final_round_text) };
// Sohbete yazılan son satır: arada araç çalışmadıysa geri gönderilen yanıt da onun başındadır.
let mut saved_text = assistant_to_save.clone();
if let Some((row, draft)) = s.returned_draft.take() {
    let finished = !was_cancelled && !s.had_stream_error && !s.sent_stopped;
    let message = draft.message.clone();
    let settled = draft.settle(&c.state_bg, &c.sid_bg, &mut s.db_tool_history, row, &assistant_to_save, finished).await;
    if let Some(ev) = settled.event {
        push(Bytes::from(minus_core::sse_data(&ev)));
    }
    if let Some(head) = settled.head {
        if assistant_to_save.trim().is_empty() {
            // Karşılıksız kalan uyarı geçmişte kalmaz; geçerli olan ilk yanıttır.
            s.messages.pop_if(|m| m["role"] == "user" && m["content"] == json!(message));
        }
        saved_text = [head.as_str(), assistant_to_save.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    }
}
    (assistant_to_save, saved_text)
}

pub(super) async fn store(c: &TurnCtx, s: &mut TurnState, usage: Usage, mut assistant_to_save: String, mut saved_text: String) {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
let was_cancelled = c.job_bg.inner.locked().cancelled;
// (modele yeniden verilmeyecek baş kısım, denetimin izi kalsın mı)
let mut settle: Option<(usize, bool)> = None;
if let Some(r) = s.review.take() {
    let empty = assistant_to_save.trim().is_empty();
    if empty && s.db_tool_history.len() == r.row + 1 {
        // Hiçbir şey yapamadan duran denetim iz bırakmaz: geçerli olan, kullanıcının gördüğü yanıttır.
        s.db_tool_history.pop();
        s.messages.pop_if(|m| m["role"] == "user" && m["content"] == json!(r.note));
        assistant_to_save = r.answer.clone();
        saved_text = r.answer;
        settle = Some((0, false));
    } else if empty {
        settle = Some((r.answer.len(), true));
        saved_text = r.answer;
    } else {
        assistant_to_save = assistant_to_save.trim_start().to_string();
        // Dosya değiştiyse modelden düzeltilmiş tam yanıt istenir; kısa bir ek verdiyse asıl yanıt yine korunur.
        let replaced = s.turn_log.since(r.mark).1 > 0 && assistant_to_save.len() * 2 >= r.answer.len();
        let head = if replaced { String::new() } else { format!("{}\n\n", r.answer) };
        saved_text = format!("{head}{assistant_to_save}");
        settle = Some((head.len(), true));
    }
}
// Yanıtsız kalan istek, sonraki mesajla birlikte yeniden yapılacak iş gibi okunmasın.
if was_cancelled && saved_text.trim().is_empty() {
    assistant_to_save = "Yanıt kullanıcı tarafından durduruldu.".into();
    saved_text = assistant_to_save.clone();
}
// Episodic Memory: çok adımlı başarılı görevleri 0-LLM maliyetle kaydet; dosyası bozuk kalan iş örnek gösterilmez
if !was_cancelled && !s.had_stream_error && s.total_tool_calls >= 2 && !s.turn_tools_used.is_empty() {
    let ep_db = c.state_bg.paths.memory_db.clone();
    let ep_ws = c.state_bg.paths.root.to_string_lossy().to_string();
    let ep_goal = c.run_request.clone();
    let ep_tools = s.turn_tools_used.clone();
    let ep_lessons: String = saved_text.trim().chars().take(500).collect();
    let verified = s.files_verified;
    tokio::task::spawn_blocking(move || {
        let _ = minus_memory::record_episodic_run(
            &ep_db,
            &ep_ws,
            &ep_goal,
            &ep_tools,
            if verified { "success" } else { "failed" },
            &ep_lessons,
        );
    });
}
// Canlı KV-cache önbelleği: sonraki tur veya yönlendirme (steer) tam bu byte-identical prefix üzerinden devam etsin.
if !assistant_to_save.is_empty() {
    let last_is_same_asst = s.messages
        .last()
        .map(|m| {
            m.get("role").and_then(|v| v.as_str()) == Some("assistant")
                && m.get("content").and_then(|v| v.as_str()) == Some(assistant_to_save.as_str())
        })
        .unwrap_or(false);
    if !last_is_same_asst {
        s.messages.push(json!({ "role": "assistant", "content": assistant_to_save }));
    }
}
let deleted_mid_stream = if was_cancelled {
    let sess_db = c.state_bg.paths.session_db.clone();
    let sid_chk = c.sid_bg.clone();
    let exists = tokio::task::spawn_blocking(move || session_exists_in_db(&sess_db, &sid_chk))
        .await
        .unwrap_or(true);
    !exists
} else {
    false
};
let turn_is_current = is_current_session_turn_epoch(&c.sid_bg, c.turn_epoch) && {
    let map = c.state_bg.active_streams.locked();
    map.get(&c.sid_bg).is_none_or(|cur| Arc::ptr_eq(cur, &c.job_bg))
};
let mut live_history_saved = false;
if !deleted_mid_stream && (!assistant_to_save.is_empty() || !s.full_text.is_empty() || !s.full_reasoning.is_empty() || !s.db_tool_history.is_empty()) {
    let db_path = c.state_bg.paths.session_db.clone();
    let sid_save = c.sid_bg.clone();
    let agent_save = c.agent_name.clone();
    let model_save = c.active_model.clone();
    let content_save = c.content_bg.clone();
    let llm_user_save = c.llm_user_text_bg.clone();
    let tools_save = s.db_tool_history.clone();
    let reasoning_save = s.full_reasoning.clone();
    let asst_save = saved_text;
    let persisted = c.user_msg_persisted_in_db;
    let save_ok = tokio::task::spawn_blocking(move || {
        if persisted {
            let saved = finalize_turn_assistant_message(
                &db_path,
                &sid_save,
                &agent_save,
                &model_save,
                &asst_save,
                &reasoning_save,
                usage.input as i64,
                usage.output as i64,
            );
            if let Some((skip, keep_drafts)) = settle {
                self_review::settle_rows(&db_path, &sid_save, skip, keep_drafts);
            }
            saved
        } else {
            save_direct_turn_to_session_db_with_llm_user(
                &db_path,
                &sid_save,
                &agent_save,
                &model_save,
                &content_save,
                &llm_user_save,
                &tools_save,
                &asst_save,
                &reasoning_save,
                usage.input as i64,
                usage.output as i64,
            )
        }
    })
    .await
    .unwrap_or(false);
    if !save_ok {
        let ev = json!({ "type": "error", "error": "Yanıt sohbete kaydedilemedi; sohbeti yeniden açınca görünmez. Gerekliyse şimdi kopyala." });
        push(Bytes::from(minus_core::sse_data(&ev)));
    }
    if save_ok && !s.had_stream_error && turn_is_current {
        snapshot_session_live_messages(&c.sid_bg, &c.active_model, &s.sent_effort, &s.messages);
        live_history_saved = true;
    }
    if !was_cancelled {
        crate::memory::learn_from_turn(crate::memory::Memory::new(&c.state_bg.paths), c.content_bg.clone());
    }
}
// "Bitti" haberi kayıttan sonra gider: o anda yenilenen ya da kapanan pencere yanıtı kaybetmez.
if !s.sent_stopped {
    push(Bytes::from_static(
        b"data: {\"type\":\"stream_stopped\",\"reason\":\"completed\"}\n\n",
    ));
}
push(Bytes::from_static(b"data: [DONE]\n\n"));
// Yanıt başlamadan durdurulan ya da hatayla biten turun istemi yalnızca veritabanındadır.
if turn_is_current && !live_history_saved {
    invalidate_session_prefix_cache(&c.sid_bg);
}
}
