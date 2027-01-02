import React, { useEffect, useState } from "react";
import { ToggleSwitch } from "../common/SettingControls.jsx";
import { Field } from "../common/StudioPrimitives.jsx";

const LONG = /content|text|prompt|code|command|script|body|patch|query/i;
const typeOf = (p) => (Array.isArray(p?.type) ? p.type.find((t) => t !== "null") : p?.type) || (p?.enum ? "string" : p?.properties ? "object" : "string");

/** Dizi ve nesne alanları JSON olarak yazılır; okunur hâle gelince bildirilir. */
function JsonInput({ value, onChange, placeholder }) {
  const [text, setText] = useState(value === undefined ? "" : JSON.stringify(value));
  const [bad, setBad] = useState(false);
  const change = (raw) => {
    setText(raw);
    if (!raw.trim()) {
      setBad(false);
      return onChange(undefined);
    }
    try {
      onChange(JSON.parse(raw));
      setBad(false);
    } catch {
      setBad(true);
    }
  };
  return (
    <>
      <textarea className="ui-input font-mono min-h-[62px] resize-y" value={text} onChange={(e) => change(e.target.value)} placeholder={placeholder} aria-invalid={bad} spellCheck={false} />
      {bad && <small className="!text-[var(--danger-text)]">Yazım hatalı; örnek: {placeholder}</small>}
    </>
  );
}

/** Aracın tanımındaki parametreler için doldurulacak kutular. Boş bırakılan alan gönderilmez. */
export default function ToolForm({ schema, args, onChange }) {
  const [shown, setShown] = useState(false);
  useEffect(() => setShown(false), [schema]);
  const required = new Set(schema?.required || []);
  const all = Object.entries(schema?.properties || {}).sort(([a], [b]) => required.has(b) - required.has(a));
  if (!all.length) return <p className="text-[var(--text-secondary)]">Bu araç bilgi istemiyor; doğrudan çalıştır.</p>;
  const first = all.filter(([k]) => required.has(k));
  const fields = shown || !first.length ? all : first;
  const set = (key, value) => {
    const next = { ...args };
    if (value === undefined || value === "") delete next[key];
    else next[key] = value;
    onChange(next);
  };
  return (
    <div className="flex flex-col gap-4">
      {fields.map(([key, p]) => {
        const type = typeOf(p);
        const value = args[key];
        const label = required.has(key) ? `${key} (gerekli)` : key;
        if (type === "boolean") {
          return (
            <div key={key} className="flex items-start justify-between gap-6">
              <div className="st-field"><span>{label}</span>{p.description && <small>{p.description}</small>}</div>
              <ToggleSwitch label={key} checked={value ?? p.default ?? false} onChange={(v) => set(key, v)} />
            </div>
          );
        }
        return (
          <Field key={key} label={label} hint={p.description}>
            {p.enum ? (
              <select className="ui-input" value={value ?? ""} onChange={(e) => set(key, p.enum.find((x) => String(x) === e.target.value))}>
                <option value="">{p.default !== undefined ? `Varsayılan (${p.default})` : "Seç"}</option>
                {p.enum.map((x) => <option key={String(x)} value={String(x)}>{String(x)}</option>)}
              </select>
            ) : type === "number" || type === "integer" ? (
              <input type="number" className="ui-input" value={value ?? ""} step={type === "integer" ? 1 : "any"} placeholder={p.default !== undefined ? String(p.default) : ""} onChange={(e) => set(key, e.target.value === "" ? undefined : Number(e.target.value))} />
            ) : type === "array" || type === "object" ? (
              <JsonInput value={value} onChange={(v) => set(key, v)} placeholder={type === "array" ? '["bir", "iki"]' : '{"ad": "değer"}'} />
            ) : LONG.test(key) ? (
              <textarea className="ui-input min-h-[62px] resize-y" value={value ?? ""} placeholder={p.default ? String(p.default) : ""} onChange={(e) => set(key, e.target.value)} />
            ) : (
              <input className="ui-input" value={value ?? ""} placeholder={p.default ? String(p.default) : ""} onChange={(e) => set(key, e.target.value)} />
            )}
          </Field>
        );
      })}
      {fields.length < all.length && <button type="button" className="st-link self-start" onClick={() => setShown(true)}>İsteğe bağlı {all.length - fields.length} alanı göster</button>}
    </div>
  );
}
