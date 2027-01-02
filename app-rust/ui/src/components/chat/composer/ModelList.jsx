// Mesaj kutusundaki model listesi.
import { useRef, useState } from "react";
import { ArrowDown } from "lucide-react";
import { Badge } from "../../common/ui.jsx";
import ModelBrandIcon from "../../common/ModelBrandIcon.jsx";
import { modelTitle, pickModels } from "../../../utils/engine/pickModels.js";

/** Aramasız açılışta çizilen en çok model; gerisi aramayla bulunur. */
const FIRST_MODELS = 40;

/** Bundan çok model varsa arama kutusu gelir. */
const MANY_MODELS = 6;

/** Model seçme listesi: kullanılan en üstte, dosyası eksik olanlar en altta. */
export function ModelList({ models, activeModel, onPick }) {
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const listRef = useRef(null);
  const total = models.filter((m) => m.kind !== "embedding").length;
  const found = pickModels(models, activeModel, query);
  const shown = found.slice(0, FIRST_MODELS);
  const sel = Math.min(at, shown.length - 1);
  const onKeyDown = (e) => {
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (step && shown.length) {
      e.preventDefault();
      const next = (sel + step + shown.length) % shown.length;
      setAt(next);
      listRef.current?.querySelector(`[data-idx="${next}"]`)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter" && e.target.tagName === "INPUT") {
      e.preventDefault();
      if (shown[sel]) onPick(shown[sel].model);
    }
  };
  return (
    <div onKeyDown={onKeyDown}>
      <div className="px-2.5 py-1.5 text-[11px] font-medium uppercase tracking-wider text-[var(--text-muted)]">Modeller</div>
      {total > MANY_MODELS && (
        <input
          autoFocus
          aria-label="Model ara"
          placeholder={`${total} model içinde ara…`}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setAt(0);
          }}
          className="ui-input w-full h-8 px-2.5 mb-1 rounded-lg text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
        />
      )}
      <div ref={listRef} role="listbox" aria-label="Modeller" className="space-y-0.5">
        {shown.map(({ model: m, active, note, problem }, i) => (
          <button
            key={`${m.id}-${m.path}`}
            type="button"
            role="option"
            aria-selected={active}
            data-idx={i}
            title={modelTitle(m)}
            onMouseMove={() => setAt(i)}
            onFocus={() => setAt(i)}
            onClick={() => onPick(m)}
            className={`w-full text-left px-2.5 py-2 rounded-[9px] flex items-center justify-between gap-2.5 transition cursor-pointer border ${
              active ? "bg-[var(--accent-soft)] border-[var(--accent-border)]" : i === sel ? "border-transparent bg-[var(--bg-hover)]" : "border-transparent"
            }`}
          >
            <div className="flex items-center gap-2.5 min-w-0">
              <ModelBrandIcon name={modelTitle(m)} size={18} />
              <div className="min-w-0">
                <div className="text-[12.5px] font-medium text-[var(--text-primary)] truncate">{modelTitle(m)}</div>
                <div className="text-[11px] font-mono text-[var(--text-muted)] truncate mt-0.5">{problem || note}</div>
              </div>
            </div>
            {problem ? <Badge tone="warn">{m.missing_on_disk ? "Diskte yok" : "Eksik"}</Badge> : active ? <Badge tone="accent">Aktif</Badge> : null}
          </button>
        ))}
        {shown.length === 0 && <p className="px-2.5 py-3 text-[12px] text-[var(--text-muted)]">{total ? `"${query}" adında model yok` : "Henüz model yok"}</p>}
        {found.length > shown.length && <p className="px-2.5 py-2 text-[11.5px] text-[var(--text-muted)]">{found.length - shown.length} model daha var, adını yazarak bul</p>}
      </div>
    </div>
  );
}
