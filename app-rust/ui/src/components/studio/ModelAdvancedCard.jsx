import React from "react";
import { motion } from "framer-motion";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";

const STRATA_KV_TYPES = ["int8", "fp16"];
const STRATA_PREFILL_PRESETS = ["1024", "2048", "4096"];
const STRATA_SPEC_PRESETS = ["0", "2", "3"];

export default function ModelAdvancedCard({ modelForm, setModelForm, kvTypes, isStrata = false }) {
  return (
    <motion.div
      initial={{ opacity: 0, height: 0 }}
      animate={{ opacity: 1, height: "auto" }}
      exit={{ opacity: 0, height: 0 }}
      transition={{ duration: 0.18, ease: EASE_OUT_EXPO }}
      className="overflow-hidden border-t border-[var(--border-subtle)]"
    >
      {isStrata ? (
        <div className="p-4 grid grid-cols-1 sm:grid-cols-2 gap-3.5">
          <div className="space-y-1.5">
            <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">
              KV Cache Formatı (--kv)
            </span>
            <div className="grid grid-cols-2 gap-1.5">
              {STRATA_KV_TYPES.map((t) => (
                <button
                  key={t}
                  type="button"
                  onClick={() => setModelForm({ ...modelForm, strata_kv: t })}
                  className={`py-1.5 rounded-lg text-[12px] font-mono border transition cursor-pointer ${
                    (modelForm.strata_kv || "int8") === t
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {t}
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-1.5">
            <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">
              Görsel İşleme (--vision)
            </span>
            <div className="grid grid-cols-2 gap-1.5">
              {[
                { label: "Açık", val: true },
                { label: "Kapalı", val: false },
              ].map((opt) => (
                <button
                  key={opt.label}
                  type="button"
                  onClick={() => setModelForm({ ...modelForm, strata_vision: opt.val })}
                  className={`py-1.5 rounded-lg text-[12px] font-medium border transition cursor-pointer ${
                    Boolean(modelForm.strata_vision) === opt.val
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-1">
            <div className="flex items-center justify-between text-[12.5px]">
              <span className="font-medium text-[var(--text-secondary)]">Expert Cache (--expert-cache)</span>
              <span className="text-[11px] font-mono text-[var(--text-muted)]">auto veya slot</span>
            </div>
            <input
              value={modelForm.strata_expert_cache || ""}
              onChange={(e) => setModelForm({ ...modelForm, strata_expert_cache: e.target.value })}
              placeholder="auto"
              className="w-full ui-input !h-9 !rounded-xl font-mono text-[13px]"
            />
          </div>

          <div className="space-y-1.5">
            <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">
              Prefill Parçası (--prefill)
            </span>
            <div className="grid grid-cols-3 gap-1.5">
              {STRATA_PREFILL_PRESETS.map((p) => (
                <button
                  key={p}
                  type="button"
                  onClick={() => setModelForm({ ...modelForm, strata_prefill: p })}
                  className={`py-1.5 rounded-lg text-[12px] font-mono border transition cursor-pointer ${
                    String(modelForm.strata_prefill || "4096") === p
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {p}
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-1">
            <div className="flex items-center justify-between text-[12.5px]">
              <span className="font-medium text-[var(--text-secondary)]">VRAM Rezerv (MiB)</span>
              <span className="text-[11px] font-mono text-[var(--text-muted)]">--vram-reserve-mib</span>
            </div>
            <input
              value={modelForm.strata_vram_reserve || ""}
              onChange={(e) => setModelForm({ ...modelForm, strata_vram_reserve: e.target.value })}
              placeholder="512"
              className="w-full ui-input !h-9 !rounded-xl font-mono text-[13px]"
            />
          </div>

          <div className="space-y-1">
            <div className="flex items-center justify-between text-[12.5px]">
              <span className="font-medium text-[var(--text-secondary)]">RAM Koruma (GiB)</span>
              <span className="text-[11px] font-mono text-[var(--text-muted)]">SSD paging koruma</span>
            </div>
            <input
              value={modelForm.strata_ram_keep_gib || ""}
              onChange={(e) => setModelForm({ ...modelForm, strata_ram_keep_gib: e.target.value })}
              placeholder="5"
              className="w-full ui-input !h-9 !rounded-xl font-mono text-[13px]"
            />
          </div>

          <div className="space-y-1.5 sm:col-span-2">
            <div className="flex items-center justify-between text-[12.5px]">
              <span className="font-medium text-[var(--text-secondary)]">MTP Speculative Decoding (--spec)</span>
              <span className="text-[11px] font-mono text-[var(--text-muted)]">0 = kapalı · 3 = hızlı</span>
            </div>
            <div className="grid grid-cols-3 gap-1.5">
              {STRATA_SPEC_PRESETS.map((sp) => (
                <button
                  key={sp}
                  type="button"
                  onClick={() => setModelForm({ ...modelForm, strata_spec: sp })}
                  className={`py-1.5 rounded-lg text-[12px] font-mono border transition cursor-pointer ${
                    String(modelForm.strata_spec ?? "3") === sp
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {sp === "0" ? "Kapalı (0)" : `${sp} token`}
                </button>
              ))}
            </div>
          </div>
        </div>
      ) : (
        <div className="p-4 grid grid-cols-1 sm:grid-cols-2 gap-3.5">
          <div className="space-y-1">
            <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">
              GPU Katmanları (n-gpu-layers)
            </span>
            <input
              value={modelForm["n-gpu-layers"] || ""}
              onChange={(e) => setModelForm({ ...modelForm, "n-gpu-layers": e.target.value })}
              placeholder="auto veya 99"
              className="w-full ui-input !h-9 !rounded-xl font-mono text-[13px]"
            />
          </div>
          <div className="space-y-1">
            <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">
              Batch / UBatch Boyutu
            </span>
            <div className="grid grid-cols-2 gap-2">
              <input
                value={modelForm["batch-size"] || ""}
                onChange={(e) => setModelForm({ ...modelForm, "batch-size": e.target.value })}
                placeholder="512"
                className="ui-input !h-9 !rounded-xl font-mono text-[13px]"
              />
              <input
                value={modelForm["ubatch-size"] || ""}
                onChange={(e) => setModelForm({ ...modelForm, "ubatch-size": e.target.value })}
                placeholder="512"
                className="ui-input !h-9 !rounded-xl font-mono text-[13px]"
              />
            </div>
          </div>
          <div className="space-y-1.5">
            <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">
              KV Cache K Tipi
            </span>
            <div className="grid grid-cols-3 gap-1.5">
              {kvTypes.map((t) => (
                <button
                  key={t}
                  type="button"
                  onClick={() => setModelForm({ ...modelForm, "cache-type-k": t })}
                  className={`py-1.5 rounded-lg text-[12px] font-mono border transition cursor-pointer ${
                    modelForm["cache-type-k"] === t
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {t}
                </button>
              ))}
            </div>
          </div>
          <div className="space-y-1.5">
            <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">
              KV Cache V Tipi
            </span>
            <div className="grid grid-cols-3 gap-1.5">
              {kvTypes.map((t) => (
                <button
                  key={t}
                  type="button"
                  onClick={() => setModelForm({ ...modelForm, "cache-type-v": t })}
                  className={`py-1.5 rounded-lg text-[12px] font-mono border transition cursor-pointer ${
                    modelForm["cache-type-v"] === t
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {t}
                </button>
              ))}
            </div>
          </div>
        </div>
      )}
    </motion.div>
  );
}
