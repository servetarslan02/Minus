//! Tur boyunca taşınan değişmez bağlam ve değişen durum.

use super::*;
use super::super::context_prep::Backend;

/// Tur başında belli olan ve tur boyunca değişmeyen değerler.
pub(super) struct TurnCtx {
    pub state_bg: Arc<AppState>,
    pub job_bg: Arc<StreamJob>,
    pub sid_bg: String,
    pub content_bg: String,
    pub active_model: String,
    pub agent_name: String,
    pub web_enabled_bg: bool,
    pub run_request: String,
    pub llm_user_text_bg: String,
    pub backend: Backend,
    pub use_strata: bool,
    pub backend_base: String,
    pub request_model: String,
    pub cloud_provider: Option<minus_agent::cloud::CloudProviderConfig>,
    pub ctx_size: u64,
    pub max_tokens_cfg: Option<u64>,
    pub compaction_trigger: u64,
    pub tools_schema: Value,
    pub tools_tok: u64,
    pub user_msg_persisted_in_db: bool,
    pub p_tok: u64,
    pub is_adaptive_effort: bool,
    pub local_auto: bool,
    pub run_store: GenerationRunStore,
    pub run_id: String,
    pub max_agent_rounds: usize,
    pub review_on: bool,
    pub turn_start: std::time::Instant,
    pub turn_epoch: u64,
}

/// Turun ilerledikçe değişen durumu.
pub(super) struct TurnState {
    pub messages: Vec<Value>,
    pub full_text: String,
    pub final_round_text: String,
    pub full_reasoning: String,
    pub db_tool_history: Vec<Value>,
    pub total_gen_tok: u64,
    pub sent_stopped: bool,
    pub rep_guard: RepetitionGuard,
    pub progress: ProgressGuard,
    pub turn_telem: UsageTelemetry,
    pub sentence_buf: minus_audio::SentenceStreamBuffer,
    pub total_tool_calls: u32,
    pub total_tool_healed: u32,
    pub total_tool_errors: u32,
    pub turn_mutated_paths: Vec<PathBuf>,
    pub turn_tools_used: Vec<String>,
    pub last_tool_name: String,
    pub verification_retries: u32,
    pub files_verified: bool,
    pub display_checked: bool,
    /// Düzelen yanıt `final_round_text` içinde bütündür; `full_text` bozuk hâlini de taşır.
    pub display_mended: bool,
    /// İçeriği görünmediği için geri gönderilen yanıt ve `db_tool_history` içindeki yeri.
    pub returned_draft: Option<(usize, display_check::Draft)>,
    pub effective_effort: String,
    pub sent_effort: String,
    pub completed_rounds: u32,
    pub consecutive_overflow_retries: u8,
    pub text_loop_nudges: u8,
    pub silence_returned: bool,
    /// Motor bağlamın taştığını bildirdiyse sonraki tur, doluluğa bakmadan sıkıştırmayla başlar.
    pub force_compact: Option<&'static str>,
    pub last_persisted_ctx: u64,
    pub prev_cached_ctx: u64,
    pub calibration_ratio: f64,
    pub had_stream_error: bool,
    pub last_stream_error: Option<String>,
    pub last_real_prompt_tok: u64,
    pub last_raw_est_with_tools: u64,
    /// Doluysa araçlar kapatılır ve model bu gerekçeyle son özetini yazar.
    pub forced_finish: Option<String>,
    pub turn_log: self_review::TurnLog,
    pub review: Option<self_review::Review>,
    pub review_changed: Vec<String>,
    pub guard: Option<(review_guard::Guard, Option<review_guard::Watch>)>,
    pub work_noted: bool,
}

/// Bir aşamadan sonra tur döngüsünün ne yapacağı.
pub(super) enum Flow {
    Next,
    Continue,
    Break,
}
