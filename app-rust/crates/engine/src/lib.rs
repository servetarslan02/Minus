//! Birleşik çıkarım motoru katmanı (`minus-engine`).

pub mod kv_slot;
pub mod offload;
pub mod router;
pub mod telemetry;

pub use kv_slot::{attach_stream_usage_option, kv_slot_filename, restore_llama_kv_slot, save_llama_kv_slot};
pub use offload::{plan_offload, HardwareBudget, MtpConfig, OffloadPlan};
pub use router::{AdmissionController, AdmissionPermit, BackendKind, EngineEndpoint, EngineRouter, RouteDecision, TaskClass};
pub use telemetry::{ProfileStatsStore, TurnStatRecord, UsageTelemetry};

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
    fn offload_planner_reserves_headroom_and_enables_mtp_for_qwen4() {
        let hw = HardwareBudget { vram_total_mib: 24_576, vram_free_mib: 22_000, ram_free_mib: 32_768, cpu_cores: 16 };
        let plan = plan_offload("Qwen4-35B-A3B-UD-IQ3_S", 14_000, &hw);
        assert_eq!(plan.model_family, "qwen4");
        assert!(plan.mtp.enabled);
        assert_eq!(plan.threads, 12);
    }

    #[test]
    fn profile_stats_store_records_and_summarizes() {
        let tmp = std::env::temp_dir().join(format!("jarvis_stats_{}", std::process::id()));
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
                client: "jarvis-ui".into(),
            })
            .unwrap();
        assert_eq!(store.summary(10)["by_model"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn kv_slot_filename_sanitizes_path_traversal() {
        let f = kv_slot_filename("../bad/id:1");
        assert!(f.starts_with("slot____bad_id_1_") && f.ends_with(".bin"));
        // Farklı session_id'ler aynı temizlenmiş öneke düşse bile hash sayesinde çakışmamalı
        assert_ne!(kv_slot_filename("a/b"), kv_slot_filename("a:b"));
        let long_a = format!("{}A", "x".repeat(64));
        let long_b = format!("{}B", "x".repeat(64));
        assert_ne!(kv_slot_filename(&long_a), kv_slot_filename(&long_b));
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

    #[test]
    fn offload_planner_handles_cpu_only_and_oom_warning_and_kv_slot_default() {
        let cpu_hw = HardwareBudget {
            vram_total_mib: 0,
            vram_free_mib: 0,
            ram_free_mib: 8_192,
            cpu_cores: 8,
        };
        let plan = plan_offload("Qwen4-35B-A3B", 20_000, &cpu_hw);
        assert_eq!(plan.n_gpu_layers, "0");
        assert!(!plan.flash_attn);
        assert_eq!(plan.driver_headroom_mib, 0);
        assert!(
            plan.notes.iter().any(|n| n.contains("CPU-only")),
            "CPU-only notu eksik: {:?}",
            plan.notes
        );
        assert!(
            plan.notes.iter().any(|n| n.contains("Bellek uyarısı")),
            "OOM bellek uyarısı eksik: {:?}",
            plan.notes
        );

        assert_eq!(kv_slot_filename(""), "slot_default.bin");
        assert_eq!(kv_slot_filename("   "), "slot_default.bin");
        assert_eq!(kv_slot_filename("...///"), "slot_default.bin");
        let s1 = kv_slot_filename("sess-1");
        assert!(s1.starts_with("slot_sess-1_") && s1.ends_with(".bin"));
    }
}
