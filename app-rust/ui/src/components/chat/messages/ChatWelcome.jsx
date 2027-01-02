import React from "react";
import { Button, MinusLogo, StatusDot } from "../../common/ui.jsx";
import { activeTitle } from "../../../utils/engine/pickModels.js";
import { QUICK_PROMPTS } from "./ChatWidgets.jsx";

const HINTS = [
  ["@", "ile dosya ekle"],
  ["/", "ile hızlı işlem"],
  ["Ctrl+P", "her şeyi arar"],
];

/** Boş sohbetin karşılama ekranı: her şey mesaj kutusuyla aynı dikey eksende durur. */
export default function ChatWelcome({ ctx }) {
  const { activeEngineLabel, activeModel, greeting, modelReady, modelsData, openStudio, sendMessage } = ctx;
  const name = activeTitle(modelsData?.models, activeModel);
  const noModel = Array.isArray(modelsData?.models) && !modelsData.models.length && !modelReady;

  return (
    <div className="my-auto w-full max-w-[640px] mx-auto flex flex-col items-center text-center select-none">
      <MinusLogo size={52} />
      <h1 className="mt-5 text-[24px] @lg:text-[30px] font-semibold tracking-[-0.025em] leading-tight text-balance text-[var(--text-primary)]">
        {greeting}, ne üzerinde çalışalım?
      </h1>

      <div className="mt-3 min-h-[30px] max-w-full flex flex-wrap items-center justify-center gap-x-3 gap-y-2 text-[13px] text-[var(--text-secondary)]">
        <span className="inline-flex min-w-0 items-center gap-2">
          <StatusDot state={modelReady ? "on" : "off"} className="w-1.5 h-1.5" />
          <span className="truncate" title={name || undefined}>
            {noModel ? "Henüz model eklenmemiş" : modelReady ? `${name}${activeEngineLabel ? `, ${activeEngineLabel}` : ""}` : `${name || "Model"} kapalı`}
          </span>
        </span>
        {!modelReady && (
          <Button size="xs" variant={noModel ? "primary" : "secondary"} onClick={() => openStudio("models")}>
            {noModel ? "Model ekle" : "Modellere git"}
          </Button>
        )}
      </div>

      <div className="mt-9 grid grid-cols-1 @lg:grid-cols-2 gap-3 w-full">
        {QUICK_PROMPTS.map(({ cmd, icon: Icon, title, desc }) => (
          <button
            key={cmd}
            type="button"
            onClick={() => sendMessage(cmd)}
            className="group h-[72px] px-4 rounded-[14px] border border-[var(--border)] bg-[var(--bg-surface)] hover:bg-[var(--bg-elevated)] hover:border-[var(--border-strong)] transition-colors cursor-pointer flex items-center gap-3.5 text-left"
          >
            <Icon className="w-5 h-5 shrink-0 text-[var(--text-muted)] group-hover:text-[var(--accent-text)] transition-colors" aria-hidden="true" />
            <span className="min-w-0">
              <span className="block truncate text-[14px] font-medium text-[var(--text-primary)]">{title}</span>
              <span className="block truncate mt-0.5 text-[12.5px] text-[var(--text-muted)]">{desc}</span>
            </span>
          </button>
        ))}
      </div>

      <div className="mt-7 flex flex-wrap items-center justify-center gap-x-6 gap-y-1.5 text-[12px] text-[var(--text-muted)]">
        {HINTS.map(([key, text]) => (
          <span key={key}>
            <code className="font-mono text-[var(--text-secondary)]">{key}</code> {text}
          </span>
        ))}
      </div>
    </div>
  );
}
