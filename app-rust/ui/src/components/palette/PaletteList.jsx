import React from 'react';
import { ArrowRight } from 'lucide-react';

// Eşleşen komutların listesi.
export function PaletteList({ listRef, actions, selIdx, setSelIdx, execute }) {
  return (
    <div ref={listRef} className="max-h-[420px] overflow-y-auto p-2 space-y-0.5">
      {actions.length === 0 ? (
        <div className="py-12 text-center text-xs text-[var(--text-muted)]">
          Eşleşen öğe bulunamadı.
        </div>
      ) : (
        actions.map((it, idx) => {
          const Icon = it.icon;
          const active = idx === Math.min(selIdx, actions.length - 1);
          const showGroup = idx === 0 || actions[idx - 1].group !== it.group;
          return (
            <React.Fragment key={it.id}>
              {showGroup && (
                <div
                  className={`px-2 ${
                    idx === 0 ? "pt-1" : "pt-3"
                  } pb-1 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--text-muted)]`}
                >
                  {it.group}
                </div>
              )}
              <button
                data-cmdp-idx={idx}
                type="button"
                onMouseEnter={() => setSelIdx(idx)}
                onClick={() => execute(it)}
                className={`w-full flex items-center justify-between gap-3 px-2 py-2 rounded-xl text-left transition cursor-pointer ${
                  active
                    ? "glass-btn-accent text-[var(--text-primary)]"
                    : "border border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                }`}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  <Icon className={`w-4 h-4 shrink-0 ${active ? "text-[var(--accent-text)]" : "text-[var(--text-muted)]"}`} />
                  <span className="text-[12.5px] font-medium truncate">{it.label}</span>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  {it.meta && (
                    <span className="text-[11px] font-mono tabular text-[var(--text-muted)] truncate max-w-[160px] px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)]">
                      {it.meta}
                    </span>
                  )}
                  <ArrowRight
                    className={`w-3.5 h-3.5 text-[var(--accent-text)] transition-opacity duration-150 shrink-0 ${
                      active ? "opacity-100" : "opacity-0"
                    }`}
                  />
                </div>
              </button>
            </React.Fragment>
          );
        })
      )}
    </div>
  );
}
