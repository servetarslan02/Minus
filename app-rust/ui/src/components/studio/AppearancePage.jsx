import React from "react";

const THEMES = [{ id: "dark", label: "Koyu" }, { id: "light", label: "Açık" }];

/** Temanın küçük resmi: renkler gerçek temadan gelir. */
function Preview({ id }) {
  return (
    <div data-theme={id} style={{ background: "var(--bg-canvas)" }}>
      <i className="w-[27%] h-full p-[7%_4%] flex flex-col gap-[7%]" style={{ background: "var(--bg-sidebar)" }}>
        {[80, 60, 70, 45].map((w, i) => <i key={i} className="block h-[5%] rounded-full" style={{ width: `${w}%`, background: i ? "var(--border-strong)" : "var(--accent)" }} />)}
      </i>
      <i className="flex-1 h-full p-[6%] flex flex-col gap-[6%]">
        <i className="block self-end h-[15%] w-[46%] rounded-[7px]" style={{ background: "var(--bg-active)" }} />
        {[92, 78, 54].map((w) => <i key={w} className="block h-[4.5%] rounded-full" style={{ width: `${w}%`, background: "var(--border-strong)" }} />)}
        <i className="block mt-auto h-[20%] w-full rounded-[8px]" style={{ background: "var(--bg-surface)", boxShadow: "inset 0 0 0 1px var(--border)" }} />
      </i>
    </div>
  );
}

export default function AppearancePage({ theme, onThemeChange }) {
  return (
    <div data-setting="theme" role="group" aria-label="Tema" className="st-themes">
      {THEMES.map((t) => (
        <button key={t.id} type="button" className="st-theme" aria-pressed={theme === t.id} onClick={() => onThemeChange(t.id)}>
          <Preview id={t.id} />
          <span>{t.label}</span>
        </button>
      ))}
    </div>
  );
}
