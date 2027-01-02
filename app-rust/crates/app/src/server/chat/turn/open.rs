//! Turun bağlamını hazırlar, başladığını bildirir ve ilk durumunu kurar.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn open(state_bg: Arc<AppState>, job_bg: Arc<StreamJob>, sid_bg: String, req: TurnRequest, turn_start: std::time::Instant, turn_epoch: u64) -> (TurnCtx, TurnState) {
        let TurnRequest { content: content_bg, image_data_url: image_data_url_bg, web_enabled: web_enabled_bg, active_model, ctx_size, reasoning_effort: reasoning_effort_bg, agent_name, .. } = req;
        let push = |b: Bytes| push_sse_event(&job_bg, b);
    let run_request = load_run_request(&state_bg, &sid_bg, &content_bg).await;
    let prep = prepare_chat_context(&state_bg, &sid_bg, &content_bg, &image_data_url_bg, &active_model, web_enabled_bg).await;
    let messages = prep.messages;
    let llm_user_text_bg = prep.llm_user_text;
    let est_tokens = prep.est_tokens;
    let backend = prep.backend;
    let use_strata = backend.use_strata;
    let backend_base = backend.base.clone();
    let request_model = backend.request_model.clone();
    let cloud_provider = backend.cloud_provider.clone();
    let ctx_size = resolve_ctx_size(&state_bg, &backend, ctx_size).await;
    let compaction_pct = read_compaction_threshold_from_yaml(&state_bg.paths.qwen_yaml, &active_model);
    let max_tokens_cfg = match &cloud_provider {
        Some(cloud) => Some(cloud.max_tokens).filter(|&n| n > 0),
        None => read_max_tokens_from_yaml(&state_bg.paths.qwen_yaml, &active_model),
    };
    let compaction_trigger = compaction::trigger_tokens(ctx_size, compaction_pct);
    let tools_schema = builtin_agent_tools_schema();
    let tools_tok = schema_tokens(&tools_schema);
    let engine = engine_label(cloud_provider.as_ref(), use_strata);
    let meta = AgentMeta { engine, model: &request_model, estimated_tokens: est_tokens.saturating_add(tools_tok), ctx_size, max_tokens: max_tokens_cfg, web_enabled: web_enabled_bg };
    push(Bytes::from(minus_core::sse_data(meta.event())));
    push(Bytes::from_static(
        b"data: {\"type\":\"stream_started\"}\n\n",
    ));
    // Kullanıcı mesajını tur başında SQLite'a hemen işle ki akış ortasında durdurma veya
    // uygulama kapanışında yarım kalan iş akışı kaybolmasın.
    let user_msg_persisted_in_db = persist_user_turn(&state_bg, &sid_bg, &content_bg, &llm_user_text_bg, &image_data_url_bg).await;

    let full_text = String::new();
    let final_round_text = String::new();
    let full_reasoning = String::new();
    let db_tool_history: Vec<Value> = Vec::new();
    let total_gen_tok: u64 = 0;
    let sent_stopped = false;
    let p_tok = est_tokens.max(1);

    let rep_guard = RepetitionGuard::new(3);
    let progress = ProgressGuard::default();
    let turn_telem = UsageTelemetry::default();
    let sentence_buf = minus_audio::SentenceStreamBuffer::default();
    let total_tool_calls: u32 = 0;
    let total_tool_healed: u32 = 0;
    let total_tool_errors: u32 = 0;
    let turn_mutated_paths: Vec<PathBuf> = Vec::new();
    let turn_tools_used: Vec<String> = Vec::new();
    let last_tool_name = String::new();
    let verification_retries: u32 = 0;
    let files_verified = true;
    let display_checked = false;
    // Düzelen yanıt `final_round_text` içinde bütündür; `full_text` bozuk hâlini de taşır.
    let display_mended = false;
    // İçeriği görünmediği için geri gönderilen yanıt ve `db_tool_history` içindeki yeri.
    let returned_draft: Option<(usize, display_check::Draft)> = None;
    let (is_adaptive_effort, local_auto, effective_effort, sent_effort) =
        pick_effort(&state_bg, &sid_bg, &content_bg, &active_model, reasoning_effort_bg, cloud_provider.is_none());

    let run_store = GenerationRunStore::new(&state_bg.paths.data_dir);
    let run_id = format!("run_{}_{}", sid_bg, now_ms());
    let completed_rounds: u32 = 0;
    let consecutive_overflow_retries: u8 = 0;
    let text_loop_nudges: u8 = 0;
    let silence_returned = false;
    // Motor bağlamın taştığını bildirdiyse sonraki tur, doluluğa bakmadan sıkıştırmayla başlar.
    let force_compact: Option<&'static str> = None;
    let last_persisted_ctx: u64 = est_tokens;
    let (prev_cached_ctx, calibration_ratio) = load_calibration(&state_bg, &sid_bg).await;
    let had_stream_error = false;
    let last_stream_error: Option<String> = None;
    let last_real_prompt_tok: u64 = 0;
    let last_raw_est_with_tools: u64 = 0;

    // Yerel tek-slotlu motorlarda (Strata / llama.cpp) paralel oturumların birbirinin KV-cache
    // önekini her turda silip ~100k token tam prefill yaptırmasını önlemek için motor bazlı tur kilidi.
    let max_agent_rounds = read_max_iterations_from_yaml(&state_bg.paths.qwen_yaml);
    // Doluysa araçlar kapatılır ve model bu gerekçeyle son özetini yazar.
    let forced_finish: Option<String> = None;
    let review_on = self_review::enabled(&state_bg.paths.data_dir);
    let turn_log = self_review::TurnLog::default();
    let review: Option<self_review::Review> = None;
    let review_changed: Vec<String> = Vec::new();
    let guard: Option<(review_guard::Guard, Option<review_guard::Watch>)> = None;
    let work_noted = self_review::start_note(&state_bg.paths.data_dir, &content_bg).is_some();
        let c = TurnCtx {
            state_bg, job_bg, sid_bg, content_bg, active_model, agent_name, web_enabled_bg, run_request, llm_user_text_bg, backend, use_strata, backend_base, request_model, cloud_provider, ctx_size, max_tokens_cfg, compaction_trigger, tools_schema, user_msg_persisted_in_db, p_tok, is_adaptive_effort, local_auto, run_store, run_id, max_agent_rounds, review_on, turn_start, turn_epoch, tools_tok,
        };
        let s = TurnState {
            messages, full_text, final_round_text, full_reasoning, db_tool_history, total_gen_tok, sent_stopped, rep_guard, progress, turn_telem, sentence_buf, total_tool_calls, total_tool_healed, total_tool_errors, turn_mutated_paths, turn_tools_used, last_tool_name, verification_retries, files_verified, display_checked, display_mended, returned_draft, effective_effort, sent_effort, completed_rounds, consecutive_overflow_retries, text_loop_nudges, silence_returned, force_compact, last_persisted_ctx, prev_cached_ctx, calibration_ratio, had_stream_error, last_stream_error, last_real_prompt_tok, last_raw_est_with_tools, forced_finish, turn_log, review, review_changed, guard, work_noted,
        };
        (c, s)
}

async fn load_run_request(state: &AppState, sid: &str, text: &str) -> String {
    
    {
        let (data_dir, sid, text) = (state.paths.data_dir.clone(), sid.to_string(), text.to_string());
        tokio::task::spawn_blocking(move || {
            let previous = GenerationRunStore::new(&data_dir).load_latest_checkpoint(&sid);
            minus_agent::context::run_request(&text, previous.as_ref())
        })
        .await
        .unwrap_or_default()
    }
}

fn schema_tokens(schema: &Value) -> u64 {
    if schema.as_array().is_some_and(|a| !a.is_empty()) {
        estimate_tokens(&schema.to_string()) as u64
    } else {
        0
    }
}

fn engine_label(cloud: Option<&minus_agent::cloud::CloudProviderConfig>, use_strata: bool) -> String {
    match cloud {
        Some(cp) => format!("cloud-{}", cp.provider),
        None if use_strata => "rust-direct-strata".to_string(),
        None => "rust-direct-llama".to_string(),
    }
}

/// Akışın başında arayüze giden tur bilgisi.
struct AgentMeta<'a> {
    engine: String,
    model: &'a str,
    estimated_tokens: u64,
    ctx_size: u64,
    max_tokens: Option<u64>,
    web_enabled: bool,
}

impl AgentMeta<'_> {
    fn event(&self) -> Value {
        json!({
            "type": "agent_meta",
            "engine": self.engine,
            "model": self.model,
            "estimated_tokens": self.estimated_tokens,
            "ctx_size": self.ctx_size,
            "max_tokens": self.max_tokens,
            "tools_enabled": true,
            "web_enabled": self.web_enabled
        })
    }
}

/// Kullanıcı mesajı tur başında veritabanına yazılır ki akış ortasında durdurma ya da kapanışta kaybolmasın.
async fn persist_user_turn(state: &Arc<AppState>, sid: &str, content: &str, llm_user_text: &str, image_data_url: &str) -> bool {
    let db_path = state.paths.session_db.clone();
    let sid_u = sid.to_string();
    let content_u = content.to_string();
    let llm_user_u = llm_user_text.to_string();
    let image = save_user_image(state, sid, image_data_url);
    tokio::task::spawn_blocking(move || {
        persist_turn_user_message(&db_path, &sid_u, &content_u, &llm_user_u, image.as_deref())
    })
    .await
    .unwrap_or(false)
}

/// Akıl yürütme düzeyi: (uyarlanır mı, yerel uyarlanır mı, etkin düzey, istem metnine yazılan düzey).
/// Yerel motorda düzey istem metninin başındadır; değişirse bütün sohbet baştan okunur. Bu yüzden "auto"
/// metindeki düzeyi sabit tutar, yalnızca düşünme sınırını değiştirir.
fn pick_effort(state_bg: &Arc<AppState>, sid_bg: &str, content_bg: &str, active_model: &str, reasoning_effort_bg: String, local: bool) -> (bool, bool, String, String) {
    let is_adaptive_effort = reasoning_effort_bg == "auto";
    let effective_effort = if is_adaptive_effort {
        let todos_p = session_todos_path(state_bg, Some(sid_bg));
        let open_todos = todos::load_todos(&todos_p)
            .iter()
            .filter(|it| it.get("durum").and_then(|v| v.as_str()) != Some("bitti"))
            .count();
        select_adaptive_effort(content_bg, open_todos).to_string()
    } else {
        reasoning_effort_bg
    };
    let local_auto = is_adaptive_effort && local;
    let sent_effort = if local_auto {
        auto_prompt_effort(context_prep::live_effort(sid_bg).as_deref(), &default_reasoning_effort(state_bg, active_model)).to_string()
    } else {
        effective_effort.clone()
    };
        (is_adaptive_effort, local_auto, effective_effort, sent_effort)
}
