import React from "react";
import { Check, Code2, Copy, Play } from "lucide-react";
import { Badge, Button } from "../ui.jsx";
import { EmptyState } from "./StudioPrimitives.jsx";

export default function SystemHooksSubTab({
  hooks, hookName, hookContent, openHook, copyText, copiedKey, countLines,
  formatSize, isBusy, triggerQuickAction,
}) {
  return (
    <div className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden grid grid-cols-1 lg:grid-cols-12">
      {/* Hook File Sidebar */}
      <div className="lg:col-span-4 min-h-0 border-b lg:border-b-0 lg:border-r border-[var(--border-subtle)] bg-[var(--bg-canvas)]/30 flex flex-col">
        <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
              <Code2 className="w-4 h-4 text-[var(--accent-text)]" />
            </span>
            <span className="text-xs font-semibold text-[var(--text-primary)] truncate">
              Kayıtlı Kanca (Hook) Dosyaları
            </span>
          </div>
          <Badge tone="neutral" className="tabular">{hooks.length}</Badge>
        </div>
        <div className="flex-1 min-h-0 overflow-y-auto p-2.5 space-y-1">
          {hooks.length === 0 ? (
            <EmptyState icon={Code2} title="Kanca dosyası yok" />
          ) : (
            hooks.map((h) => {
              const active = hookName === h.name;
              return (
                <button
                  key={h.name}
                  type="button"
                  onClick={() => openHook(h.name)}
                  className={`relative w-full text-left px-3 py-2.5 rounded-xl transition cursor-pointer flex items-center justify-between gap-2 ${
                    active
                      ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                      : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {active && (
                    <span className="absolute left-0 top-2 bottom-2 w-0.5 rounded-r bg-[var(--accent)]" />
                  )}
                  <div className="min-w-0 flex items-center gap-2">
                    <Code2 className="w-3.5 h-3.5 shrink-0 opacity-75" />
                    <span className="font-mono text-xs font-medium truncate">{h.name}</span>
                  </div>
                  {h.size !== undefined && (
                    <span className="text-[10.5px] font-mono tabular text-[var(--text-muted)] shrink-0">
                      {formatSize(h.size)}
                    </span>
                  )}
                </button>
              );
            })
          )}
        </div>
      </div>

      {/* Hook Code Preview */}
      <div className="lg:col-span-8 flex flex-col min-h-0">
        <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex items-center justify-between gap-2 shrink-0">
          <span className="font-mono text-xs font-semibold truncate text-[var(--text-primary)]">
            {hookName || "Kanca Önizleme"}
          </span>
          <div className="flex items-center gap-2 shrink-0">
            <Button
              size="xs"
              variant="secondary"
              disabled={!hookContent}
              onClick={() => copyText("hook", hookContent)}
              className="!h-8 !w-8 !p-0 !rounded-xl"
              title="Kopyala"
            >
              {copiedKey === "hook" ? (
                <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
              ) : (
                <Copy className="w-3.5 h-3.5" />
              )}
            </Button>
            <Button
              size="xs"
              variant="primary"
              disabled={isBusy("qa_clean-screen")}
              onClick={() => triggerQuickAction("clean-screen")}
              className="!h-8 !rounded-xl"
            >
              <Play className="w-3 h-3 fill-current" />
              Ekran Temizlik Testi
            </Button>
          </div>
        </div>
        <pre
          className={`flex-1 min-h-0 font-mono text-[11.5px] leading-relaxed bg-[var(--bg-code)]/65 p-4 overflow-y-auto whitespace-pre-wrap break-words ${
            hookContent ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]"
          }`}
        >
          {hookContent || "Sol taraftan incelemek istediğin kanca dosyasını seç."}
        </pre>
        <div className="h-9 px-4 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between text-[10.5px] font-mono text-[var(--text-muted)] shrink-0">
          <span className="truncate">{hookName || "Seçili dosya yok"}</span>
          <span className="tabular">{countLines(hookContent)} satır</span>
        </div>
      </div>
    </div>
  );
}
