import React, { useEffect, useState } from "react";
import { Undo2 } from "lucide-react";
import { sameValue } from "../../../utils/engine/modelSettings.js";

/** Ayarlar'daki satırın ve denetimlerin ortak görünümü. `id`, aramadan gelince bulunacak satırdır. */
export function SettingRow({ id, title, desc, changed = false, onRevert, children }) {
  return (
    <div data-setting={id} className="st-set">
      <div>
        <strong>
          {title}
          {changed && (
            <button type="button" onClick={onRevert} title="Kaydedilmedi. Eski değerine döndür" aria-label={`${title}: geri al`} className="inline-flex items-center gap-1 text-[12.5px] font-medium text-[var(--warning-text)] cursor-pointer hover:underline">
              <Undo2 className="w-3.5 h-3.5" aria-hidden="true" /> Değişti
            </button>
          )}
        </strong>
        {desc && <p>{desc}</p>}
      </div>
      <div>{children}</div>
    </div>
  );
}

export function PillGroup({ value, onChange, options, disabled = false, label }) {
  return (
    <div role="group" aria-label={label} className="st-seg">
      {options.map((opt) => {
        const val = typeof opt === "string" ? opt : opt.value ?? opt.val;
        return (
          <button key={String(val)} type="button" disabled={disabled} aria-pressed={String(value ?? "") === String(val)} title={opt.title} onClick={() => onChange(val)}>
            {typeof opt === "string" ? opt : opt.label}
          </button>
        );
      })}
    </div>
  );
}

export function ToggleSwitch({ checked, onChange, disabled = false, label, labelOn = "Açık", labelOff = "Kapalı" }) {
  return (
    <button
      type="button"
      role="switch"
      aria-label={label}
      aria-checked={Boolean(checked)}
      disabled={disabled}
      onClick={() => {
        if (!disabled) onChange(!checked);
      }}
      className="inline-flex items-center gap-2.5 cursor-pointer group disabled:opacity-50 disabled:cursor-not-allowed"
    >
      {labelOn && <span className="text-[13px] text-[var(--text-muted)] group-hover:text-[var(--text-primary)]">{checked ? labelOn : labelOff}</span>}
      <span
        className={`relative inline-flex h-[22px] w-[38px] items-center rounded-full transition-colors ${
          checked
            ? "bg-[var(--accent)]"
            : "bg-[var(--border-strong)]"
        }`}
      >
        <span
          className={`inline-block h-4 w-4 rounded-full bg-white shadow-sm transition-transform ${
            checked ? "translate-x-[19px]" : "translate-x-[3px]"
          }`}
        />
      </span>
    </button>
  );
}

/** Yazı bitince (Enter ya da başka yere geçince) bildirir; yarım yazılmış sayı kaydedilmez. */
export function ValueInput({ value, onCommit, label, placeholder, disabled = false, allowEmpty = false, className = "w-24 text-center" }) {
  const [text, setText] = useState(String(value ?? ""));
  useEffect(() => setText(String(value ?? "")), [value]);
  const commit = () => {
    const next = text.trim();
    if (!next && !allowEmpty) setText(String(value ?? ""));
    else if (next !== String(value ?? "")) onCommit(next);
  };
  return (
    <input
      value={text}
      aria-label={label}
      disabled={disabled}
      placeholder={placeholder}
      onChange={(e) => setText(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && commit()}
      className={`ui-input ${className}`}
    />
  );
}

function Slider({ value, onChange, min, max, step, digits = 2, label, disabled }) {
  const n = Math.min(max, Math.max(min, Number(value) || 0));
  return (
    <>
      <input type="range" aria-label={label} disabled={disabled} min={min} max={max} step={step} value={n} onChange={(e) => onChange(e.target.value)} className="w-44 max-w-full accent-[var(--accent)] cursor-pointer" />
      <output className="w-12 text-right tabular text-[13.5px] font-semibold">{n.toFixed(digits)}</output>
    </>
  );
}

/** Ayarın türüne göre düğme, anahtar, sürgü ya da kutu. `join`, birkaç alanı tek ayar gibi yönetir. */
export function FieldControl({ field: f, form, ctx, edit, disabled }) {
  const join = f.join?.(ctx);
  const value = join ? join.read(form) : form[f.key];
  const change = (v) => edit(join ? join.write(v, form) : { [f.key]: v });
  const locked = Boolean(f.locked?.(ctx));
  const off = disabled || locked;
  if (f.type === "switch") return <ToggleSwitch checked={value} onChange={change} label={f.label} disabled={off} />;
  if (f.type === "range") return <Slider value={value} onChange={change} min={f.min} max={f.max} step={f.step} digits={f.digits} label={f.label} disabled={off} />;
  if (f.type === "text") return <ValueInput value={value} onCommit={change} label={f.label} placeholder={f.placeholder} disabled={off} allowEmpty className={`${f.width > 200 ? "w-64 max-w-full" : "w-28 text-center"}`} />;
  const options = typeof f.options === "function" ? f.options(ctx) : f.options;
  if (locked) return <span className="text-[13px] text-[var(--text-muted)]">{options.find((o) => sameValue(o.value, value))?.label ?? value} (sabit)</span>;
  const picked = options.find((o) => sameValue(o.value, value));
  return (
    <>
      <PillGroup value={picked ? picked.value : value} onChange={change} options={options} label={f.label} disabled={off} />
      {f.input && <ValueInput value={value} onCommit={change} label={`${f.label}: başka değer`} disabled={off} />}
      {f.unit && <span className="text-[13px] text-[var(--text-muted)]">{f.unit}</span>}
    </>
  );
}
