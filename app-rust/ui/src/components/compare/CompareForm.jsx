import { Loader2, Play } from 'lucide-react';

// Soru ve hedef model seçimi.
export function CompareForm({
  targetA, running, setTargetA, options, targetB, setTargetB, prompt, setPrompt, runCompare, waited,
  cloudProviders, onOpenCloud, error,
}) {
  return (
    <div className="px-5 py-4 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)]/45 space-y-3 shrink-0">
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
        <label className="flex flex-col gap-1.5 min-w-0">
          <span className="text-[12px] font-semibold text-[var(--info-text)]">
            Birinci model
          </span>
          <select
            value={targetA}
            disabled={running}
            onChange={(e) => setTargetA(e.target.value)}
            className="ui-input h-9 px-3 rounded-xl text-[12.5px] text-[var(--text-primary)] focus:outline-none transition"
          >
            {options.map((o) => (
              <option key={o.value} value={o.value}>{o.label}</option>
            ))}
          </select>
        </label>
        <label className="flex flex-col gap-1.5 min-w-0">
          <span className="text-[12px] font-semibold text-[var(--accent-text)]">
            İkinci model
          </span>
          <select
            value={targetB}
            disabled={running}
            onChange={(e) => setTargetB(e.target.value)}
            className="ui-input h-9 px-3 rounded-xl text-[12.5px] text-[var(--text-primary)] focus:outline-none transition"
          >
            {options.map((o) => (
              <option key={o.value} value={o.value}>{o.label}</option>
            ))}
          </select>
        </label>
      </div>
      <div className="flex items-center gap-2.5">
        <input
          type="text"
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              runCompare();
            }
          }}
          placeholder="İkisine de aynı soruyu sor…"
          className="ui-input flex-1 h-10 px-3.5 rounded-xl text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none transition"
          data-testid="compare-prompt-input"
        />
        <button
          type="button"
          disabled={running || !prompt.trim()}
          onClick={runCompare}
          data-testid="compare-run-btn"
          style={{ background: "var(--accent)", color: "var(--accent-fg)" }}
          className="h-10 px-4 rounded-xl hover:brightness-110 text-[12.5px] font-semibold inline-flex items-center gap-1.5 disabled:opacity-40 cursor-pointer shrink-0 transition"
        >
          {running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Play className="w-3.5 h-3.5" />}
          <span>{running ? `Bekleniyor, ${waited} sn` : "Karşılaştır"}</span>
        </button>
      </div>
      {targetA === targetB && (
        <div className="flex flex-wrap items-center justify-between gap-2 text-[12px] text-[var(--text-secondary)] bg-[var(--bg-code)] border border-[var(--border-subtle)] px-3 py-2 rounded-xl">
          <span className="min-w-0 flex-1 basis-60">
            {cloudProviders.length === 0
              ? "Karşılaştıracak ikinci model yok. Aynı anda tek yerel model çalışır; ikincisi için bulut modeli ekle ya da aynı modelin iki yanıtını karşılaştır."
              : "İki tarafta da aynı model seçili, iki ayrı yanıtı karşılaştırılır."}
          </span>
          {cloudProviders.length === 0 && onOpenCloud && (
            <button type="button" onClick={onOpenCloud} className="glass-btn h-8 px-3 rounded-xl text-[12px] font-medium text-[var(--text-primary)] cursor-pointer shrink-0">
              Bulut modeli ekle
            </button>
          )}
        </div>
      )}
      {error && (
        <div role="alert" className="text-[12px] text-[var(--danger-text)] bg-[var(--danger-soft)] border border-[var(--danger-border)] px-3 py-2 rounded-xl">
          {error}
        </div>
      )}
    </div>
  );
}
