import { Sparkles, Loader2 } from 'lucide-react';
import { CopyBtn } from '../chat/messages/ChatWidgets.jsx';
import MarkdownBlock from '../markdown/MarkdownBlock.jsx';

// İki modelin yanıtları yan yana.
export function CompareResults({ columns, fastest, theme }) {
  return (
    <div className="flex-1 overflow-y-auto p-5 grid grid-cols-1 md:grid-cols-2 gap-4">
      {columns.length === 0 ? (
        <div className="md:col-span-2 py-14 text-center flex flex-col items-center justify-center gap-2.5">
          <div className="w-11 h-11 rounded-2xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)]">
            <Sparkles className="w-5 h-5" />
          </div>
          <div className="text-[13px] font-medium text-[var(--text-primary)]">
            Karşılaştırmaya hazır
          </div>
          <div className="text-[11.5px] text-[var(--text-muted)] max-w-[420px]">
            Sorunu yazıp Karşılaştır&apos;a bas; iki yanıt burada yan yana görünür.
          </div>
        </div>
      ) : (
        columns.map((r, ri) => (
          <div
            key={r.id}
            data-testid={`compare-card-${r.id}`}
            className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] p-4 flex flex-col gap-3 min-w-0"
          >
            <div className="flex items-center justify-between gap-2 pb-2.5 border-b border-[var(--border-subtle)] text-xs font-mono">
              <span className={`font-semibold truncate ${ri === 0 ? "text-[var(--info-text)]" : "text-[var(--accent-text)]"}`}>
                {r.label}
              </span>
              <span className="flex items-center gap-1.5 shrink-0">
                {r.id === fastest && <span className="px-2 py-0.5 rounded-lg border text-[11px] font-sans font-medium bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]">Daha hızlı</span>}
                {"ok" in r && (
                  <span
                    className={`px-2 py-0.5 rounded-lg border text-[11px] tabular ${
                      r.ok
                        ? "bg-[var(--success-soft)] border-[var(--success-border)] text-[var(--success-text)]"
                        : "bg-[var(--danger-soft)] border-[var(--danger-border)] text-[var(--danger-text)]"
                    }`}
                  >
                    {r.ok ? `${(r.ms / 1000).toLocaleString("tr-TR", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} sn` : "Yanıt yok"}
                  </span>
                )}
                {r.ok && r.text && <CopyBtn text={r.text} />}
              </span>
            </div>
            {!("ok" in r) ? (
              <div className="flex items-center gap-2 text-[12.5px] text-[var(--text-muted)]"><Loader2 className="w-3.5 h-3.5 animate-spin" /> Yanıt bekleniyor</div>
            ) : r.ok ? (
              <div className="text-[13px] leading-relaxed text-[var(--text-primary)] min-w-0">
                <MarkdownBlock content={r.text || "Boş yanıt geldi."} theme={theme} />
              </div>
            ) : (
              <div className="text-xs font-mono text-[var(--danger-text)] whitespace-pre-wrap">{r.error}</div>
            )}
          </div>
        ))
      )}
    </div>
  );
}
