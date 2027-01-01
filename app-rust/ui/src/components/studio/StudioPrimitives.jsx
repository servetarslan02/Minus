import React from "react";
import { Check, Search, X } from "lucide-react";
import { Button } from "../ui.jsx";

export function Checkbox({ checked, onChange, label }) {
  return (
    <button type="button" role="checkbox" aria-checked={Boolean(checked)} aria-label={label || "Seç"} className="ui-check" onClick={(e) => { e.stopPropagation(); onChange(!checked); }}>
      {checked && <Check className="w-3 h-3 stroke-[3]" aria-hidden="true" />}
    </button>
  );
}

export function BulkBar({ count, total, onSelectAll, onClear, onDelete, busy }) {
  if (!count) return null;
  return (
    <div className="set-notice shrink-0" role="status">
      <strong className="font-medium text-[var(--text-primary)]">{count} seçili</strong>
      {count < total && <Button variant="ghost" onClick={onSelectAll}>Tümünü seç ({total})</Button>}
      <Button variant="ghost" onClick={onClear}>Seçimi bırak</Button>
      <Button variant="danger" className="ml-auto" disabled={busy} onClick={onDelete}>{busy ? "Siliniyor" : "Seçilenleri sil"}</Button>
    </div>
  );
}

export function SearchInput({ value, onChange, placeholder = "Ara", className = "" }) {
  return (
    <div className={`ui-search ${className}`}>
      <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
      <input value={value} aria-label={placeholder} placeholder={placeholder} onChange={(e) => onChange(e.target.value)} />
      {value && (
        <button type="button" onClick={() => onChange("")} title="Aramayı temizle" aria-label="Aramayı temizle">
          <X className="w-3.5 h-3.5" aria-hidden="true" />
        </button>
      )}
    </div>
  );
}
