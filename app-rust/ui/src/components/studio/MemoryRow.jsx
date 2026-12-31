import React, { useMemo } from "react";
import { Archive, ArchiveRestore, Check, Copy, Trash2 } from "lucide-react";
import { Badge } from "../ui.jsx";
import { Checkbox } from "./StudioPrimitives.jsx";

function parseKeywords(raw) {
  if (!raw) return [];
  if (Array.isArray(raw)) return raw.map(String).filter(Boolean);
  return String(raw)
    .split(/[,;\s]+/)
    .map((s) => s.trim())
    .filter(Boolean)
    .slice(0, 6);
}

const MemoryRow = React.memo(function MemoryRow({ m, checked, isCopied, onToggle, onCopy, onArchive, onDelete }) {
  const tags = useMemo(() => parseKeywords(m.keywords), [m.keywords]);
  return (
    <div
      className={`cv-row group relative flex items-start gap-3 p-3.5 rounded-xl border transition ${
        checked
          ? "bg-[var(--accent-soft)]/50 border-[var(--accent-border)]"
          : "bg-[var(--bg-canvas)]/70 border-[var(--border)] hover:bg-[var(--bg-elevated)]/70 hover:border-[var(--border-strong)]"
      }`}
    >
      <div
        className={`mt-0.5 shrink-0 transition-opacity ${
          checked ? "opacity-100" : "opacity-0 group-hover:opacity-100 focus-within:opacity-100"
        }`}
      >
        <Checkbox checked={checked} onChange={(val) => onToggle(m.id, val)} />
      </div>

      <div className="min-w-0 flex-1 space-y-1.5">
        <div className="flex flex-wrap items-center gap-1.5">
          <Badge tone="accent">{m.category || "genel"}</Badge>
          {m.workspace ? (
            <span title={m.workspace}>
              <Badge tone="info">
                {String(m.workspace).split(/[\\/]/).filter(Boolean).pop() || m.workspace}
              </Badge>
            </span>
          ) : (
            <Badge tone="neutral">Global</Badge>
          )}
          {typeof m.quality_score === "number" && (
            <span
              data-testid="memory-quality-badge"
              title="Çok sinyalli hafıza kalite puanı (önem + güncellik + erişim)"
              className="inline-flex items-center px-1.5 py-0.5 rounded-md text-[10px] font-mono tabular bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-secondary)]"
            >
              %{Math.round(Math.max(0, Math.min(1, m.quality_score)) * 100)}
            </span>
          )}
          {tags.map((t, i) => (
            <span
              key={`${m.id}-tag-${i}`}
              className="inline-flex items-center px-1.5 py-0.5 rounded-md text-[10px] font-mono bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-muted)]"
            >
              #{t}
            </span>
          ))}
        </div>
        <p className="text-[12.5px] leading-relaxed text-[var(--text-primary)] break-words">
          {m.content}
        </p>
      </div>

      <div className="flex items-center gap-1 shrink-0 opacity-75 group-hover:opacity-100 focus-within:opacity-100 transition">
        <button
          type="button"
          onClick={() => onCopy(m.id, m.content)}
          title="Kopyala"
          className="w-7 h-7 rounded-lg inline-flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
        >
          {isCopied ? (
            <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
          ) : (
            <Copy className="w-3.5 h-3.5" />
          )}
        </button>
        <button
          type="button"
          data-testid="memory-archive-btn"
          onClick={() => onArchive(m.id, m.status === "active")}
          title={m.status === "active" ? "Arşive kaldır" : "Arşivden geri al"}
          className="w-7 h-7 rounded-lg inline-flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
        >
          {m.status === "active" ? <Archive className="w-3.5 h-3.5" /> : <ArchiveRestore className="w-3.5 h-3.5" />}
        </button>
        <button
          type="button"
          onClick={() => onDelete(m.id)}
          title="Kaydı Sil"
          className="w-7 h-7 rounded-lg inline-flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-soft)] transition cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  );
});

export default MemoryRow;
