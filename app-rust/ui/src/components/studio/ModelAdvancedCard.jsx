import React from "react";
import { motion } from "framer-motion";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";

export default function ModelAdvancedCard({ modelForm, setModelForm, kvTypes }) {
  return (
    <motion.div
      initial={{ opacity: 0, height: 0 }}
      animate={{ opacity: 1, height: "auto" }}
      exit={{ opacity: 0, height: 0 }}
      transition={{ duration: 0.18, ease: EASE_OUT_EXPO }}
      className="overflow-hidden border-t border-[var(--border-subtle)]"
    >
      <div className="p-4 grid grid-cols-1 sm:grid-cols-2 gap-3.5">
        <div className="space-y-1">
          <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">
            GPU Katmanları (n-gpu-layers)
          </span>
          <input
            value={modelForm["n-gpu-layers"] || ""}
            onChange={(e) => setModelForm({ ...modelForm, "n-gpu-layers": e.target.value })}
            placeholder="auto veya 99"
            className="w-full ui-input font-mono text-[13px]"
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
              className="ui-input font-mono text-[13px]"
            />
            <input
              value={modelForm["ubatch-size"] || ""}
              onChange={(e) => setModelForm({ ...modelForm, "ubatch-size": e.target.value })}
              placeholder="512"
              className="ui-input font-mono text-[13px]"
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
    </motion.div>
  );
}
