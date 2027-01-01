import React, { useRef, useState } from "react";
import { Check, ChevronDown, Search, SlidersHorizontal } from "lucide-react";
import ModelBrandIcon from "../ModelBrandIcon.jsx";
import Pop from "../Popover.jsx";
import { activeTitle, modelTitle, pickModels } from "../../utils/pickModels.js";

/** Aramasız açılışta çizilen en çok model; gerisi aramayla bulunur. */
const FIRST = 40;
/** Bundan çok model varsa arama kutusu gelir. */
const MANY = 6;

function ModelList({ models, activeModel, onPick, onSettings }) {
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const listRef = useRef(null);
  const found = pickModels(models, activeModel, query);
  const shown = found.slice(0, FIRST);
  const total = models.filter((m) => m.kind !== "embedding").length;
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
      {total > MANY && (
        <label className="pop-search">
          <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <input autoFocus role="combobox" aria-expanded="true" aria-controls="model-picker-list" aria-activedescendant={shown.length ? `model-picker-${sel}` : undefined} aria-label="Model ara" placeholder={`${total} model içinde ara`} value={query} onChange={(e) => { setQuery(e.target.value); setAt(0); }} />
        </label>
      )}
      <div ref={listRef} id="model-picker-list" role="listbox" aria-label="Modeller" className="pop-list">
        {shown.map(({ model: m, active, note, problem }, i) => (
          <button key={`${m.id}-${m.path}`} id={`model-picker-${i}`} data-idx={i} type="button" role="option" aria-selected={active} data-at={i === sel || undefined} className="pop-item" title={modelTitle(m)} onMouseMove={() => setAt(i)} onFocus={() => setAt(i)} onClick={() => onPick(m)}>
            <ModelBrandIcon name={modelTitle(m)} size={18} />
            <span className="pop-text">
              {modelTitle(m)}
              <small data-tone={problem ? "warn" : undefined}>{problem || note}</small>
            </span>
            {active && <Check className="w-4 h-4 shrink-0 text-[var(--live-text)]" aria-label="Kullanılıyor" />}
          </button>
        ))}
        {shown.length === 0 && <p className="pop-empty">{total ? `"${query}" adında model yok` : "Henüz model yok"}</p>}
        {found.length > shown.length && <p className="pop-empty">{found.length - shown.length} model daha var, adını yazarak bul</p>}
      </div>
      <button type="button" className="pop-item pop-foot" onClick={onSettings}>
        <SlidersHorizontal className="w-4 h-4 shrink-0" aria-hidden="true" />
        <span className="pop-text">Model ayarları</span>
      </button>
    </div>
  );
}

/** Mesaj kutusundaki model seçimi. */
export default function ModelPicker({ activeModel, models = [], onActivate, onOpen, onSettings }) {
  const name = activeTitle(models, activeModel);
  return (
    <Pop
      label="Model seç"
      side="top"
      align="start"
      className="pop-models"
      testId="composer-model-popover"
      onOpen={onOpen}
      trigger={
        <button type="button" data-testid="composer-model-btn" title="Model seç" className="dock-btn min-w-0">
          <ModelBrandIcon name={name} size={16} />
          <span className="truncate max-w-[210px]">{name || "Model seç"}</span>
          <ChevronDown className="w-3.5 h-3.5 shrink-0 opacity-70" aria-hidden="true" />
        </button>
      }
    >
      {(close) => (
        <ModelList
          models={models}
          activeModel={activeModel}
          onPick={(m) => {
            close();
            onActivate?.(m);
          }}
          onSettings={() => {
            close();
            onSettings?.();
          }}
        />
      )}
    </Pop>
  );
}
