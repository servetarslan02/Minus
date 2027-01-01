import React, { createContext, useContext, useEffect, useId, useRef, useState } from "react";
import { ArrowUpRight, Check, ChevronDown, Copy, RotateCcw, X } from "lucide-react";
import { Dialog, ToggleGroup } from "radix-ui";
import { Mark } from "../ui.jsx";
import { SearchInput } from "../studio/StudioPrimitives.jsx";
import { foldTr } from "../../utils/chatHelpers.js";
import { copyText } from "../../utils/clipboard.js";
import { MODULE } from "./sections.js";

/** Renkli simge kutusu: başlıkta, kartta ve pencerede aynı şeyi aynı renkle gösterir. */
export function Tile({ icon: Icon, tone = "gray", size = 28 }) {
  return (
    <span className="set-tile" data-tone={tone} style={{ width: size, height: size, borderRadius: Math.round(size * 0.3) }} aria-hidden="true">
      <Icon style={{ width: size * 0.54, height: size * 0.54 }} strokeWidth={1.9} />
    </span>
  );
}

/** Kartların açık mı kapalı mı olduğu ve pencere açma, ayarların tek yerinde tutulur. */
export const ModuleState = createContext({ isOpen: () => true, toggle() {}, openSheet() {} });
export const useModule = (id) => useContext(ModuleState).isOpen(id);

/** Açılıp kapanan kart. Kapalıyken `sub` en önemli değeri söyler; içindeki yazılanlar kapanınca kaybolmaz. */
export function Module({ id, sub, badge, actions, children }) {
  const { isOpen, toggle } = useContext(ModuleState);
  const body = useId();
  const open = isOpen(id);
  const m = MODULE[id];
  return (
    <section className="set-mod" data-module={id} data-open={open || undefined} aria-label={m.label}>
      <div className="set-mod-head">
        <h3 className="contents">
          <button type="button" className="set-mod-toggle" aria-expanded={open} aria-controls={body} onClick={() => toggle(id)}>
            <Tile icon={m.icon} tone={m.tone} />
            <span className="set-mod-text">
              <span>{m.label}</span>
              {sub && <small>{sub}</small>}
            </span>
          </button>
        </h3>
        {badge}
        {open && actions && <div className="set-actions">{actions}</div>}
        <ChevronDown className="set-mod-chevron" aria-hidden="true" />
      </div>
      <div id={body} className="set-mod-body" hidden={!open}>{children}</div>
    </section>
  );
}

/** Kendi penceresi olan kart. `children` varsa altında kısa önizleme durur. */
export function ModuleLink({ id, sub, badge, children }) {
  const { openSheet } = useContext(ModuleState);
  const m = MODULE[id];
  return (
    <section className="set-mod" data-link aria-label={m.label}>
      <div className="set-mod-head">
        <h3 className="contents">
          <button type="button" className="set-mod-toggle" aria-haspopup="dialog" data-open-sheet={m.sheet || id} onClick={() => openSheet(m.sheet || id)}>
            <Tile icon={m.icon} tone={m.tone} />
            <span className="set-mod-text">
              <span>{m.label}</span>
              {sub && <small>{sub}</small>}
            </span>
          </button>
        </h3>
        {badge}
        <ArrowUpRight className="set-mod-chevron" aria-hidden="true" />
      </div>
      {children && <div className="set-mod-body">{children}</div>}
    </section>
  );
}

/** Sağdan açılan pencere. Esc ve dışına tıklamak kapatır; kaydedilmemiş değişiklik modelin taslağında kalır. */
export function Sheet({ title, sub, icon, wide = false, footer, onClose, children, name }) {
  return (
    <Dialog.Root open onOpenChange={(next) => !next && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="set-veil" />
        <Dialog.Content
          className="set-sheet"
          data-wide={wide || undefined}
          data-sheet={name}
          aria-describedby={undefined}
          onPointerDownOutside={(e) => e.target.closest?.("[data-over-modal]") && e.preventDefault()}
        >
          <header className="set-sheet-head">
            {icon}
            <div className="min-w-0 flex-1">
              <Dialog.Title asChild><h2>{title}</h2></Dialog.Title>
              {sub && <div className="set-sheet-sub">{sub}</div>}
            </div>
            <Dialog.Close className="set-sheet-close" aria-label="Pencereyi kapat" title="Kapat (Esc)">
              <X className="w-4 h-4" aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div className="set-sheet-body">{children}</div>
          {footer}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Sayfanın yenileme düğmesi; başlık satırının sonunda durur, kaydırınca kartların üstüne binmez. */
export const PageTools = createContext(null);

/** Ana başlığın sayfası: üstte adı, altında iki sütun kart. */
export function SectionPage({ title, desc, actions, left, right, children }) {
  const tools = useContext(PageTools);
  return (
    <div className="set-page">
      <header className="set-page-head">
        <div className="min-w-0">
          <h2>{title}</h2>
          {desc && <p>{desc}</p>}
        </div>
        {(actions || tools) && <div className="set-actions">{actions}{tools}</div>}
      </header>
      {children}
      {left && (
        <div className="set-cols">
          <div className="set-col">{left}</div>
          <div className="set-col">{right}</div>
        </div>
      )}
    </div>
  );
}

/** Pencere içindeki sayfa: adını pencere yazar, burada açıklama ve düğmeler durur. */
export function Page({ desc, actions, children }) {
  return (
    <div className="set-tool">
      {(desc || actions) && (
        <div className="set-tool-head">
          <p>{desc}</p>
          {actions && <div className="set-actions">{actions}</div>}
        </div>
      )}
      {children}
    </div>
  );
}

/** Uzayabilen liste: önce `first` öğe, sonra `step` öğelik adımlar. `reset` değişince başa döner. */
export function More({ items, render, first = 8, step = 50, reset = "", noun = "kayıt", className }) {
  const [count, setCount] = useState(first);
  const [seen, setSeen] = useState(reset);
  if (seen !== reset) {
    setSeen(reset);
    setCount(first);
  }
  const rest = items.length - count;
  return (
    <>
      <div className={className}>{items.slice(0, count).map(render)}</div>
      {(rest > 0 || count > first) && (
        <div className="set-more">
          {rest > 0 && <button type="button" onClick={() => setCount((n) => n + step)}>{rest > step ? `${step} ${noun} daha göster` : `${rest} ${noun} daha göster`}{rest > step && <small> / {rest} kaldı</small>}</button>}
          {count > first && items.length > first && <button type="button" onClick={() => setCount(first)}>Daralt</button>}
        </div>
      )}
    </>
  );
}

/** Uzayabilen listenin aranabilir hâli: `many` kayıttan sonra arama kutusu gelir. */
export function Many({ items, text, render, noun = "kayıt", first = 8, step = 50, many = 8, empty = "" }) {
  const [q, setQ] = useState("");
  const words = foldTr(q.trim());
  const shown = words ? items.filter((x) => foldTr(text(x)).includes(words)) : items;
  return (
    <>
      {items.length > many && <SearchInput value={q} onChange={setQ} placeholder={`${items.length} ${noun} içinde ara`} className="my-2" />}
      <More items={shown} first={first} step={step} noun={noun} reset={words} render={render} />
      {items.length > 0 && shown.length === 0 && <Empty title={`"${q}" bulunamadı`} />}
      {items.length === 0 && empty && <Empty title={empty} />}
    </>
  );
}

/** Kart içinde birkaç satırı toplayan küçük başlık. */
export function Group({ title, children }) {
  return (
    <section className="set-group" aria-label={title}>
      <h4>{title}</h4>
      {children}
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

// Boş değer de bir seçenek olabilir; Radix boş metni "seçim yok" sayar.
const tag = (v) => `=${v ?? ""}`;
/** Birkaç seçenekten biri. Ok tuşlarıyla gezilir. */
export function Choices({ value, onChange, options, label, disabled = false }) {
  return (
    <ToggleGroup.Root type="single" className="set-choices" aria-label={label} disabled={disabled} value={tag(value)} onValueChange={(v) => v && onChange(options.find((o) => tag(o.value) === v).value)}>
      {options.map((o) => (
        <ToggleGroup.Item key={String(o.value)} value={tag(o.value)} title={o.title}>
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

/** Seçeneklerde olmayan değer için kutu; değer zaten seçeneklerdeyse boş durur, aynı sayı iki kez yazılmaz. */
export function OtherValue({ value, options, onCommit, label, disabled = false }) {
  const shown = options.some((o) => String(o.value) === String(value ?? "")) ? "" : String(value ?? "");
  const [text, setText] = useState(shown);
  useEffect(() => setText(shown), [shown]);
  const commit = () => {
    if (text.trim() && text !== shown) onCommit(text.trim());
    setText(shown);
  };
  return <input value={text} aria-label={`${label}: başka değer`} disabled={disabled} placeholder="Başka" onChange={(e) => setText(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && commit()} style={{ width: 84 }} className="ui-input set-input font-mono" />;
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

/** Üstünde adı yazan form alanı. `wide`: dar kartta satırın tamamını alır, uzun değer kesilmez. */
export function Field({ label, hint, span, wide = false, children }) {
  return (
    <label className="set-field" data-span={span} data-wide={wide || undefined}>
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
  const copy = async (text, id = "1") => {
    if (!(await copyText(text))) return;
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
