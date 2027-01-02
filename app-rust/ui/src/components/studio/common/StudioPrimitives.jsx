import React, { createContext, useContext } from "react";
import { createPortal } from "react-dom";
import { Check, Search, Trash2, X } from "lucide-react";
import { Button } from "../../common/ui.jsx";

/** Sayfa başlığının sağındaki düğme yeri; sayfalar `PageActions` ile doldurur. */
export const ActionSlot = createContext(null);
export function PageActions({ children }) {
  const slot = useContext(ActionSlot);
  return slot ? createPortal(children, slot) : null;
}

export function Checkbox({ checked, onChange, label }) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={Boolean(checked)}
      aria-label={label || "Seç"}
      className="st-check"
      onClick={(e) => {
        e.stopPropagation();
        onChange(!checked);
      }}
    >
      {checked && <Check className="w-3 h-3 stroke-[3]" />}
    </button>
  );
}

export function BulkBar({ count, total, onSelectAll, onClear, onDelete, busy }) {
  if (!count) return null;
  return (
    <div className="st-bulk">
      <b>{count} seçili</b>
      {count < total && <button type="button" className="st-link" onClick={onSelectAll}>Tümünü seç ({total})</button>}
      <button type="button" className="st-link" onClick={onClear}>Seçimi bırak</button>
      <Button size="sm" variant="danger" disabled={busy} onClick={onDelete} className="ml-auto">
        <Trash2 className="w-3.5 h-3.5" />
        {busy ? "Siliniyor…" : "Seçilenleri sil"}
      </Button>
    </div>
  );
}

/** Sayfanın bir bölümü: çerçevesiz, başlığıyla ve boşluğuyla ayrılır. */
export function Section({ title, desc, count, right, className = "", children, ...rest }) {
  return (
    <section {...rest} className={`st-sec ${className}`}>
      {(title || right) && (
        <header>
          <div className="min-w-0">
            <h3>{title}{count !== undefined && <span>{count}</span>}</h3>
            {desc && <p>{desc}</p>}
          </div>
          {right && <div className="st-acts">{right}</div>}
        </header>
      )}
      {children}
    </section>
  );
}

/** Altı çizgili sekmeler. */
export function Tabs({ value, onChange, options, label }) {
  return (
    <div role="tablist" aria-label={label} className="st-tabs">
      {options.map((o) => (
        <button key={o.value} type="button" role="tab" aria-selected={value === o.value} onClick={() => onChange(o.value)}>
          {o.label}
          {o.count !== undefined && <span>{o.count}</span>}
        </button>
      ))}
    </div>
  );
}

/** Liste satırı: solda yazı, sağda düğmeler. `onClick` verilirse satırın yazısı tıklanır. */
export function Row({ lead, title, meta, desc, right, onClick, active = false, className = "", children, ...rest }) {
  const Body = onClick ? "button" : "div";
  return (
    <div {...rest} data-active={active || undefined} className={`st-row ${className}`}>
      <div className="st-row-main">
        {lead}
        <Body className="st-row-text" {...(onClick ? { type: "button", onClick } : {})}>
          <strong>{title}</strong>
          {desc && <span className="st-row-desc">{desc}</span>}
          {meta && <small>{meta}</small>}
        </Body>
        {right && <div className="st-acts">{right}</div>}
      </div>
      {children}
    </div>
  );
}

/** Yalnız simgeli düğme. */
export function IconButton({ label, icon: Icon, danger = false, busy = false, className = "", ...rest }) {
  return (
    <button type="button" title={label} aria-label={label} className={`st-icon ${danger ? "is-danger" : ""} ${className}`} {...rest}>
      <Icon className={`w-4 h-4 ${busy ? "animate-spin" : ""}`} aria-hidden="true" />
    </button>
  );
}

/** Kutu + etiket + açıklama. */
export function Field({ label, hint, className = "", children }) {
  return (
    <label className={`st-field ${className}`}>
      <span>{label}</span>
      {children}
      {hint && <small>{hint}</small>}
    </label>
  );
}

/** Yan yana sayılar. */
export function StatRow({ items }) {
  return (
    <dl className="st-stats">
      {items.map(([label, value]) => (
        <div key={label}>
          <dd>{value}</dd>
          <dt>{label}</dt>
        </div>
      ))}
    </dl>
  );
}

export function Nothing({ children }) {
  return <p className="st-nothing">{children}</p>;
}

export function EmptyState({ icon: Icon = Search, title, desc, action }) {
  return (
    <div className="st-empty">
      <Icon aria-hidden="true" />
      <strong>{title}</strong>
      {desc && <p>{desc}</p>}
      {action}
    </div>
  );
}

export function SearchInput({ value, onChange, placeholder = "Ara…", className = "", ...rest }) {
  return (
    <div className={`st-search ${className}`}>
      <Search className="w-4 h-4" aria-hidden="true" />
      <input value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} aria-label={placeholder} {...rest} />
      {value && (
        <button type="button" onClick={() => onChange("")} title="Temizle" aria-label="Temizle">
          <X className="w-3.5 h-3.5" />
        </button>
      )}
    </div>
  );
}

/** Durum yazısı: renkli nokta ve kısa söz. Ton: on, warn, bad, off. */
export function Tag({ tone = "off", children, ...rest }) {
  return <span {...rest} className="st-tag" data-tone={tone}>{children}</span>;
}
