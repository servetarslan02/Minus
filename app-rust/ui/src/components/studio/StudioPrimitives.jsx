import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Check, Search, Trash2, X } from "lucide-react";
import { Button } from "../ui.jsx";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";

export function Checkbox({ checked, onChange, label }) {
  return (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation();
        onChange(!checked);
      }}
      aria-label={label || "Seç"}
      className={`w-4 h-4 rounded-[5px] border flex items-center justify-center shrink-0 transition cursor-pointer ${
        checked
          ? "bg-[var(--accent)] border-[var(--accent)] text-[var(--accent-fg)]"
          : "bg-[var(--bg-canvas)] border-[var(--border-strong)] hover:border-[var(--accent-text)]"
      }`}
    >
      {checked && <Check className="w-3 h-3 stroke-[3]" />}
    </button>
  );
}

export function BulkBar({ count, total, onSelectAll, onClear, onDelete, busy }) {
  return (
    <AnimatePresence>
      {count > 0 && (
        <motion.div
          initial={{ opacity: 0, y: -6, scale: 0.98 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: -6, scale: 0.98 }}
          transition={SPRING_SNAPPY}
          style={{
            background: "var(--accent-soft)",
            borderColor: "var(--accent-border)",
          }}
          className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-xl border text-xs"
        >
          <div className="flex items-center gap-2.5">
            <span className="font-semibold text-[var(--accent-text)]">{count} öğe seçili</span>
            {count < total && (
              <button
                type="button"
                onClick={onSelectAll}
                className="text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] underline underline-offset-2 cursor-pointer"
              >
                Tümünü seç ({total})
              </button>
            )}
            <button
              type="button"
              onClick={onClear}
              className="text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              Temizle
            </button>
          </div>
          <Button size="xs" variant="danger" disabled={busy} onClick={onDelete} className="!h-8 !rounded-xl shrink-0">
            <Trash2 className="w-3 h-3" />
            {busy ? "Siliniyor…" : `Seçilenleri Sil (${count})`}
          </Button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

export function EmptyState({ icon: Icon = Search, title, desc, action }) {
  return (
    <div className="py-10 px-4 text-center rounded-xl border border-dashed border-[var(--border)] bg-[var(--bg-canvas)]/35 flex flex-col items-center gap-2">
      <div className="w-9 h-9 rounded-xl bg-[var(--bg-hover)] border border-[var(--border-subtle)] flex items-center justify-center text-[var(--text-muted)]">
        <Icon className="w-4 h-4" />
      </div>
      <div className="text-xs font-medium text-[var(--text-secondary)]">{title}</div>
      {desc ? <div className="text-[11px] text-[var(--text-muted)] max-w-xs leading-relaxed">{desc}</div> : null}
      {action ? <div className="mt-1">{action}</div> : null}
    </div>
  );
}

export function SearchInput({ value, onChange, placeholder = "Ara…", className = "" }) {
  return (
    <div
      className={`flex items-center gap-1.5 h-8 px-2.5 rounded-lg bg-[var(--bg-canvas)]/45 border border-[var(--border)] focus-within:border-[var(--accent-border)] transition-colors ${className}`}
    >
      <Search className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
      <input
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        className="w-full bg-transparent text-xs outline-none placeholder:text-[var(--text-muted)]"
      />
      {value && (
        <button
          type="button"
          onClick={() => onChange("")}
          className="text-[var(--text-muted)] hover:text-[var(--text-primary)] transition cursor-pointer shrink-0"
          title="Temizle"
        >
          <X className="w-3 h-3" />
        </button>
      )}
    </div>
  );
}

export function StudioCard({ icon: Icon, iconTone = "text-[var(--accent-text)]", title, subtitle, right, children, className = "" }) {
  return (
    <div className={`surface-card rounded-xl overflow-hidden ${className}`}>
      {(title || right) && (
        <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/25 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            {Icon && (
              <div className="w-6 h-6 rounded-lg bg-[var(--bg-hover)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                <Icon className={`w-3.5 h-3.5 ${iconTone}`} />
              </div>
            )}
            <div className="min-w-0">
              <div className="text-xs font-semibold tracking-tight truncate">{title}</div>
              {subtitle && <div className="text-[10.5px] text-[var(--text-muted)] truncate">{subtitle}</div>}
            </div>
          </div>
          {right && <div className="flex items-center gap-1.5 shrink-0">{right}</div>}
        </div>
      )}
      <div className="p-4">{children}</div>
    </div>
  );
}

export function KpiTile({ icon: Icon, iconTone = "text-[var(--accent-text)]", label, value, sub }) {
  return (
    <div className="surface-card px-3.5 py-2.5 rounded-xl flex items-center justify-between gap-2">
      <div className="min-w-0">
        <div className="text-[10px] font-medium uppercase tracking-wider text-[var(--text-muted)] truncate">
          {label}
        </div>
        <div className="text-base font-mono font-semibold tabular mt-0.5 truncate">{value}</div>
        {sub && <div className="text-[10px] text-[var(--text-muted)] truncate mt-0.5">{sub}</div>}
      </div>
      {Icon && (
        <div className="glass-btn w-8 h-8 rounded-lg flex items-center justify-center shrink-0">
          <Icon className={`w-4 h-4 ${iconTone}`} />
        </div>
      )}
    </div>
  );
}
