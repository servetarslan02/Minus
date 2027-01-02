import { Columns2, X } from 'lucide-react';

// Pencere başlığı.
export function CompareHeader({ onClose }) {
  return (
    <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/60 flex items-center justify-between gap-3 shrink-0">
      <div className="flex items-center gap-3 min-w-0">
        <div className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)] shrink-0">
          <Columns2 className="w-4 h-4" />
        </div>
        <div className="min-w-0">
          <div className="text-[13.5px] font-semibold tracking-[-0.01em] text-[var(--text-primary)] leading-tight truncate">
            Modelleri karşılaştır
          </div>
          <div className="text-[11px] text-[var(--text-muted)] mt-0.5 truncate">
            Aynı soruyu iki modele birden sor, yanıtları yan yana gör
          </div>
        </div>
      </div>
      <button
        type="button"
        onClick={onClose}
        className="w-8 h-8 rounded-xl hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition shrink-0"
        title="Kapat (Esc)"
      >
        <X className="w-4 h-4" />
      </button>
    </div>
  );
}
