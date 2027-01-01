//! Birleşik çıkarım motoru katmanı (`minus-engine`).

pub mod router;
pub mod telemetry;

pub use router::{AdmissionController, AdmissionPermit, BackendKind, EngineEndpoint, EngineRouter};
pub use telemetry::{attach_stream_usage_option, ProfileStatsStore, TurnStatRecord, UsageTelemetry};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn usage_telemetry_parses_openai_and_llama_timings() {
        let mut t = UsageTelemetry::default();
        t.ingest_chunk(&json!({
            "usage": {
                "prompt_tokens": 1000,
                "completion_tokens": 200,
                "prompt_tokens_details": { "cached_tokens": 900 }
            }
        }));
        assert!((t.cache_hit_pct() - 90.0).abs() < 0.01);

        t.ingest_chunk(&json!({
            "timings": { "cache_n": 920, "prompt_n": 80, "predicted_n": 210, "predicted_per_second": 100.0 }
        }));
        assert!((t.decode_tps - 100.0).abs() < 0.01);
        assert!((t.cache_hit_pct() - 92.0).abs() < 0.01);
    }

    #[test]
    fn profile_stats_store_records_and_summarizes() {
        let tmp = std::env::temp_dir().join(format!("minus_stats_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ProfileStatsStore::new(&tmp);
        store
            .record(&TurnStatRecord {
                session_id: "s1".into(),
                model: "qwen4".into(),
                backend: "strata".into(),
                prompt_tokens: 1000,
                cached_tokens: 880,
                completion_tokens: 150,
                ttft_ms: 95.0,
                decode_tps: 78.5,
                cache_hit_pct: 88.0,
                tool_calls: 2,
                tool_healed: 1,
                tool_errors: 0,
                client: "minus-ui".into(),
            })
            .unwrap();
        assert_eq!(store.summary(10)["by_model"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn admission_controller_signals_preemption() {
        let ac = AdmissionController::new(1);
        let low = ac.acquire_low().await.unwrap();
        let ac2 = ac.clone();
        let h = tokio::spawn(async move { ac2.acquire_high().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(ac.should_preempt_low());
        drop(low);
        let _high = h.await.unwrap();
        assert!(!ac.should_preempt_low());
    }

    #[tokio::test]
    async fn admission_controller_clears_preemption_when_high_waiter_is_cancelled() {
        let ac = AdmissionController::new(1);
        let _low = ac.acquire_low().await.unwrap();
        let ac2 = ac.clone();
        let h = tokio::spawn(async move { ac2.acquire_high().await.unwrap() });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(ac.should_preempt_low());
        h.abort();
        let _ = h.await;
        assert!(
            !ac.should_preempt_low(),
            "iptal edilen high waiter sonrası preempt_low temizlenmeli"
        );
    }
}
