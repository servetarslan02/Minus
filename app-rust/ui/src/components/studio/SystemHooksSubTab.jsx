import React from "react";
import { Check, Code2, Copy, Play, ShieldCheck } from "lucide-react";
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
            <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] flex items-center justify-between shrink-0">
              <span className="text-[11px] font-semibold text-[var(--text-secondary)]">
                Kayıtlı Hook Dosyaları
              </span>
              <Badge tone="neutral">{hooks.length}</Badge>
            </div>
            <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-1">
              {hooks.length === 0 ? (
                <EmptyState icon={Code2} title="Hook dosyası yok" />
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
                        <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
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
            <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex flex-wrap items-center justify-between gap-2">
              <span className="font-mono text-xs font-semibold truncate text-[var(--text-primary)]">
                {hookName || "Hook Önizleme"}
              </span>
              <div className="flex items-center gap-1.5">
                <Button
                  size="xs"
                  variant="secondary"
                  disabled={!hookContent}
                  onClick={() => copyText("hook", hookContent)}
                >
                  {copiedKey === "hook" ? (
                    <Check className="w-3 h-3 text-[var(--success-text)]" />
                  ) : (
                    <Copy className="w-3 h-3" />
                  )}
                </Button>
                <Button
                  size="xs"
                  variant="primary"
                  disabled={isBusy("qa_clean-screen")}
                  onClick={() => triggerQuickAction("clean-screen")}
                >
                  <Play className="w-3 h-3 fill-current" />
                  Ekran Temizlik Testi
                </Button>
              </div>
            </div>
            <pre className="flex-1 min-h-0 font-mono text-[11.5px] leading-relaxed bg-[var(--bg-code)]/65 p-4 overflow-y-auto whitespace-pre-wrap break-words text-[var(--text-primary)]">
              {hookContent || "Sol taraftan incelemek istediğin hook dosyasını seç."}
            </pre>
            <div className="px-4 py-1.5 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)] shrink-0">
              <span className="truncate">{hookName || "Seçili hook yok"}</span>
              <span>{countLines(hookContent)} satır</span>
            </div>
          </div>
        </div>
  );
}
