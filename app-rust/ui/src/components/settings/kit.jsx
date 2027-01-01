import React, { useEffect, useRef, useState } from "react";
import { Check, Copy, RotateCcw } from "lucide-react";
import { ToggleGroup } from "radix-ui";

/** Minus çubuğu: yeşil çalışıyor, sarı bekliyor ya da kaydedilmedi, kırmızı sorunlu, gri kapalı. */
export function Mark({ state = "off", label, className = "" }) {
  return <span className={`set-mark ${className}`} data-state={state} role={label ? "img" : undefined} aria-label={label} title={label} aria-hidden={label ? undefined : true} />;
}

export function Page({ title, desc, actions, wide = false, children }) {
  return (
    <div className="set-page" data-wide={wide || undefined}>
      <header className="set-page-head">
        <div className="min-w-0">
          <h2>{title}</h2>
          {desc && <p>{desc}</p>}
        </div>
        {actions && <div className="set-actions">{actions}</div>}
      </header>
      {children}
    </div>
  );
}

export function Group({ title, note, actions, children, className = "", fill = false }) {
  return (
    <section className={`set-group ${className}`} data-fill={fill || undefined}>
      {(title || actions) && (
        <div className="set-group-head">
          <h3>{title}</h3>
          {note && <span className="set-note">{note}</span>}
          {actions && <div className="set-actions">{actions}</div>}
        </div>
      )}
      <div className="set-rows">{children}</div>
    </section>
  );
}

/** Tek ayar satırı. `changed` kaydedilmemiş değişikliği gösterir, `onRevert` yalnız onu geri alır. */
export function Row({ id, title, desc, changed = false, onRevert, stack = false, children }) {
  return (
    <div className="set-row" data-setting={id} data-changed={changed || undefined} data-stack={stack || undefined}>
      {changed && <Mark state="wait" label="Kaydedilmedi" className="set-row-mark" />}
      <div className="set-row-text">
        <div className="set-row-title">{title}</div>
        {desc && <div className="set-row-desc">{desc}</div>}
      </div>
      <div className="set-row-control">
        {changed && onRevert && (
          <button type="button" className="panel-btn" title="Bu ayarı geri al" aria-label={`${title}: geri al`} onClick={onRevert}>
            <RotateCcw className="w-3.5 h-3.5" aria-hidden="true" />
          </button>
        )}
        {children}
      </div>
    </div>
  );
}

export function Switch({ checked, onChange, label, disabled = false }) {
  return (
    <button type="button" role="switch" className="set-switch" aria-checked={Boolean(checked)} aria-label={label} disabled={disabled} onClick={() => onChange(!checked)}>
      <span />
    </button>
  );
}

/** Birkaç seçenekten biri. Ok tuşlarıyla gezilir. */
export function Choices({ value, onChange, options, label, disabled = false }) {
  return (
    <ToggleGroup.Root type="single" className="set-choices" aria-label={label} disabled={disabled} value={String(value ?? "")} onValueChange={(v) => v && onChange(options.find((o) => String(o.value) === v)?.value ?? v)}>
      {options.map((o) => (
        <ToggleGroup.Item key={String(o.value)} value={String(o.value)} title={o.title}>
          {o.icon && <o.icon className="w-3.5 h-3.5" aria-hidden="true" />}
          {o.label}
        </ToggleGroup.Item>
      ))}
    </ToggleGroup.Root>
  );
}

/** Yazı bitince (Enter ya da başka yere geçince) bildirir; yarım yazılmış sayı kaydedilmez. */
export function ValueInput({ value, onCommit, label, width = 84, placeholder, disabled = false, mono = true }) {
  const [text, setText] = useState(String(value ?? ""));
  useEffect(() => setText(String(value ?? "")), [value]);
  const commit = () => text !== String(value ?? "") && onCommit(text.trim());
  return (
    <input
      value={text}
      aria-label={label}
      disabled={disabled}
      placeholder={placeholder}
      onChange={(e) => setText(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && commit()}
      style={{ width }}
      className={`ui-input set-input ${mono ? "font-mono" : ""}`}
    />
  );
}

export function Range({ value, onChange, min, max, step, digits = 2, label, disabled = false }) {
  const n = Math.min(max, Math.max(min, Number(value) || 0));
  return (
    <>
      <input type="range" aria-label={label} disabled={disabled} min={min} max={max} step={step} value={n} onChange={(e) => onChange(e.target.value)} className="set-range" style={{ "--at": `${((n - min) / (max - min)) * 100}%` }} />
      <output className="set-range-value">{n.toFixed(digits)}</output>
    </>
  );
}

/** Üstünde adı yazan form alanı. */
export function Field({ label, hint, span, children }) {
  return (
    <label className="set-field" data-span={span}>
      <span>{label}</span>
      {children}
      {hint && <small>{hint}</small>}
    </label>
  );
}

export function Notice({ tone = "info", children, action }) {
  return (
    <div className="set-notice" data-tone={tone} role={tone === "danger" ? "alert" : "status"}>
      <div className="min-w-0 flex-1">{children}</div>
      {action}
    </div>
  );
}

export function Empty({ title, desc, action }) {
  return (
    <div className="set-empty">
      <strong>{title}</strong>
      {desc && <p>{desc}</p>}
      {action}
    </div>
  );
}

/** Yan yana birkaç sayı. `items`: `[ad, değer]`. */
export function Facts({ items }) {
  return (
    <dl className="set-facts">
      {items.map(([name, value]) => (
        <div key={name}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Solda liste, sağda ayrıntı. */
export function Split({ list, listHead, children }) {
  return (
    <div className="set-split">
      <div className="set-split-list">
        {listHead && <div className="set-split-head">{listHead}</div>}
        <div className="set-split-scroll">{list}</div>
      </div>
      <div className="set-split-main">{children}</div>
    </div>
  );
}

export function ListItem({ active = false, title, meta, desc, lead, tail, onClick, mono = false }) {
  return (
    <div className="set-item" data-active={active || undefined}>
      {lead}
      <button type="button" className="set-item-main" aria-current={active || undefined} onClick={onClick}>
        <span className="set-item-line">
          <span className={`truncate ${mono ? "font-mono" : ""}`}>{title}</span>
          {meta && <span className="set-item-meta">{meta}</span>}
        </span>
        {desc && <span className="set-item-desc">{desc}</span>}
      </button>
      {tail}
    </div>
  );
}

/** Dosya düzenleyici: yazı alanı, altında satır sayısı ve durum. */
export function Editor({ value, onChange, label, placeholder, footer }) {
  const lines = value ? value.split("\n").length : 0;
  return (
    <div className="set-editor">
      <textarea value={value} aria-label={label} placeholder={placeholder} spellCheck={false} onChange={(e) => onChange(e.target.value)} />
      <div className="set-editor-foot">
        <span>{lines.toLocaleString("tr-TR")} satır, {(value || "").length.toLocaleString("tr-TR")} karakter</span>
        {footer}
      </div>
    </div>
  );
}

export function Output({ text, placeholder, label = "Çıktı", className = "" }) {
  return (
    <div className={`set-output ${className}`}>
      <pre data-empty={!text || undefined} aria-label={label} tabIndex={0}>{text || placeholder}</pre>
      {text && <CopyButton text={text} className="set-output-copy" />}
    </div>
  );
}

export function useCopied() {
  const [copied, setCopied] = useState("");
  const timer = useRef(null);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = (text, id = "1") => {
    navigator.clipboard?.writeText(text || "")?.catch?.(() => {});
    setCopied(id);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(""), 1400);
  };
  return [copied, copy];
}

export function CopyButton({ text, label = "Kopyala", className = "", disabled = false }) {
  const [copied, copy] = useCopied();
  const Icon = copied ? Check : Copy;
  return (
    <button type="button" className={`panel-btn ${className}`} disabled={disabled} title={copied ? "Kopyalandı" : label} aria-label={copied ? "Kopyalandı" : label} onClick={() => copy(text)}>
      <Icon className={`w-3.5 h-3.5 ${copied ? "text-[var(--live-text)]" : ""}`} aria-hidden="true" />
    </button>
  );
}
