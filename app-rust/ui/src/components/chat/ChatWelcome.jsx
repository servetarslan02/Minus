import React from "react";
import { ArrowUpRight } from "lucide-react";
import { MinusLogo, StatusDot } from "../ui.jsx";
import { QUICK_PROMPTS } from "./ChatWidgets.jsx";

export default function ChatWelcome({ ctx }) {
  const { activeEngineLabel, activeModel, greeting, modelUp, sendMessage } = ctx;

  return (
    <div className="my-auto w-full max-w-[680px] mx-auto py-12 px-2 flex flex-col items-start text-left select-none">
      {/* Sade, yüksek kaliteli başlık */}
      <div className="flex items-center gap-3 mb-5">
        <MinusLogo size={38} className="rounded-[11px] border border-[var(--border)]" />
        <div className="flex flex-col">
          <div className="flex items-center gap-2 text-[12px] text-[var(--text-muted)]">
            <span>{greeting}</span>
            <span className="opacity-40">·</span>
            <span className="inline-flex items-center gap-1.5 font-mono text-[11px] text-[var(--text-secondary)]">
              <StatusDot state={modelUp ? "on" : "off"} className="w-1.5 h-1.5" />
              <span className="truncate max-w-[220px]">{activeModel}</span>
              {activeEngineLabel ? (
                <span className="text-[var(--text-muted)]">({activeEngineLabel})</span>
              ) : null}
            </span>
          </div>
          <h1 className="text-[22px] @lg:text-[26px] font-semibold tracking-[-0.025em] text-[var(--text-primary)] leading-snug mt-0.5">
            Bugün ne üzerinde çalışalım?
          </h1>
        </div>
      </div>

      {/* Minimal, şeffaf Antigravity tarzı hızlı eylem ızgarası */}
      <div className="grid grid-cols-1 @lg:grid-cols-2 gap-2.5 w-full">
        {QUICK_PROMPTS.map((q) => {
          const Icon = q.icon;
          return (
            <button
              key={q.cmd}
              type="button"
              onClick={() => sendMessage(q.cmd)}
              className="group p-3.5 rounded-[12px] border border-[var(--border-subtle)] bg-[var(--bg-surface)]/55 hover:bg-[var(--bg-surface)] hover:border-[var(--border-strong)] transition-colors cursor-pointer flex items-start gap-3 text-left"
            >
              <div className="w-8 h-8 rounded-[9px] border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/70 flex items-center justify-center text-[var(--text-secondary)] group-hover:text-[var(--text-primary)] transition-colors shrink-0 mt-0.5">
                <Icon className="w-4 h-4" />
              </div>
              <div className="min-w-0 flex-1">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[13.5px] font-medium text-[var(--text-primary)] truncate">
                    {q.title}
                  </span>
                  <ArrowUpRight className="w-3.5 h-3.5 text-[var(--text-muted)] opacity-0 group-hover:opacity-100 group-hover:text-[var(--text-primary)] transition-opacity shrink-0" />
                </div>
                <div className="text-[12px] text-[var(--text-muted)] mt-0.5 leading-snug line-clamp-2">
                  {q.desc}
                </div>
              </div>
            </button>
          );
        })}
      </div>

      <div className="mt-4 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11.5px] text-[var(--text-muted)]">
        <span><code className="font-mono text-[var(--text-secondary)]">@dosya</code> ile bağlam ekle</span>
        <span><code className="font-mono text-[var(--text-secondary)]">/komut</code> ile hızlı işlem</span>
        <span><code className="font-mono text-[var(--text-secondary)]">Ctrl+K</code> Stüdyo</span>
      </div>
    </div>
  );
}
