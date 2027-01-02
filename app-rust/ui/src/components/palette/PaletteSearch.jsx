import { Search, X } from 'lucide-react';

// Arama kutusu ve klavye ile gezinme.
export function PaletteSearch({ inputRef, query, setQuery, onClose, actions, navByKeyRef, setSelIdx, execute, selIdx }) {
  return (
    <div className="h-[52px] flex items-center gap-3 px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/40">
      <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)] shrink-0">
        <Search className="w-4 h-4" />
      </span>
      <input
        ref={inputRef}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            onClose?.();
          } else if (e.key === "ArrowDown" && actions.length) {
            e.preventDefault();
            navByKeyRef.current = true;
            setSelIdx((i) => (i + 1) % actions.length);
          } else if (e.key === "ArrowUp" && actions.length) {
            e.preventDefault();
            navByKeyRef.current = true;
            setSelIdx((i) => (i - 1 + actions.length) % actions.length);
          } else if (e.key === "Enter" && actions.length) {
            e.preventDefault();
            execute(actions[Math.min(selIdx, actions.length - 1)]);
          }
        }}
        placeholder="Sohbet, model, ayar, @beceri veya komut ara…"
        className="flex-1 min-w-0 bg-transparent text-[13.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] !outline-none"
      />
      <button
        type="button"
        onClick={onClose}
        className="glass-btn w-8 h-8 rounded-xl flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0"
        title="Kapat (Esc)"
      >
        <X className="w-4 h-4" />
      </button>
    </div>
  );
}
