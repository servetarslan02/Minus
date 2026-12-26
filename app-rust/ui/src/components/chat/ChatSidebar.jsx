import React, { useRef } from "react";
import { motion } from "framer-motion";
import { PanelLeft, SquarePen, Search, ChevronRight, Trash2, X, Pencil, Star, MessageSquare, FolderOpen } from "lucide-react";
import { getAuthHeaders } from "../../api.js";
import { MinusLogo, StatusDot } from "../ui.jsx";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";
import KaggleJobsWidget from "./KaggleJobsWidget.jsx";

export default function ChatSidebar({ ctx }) {
  const renameEscRef = useRef(false);
  const { activeEngineLabel, agentUp, cancelRenameSession, commitRenameSession, completedUnreadIds = [], groups, modelUp, newChat, openSession, openStudio, renameDraft, renamingId, requestDeleteSession, runningSessionIds = [], sbFilter, sbOpen, sbSearch, sessionCtxById, sessionId, sessions, setRenameDraft, setSbFilter, setSbOpen, setSbSearch, SIDEBAR_TOOLS, starredCount, startRenameSession, streaming, toast, toggleStarSession, visibleSessions } = ctx;
  return (
    <>
      <motion.aside
        initial={false}
        animate={{
          width: sbOpen ? 276 : 0,
          opacity: sbOpen ? 1 : 0,
        }}
        transition={SPRING_SNAPPY}
        style={{
          borderRightWidth: sbOpen ? 1 : 0,
          pointerEvents: sbOpen ? "auto" : "none",
        }}
        className="shrink-0 glass-sidebar border-r border-[var(--border)] flex flex-col overflow-hidden z-20"
      >
        <div className="h-14 px-3.5 flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <MinusLogo size={29} className="rounded-[9px]" />
            <div className="min-w-0">
              <div className="flex items-center gap-1.5">
                <span className="glass-heading text-[14.5px] font-bold leading-none">
                  Minus
                </span>
                <span className="text-[9.5px] font-mono font-semibold px-1.5 py-0.5 rounded-md bg-[var(--accent-soft)] text-[var(--accent-text)] border border-[var(--accent-border)] leading-none">
                  v4
                </span>
              </div>
              <div className="text-[10.5px] text-[var(--text-muted)] mt-1 leading-none truncate">
                Qwen4 Yerel Ajan
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={() => setSbOpen(false)}
            className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
            title="Kenar çubuğunu gizle"
          >
            <PanelLeft className="w-4 h-4" />
          </button>
        </div>

        <div className="px-3 pb-2.5 space-y-2 shrink-0">
          <button
            type="button"
            onClick={newChat}
            className="glass-btn-accent w-full h-9 px-3 rounded-xl flex items-center justify-between gap-2 text-[12.5px] font-semibold cursor-pointer"
          >
            <span className="flex items-center gap-2">
              <SquarePen className="w-3.5 h-3.5" />
              Yeni Sohbet
            </span>
            <span className="text-[10px] font-mono text-[var(--accent-text)]/80 px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)]/45 border border-[var(--accent-border)]">
              Ctrl+N
            </span>
          </button>

          <div className="flex items-center gap-2 h-8 px-2.5 rounded-lg bg-[var(--bg-canvas)]/45 border border-[var(--border)] focus-within:border-[var(--accent-border)] focus-within:ring-2 focus-within:ring-[var(--accent-soft)] transition">
            <Search className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
            <input
              value={sbSearch}
              onChange={(e) => setSbSearch(e.target.value)}
              placeholder="Sohbetlerde ara…"
              className="w-full bg-transparent text-[12px] text-[var(--text-primary)] outline-none placeholder:text-[var(--text-muted)]"
            />
            {sbSearch && (
              <button
                type="button"
                onClick={() => setSbSearch("")}
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>

          <div className="grid grid-cols-2 gap-1 p-0.5 rounded-lg bg-[var(--bg-canvas)]/40 border border-[var(--border-subtle)]">
            <button
              type="button"
              onClick={() => setSbFilter("all")}
              className={`h-6 rounded-md text-[11px] font-medium transition cursor-pointer flex items-center justify-center gap-1 ${
                sbFilter === "all"
                  ? "glass-btn text-[var(--text-primary)]"
                  : "text-[var(--text-muted)] hover:text-[var(--text-secondary)]"
              }`}
            >
              <span>Tümü</span>
              <span className="font-mono text-[10px] opacity-70">{sessions.length}</span>
            </button>
            <button
              type="button"
              onClick={() => setSbFilter("starred")}
              className={`h-6 rounded-md text-[11px] font-medium transition cursor-pointer flex items-center justify-center gap-1 ${
                sbFilter === "starred"
                  ? "glass-btn text-[var(--text-primary)]"
                  : "text-[var(--text-muted)] hover:text-[var(--text-secondary)]"
              }`}
            >
              <Star className={`w-2.5 h-2.5 ${sbFilter === "starred" ? "fill-[var(--warning)] text-[var(--warning)]" : ""}`} />
              <span>Yıldızlı</span>
              <span className="font-mono text-[10px] opacity-70">{starredCount}</span>
            </button>
          </div>
        </div>

        <div className="flex-1 overflow-y-auto px-2 pb-2 space-y-3">
          {visibleSessions.length === 0 ? (
            <div className="px-3 py-8 text-center text-[12px] text-[var(--text-muted)]">
              {sbFilter === "starred"
                ? "Henüz yıldızlı sohbet yok"
                : sbSearch
                ? "Eşleşen sohbet yok"
                : "Henüz sohbet yok"}
            </div>
          ) : (() => {
            const isSessRunning = (s) =>
              Boolean(s.running) ||
              runningSessionIds.includes(s.id) ||
              (sessionId === s.id && Boolean(streaming));
            const isSessUnread = (s) =>
              !isSessRunning(s) && sessionId !== s.id && completedUnreadIds.includes(s.id);
            const activeTop = visibleSessions.filter((s) => isSessRunning(s) || isSessUnread(s));
            const activeTopIds = new Set(activeTop.map((s) => s.id));
            const displayGroups = [];
            if (activeTop.length > 0) {
              displayGroups.push(["Aktif", activeTop]);
            }
            for (const [lbl, arr] of Object.entries(groups)) {
              const filtered = activeTopIds.size ? arr.filter((s) => !activeTopIds.has(s.id)) : arr;
              if (filtered.length > 0) displayGroups.push([lbl, filtered]);
            }
            return displayGroups.map(([label, list]) => (
                <div key={label}>
                  <div className="px-2.5 pb-1 flex items-center justify-between text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
                    <span className="inline-flex items-center gap-1">
                      {label === "Aktif" && (
                        <span className="w-1.5 h-1.5 rounded-full bg-[var(--accent)] animate-pulse" />
                      )}
                      {label === "Yıldızlı" && (
                        <Star className="w-2.5 h-2.5 fill-[var(--warning)] text-[var(--warning)]" />
                      )}
                      {label}
                    </span>
                    <span className="font-mono text-[9.5px] opacity-70">{list.length}</span>
                  </div>
                  <div className="space-y-0.5">
                    {list.map((s) => {
                      const active = sessionId === s.id;
                      const isRunning = isSessRunning(s);
                      const isCompletedUnread = isSessUnread(s);
                      const isRenaming = renamingId === s.id;
                      const sCtx = sessionCtxById[s.id] || s.context_len || 0;
                      const sCtxLabel =
                        sCtx >= 1000
                          ? `${(sCtx / 1000).toFixed(sCtx >= 10000 ? 0 : 1)}k`
                          : sCtx > 0
                          ? `${sCtx}`
                          : "";
                      return (
                        <div
                          key={s.id}
                          data-session-running={isRunning ? "true" : "false"}
                          onClick={() => {
                            if (!isRenaming) openSession(s.id);
                          }}
                          className={`group relative flex items-center justify-between gap-1.5 px-2.5 py-1.5 rounded-lg cursor-pointer text-[12.5px] border transition ${
                            active
                              ? "bg-[var(--bg-active)] border-[var(--border)] text-[var(--text-primary)] font-medium"
                              : isRunning
                              ? "bg-[var(--accent-soft)]/50 border-[var(--accent-border)]/60 text-[var(--text-primary)]"
                              : "border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                          }`}
                        >
                          {active && (
                            <span className="absolute left-0 top-1.5 bottom-1.5 w-[2.5px] rounded-r-full bg-[var(--accent)]" />
                          )}
                          {isRenaming ? (
                            <div
                              className="flex items-center gap-1 flex-1 min-w-0"
                              onClick={(e) => e.stopPropagation()}
                            >
                              <input
                                autoFocus
                                value={renameDraft}
                                onChange={(e) => setRenameDraft(e.target.value)}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter") {
                                    e.preventDefault();
                                    renameEscRef.current = true;
                                    commitRenameSession(s);
                                  } else if (e.key === "Escape") {
                                    e.preventDefault();
                                    renameEscRef.current = true;
                                    cancelRenameSession();
                                  }
                                }}
                                onBlur={() => {
                                  if (renameEscRef.current) {
                                    renameEscRef.current = false;
                                    return;
                                  }
                                  commitRenameSession(s);
                                }}
                                className="w-full min-w-0 bg-[var(--bg-canvas)] border border-[var(--accent-border)] rounded-md px-2 py-0.5 text-[12px] text-[var(--text-primary)] outline-none"
                              />
                            </div>
                          ) : (
                            <>
                              <span className="truncate flex-1 flex items-center gap-1.5">
                                {isRunning ? (
                                  <span
                                    className="relative inline-flex items-center justify-center w-3.5 h-3.5 shrink-0"
                                    title="Model bu sohbette çalışıyor"
                                  >
                                    <svg
                                      viewBox="0 0 20 20"
                                      className="w-3.5 h-3.5 animate-spin text-[var(--accent-text)]"
                                      fill="none"
                                    >
                                      <circle
                                        cx="10"
                                        cy="10"
                                        r="7.5"
                                        stroke="currentColor"
                                        strokeOpacity="0.22"
                                        strokeWidth="2.2"
                                      />
                                      <path
                                        d="M10 2.5a7.5 7.5 0 0 1 7.5 7.5"
                                        stroke="currentColor"
                                        strokeWidth="2.2"
                                        strokeLinecap="round"
                                      />
                                    </svg>
                                  </span>
                                ) : (
                                  <MessageSquare
                                    className={`w-3 h-3 shrink-0 ${
                                      active ? "text-[var(--accent-text)]" : "text-[var(--text-muted)]/70"
                                    }`}
                                  />
                                )}
                                <span className="truncate">{s.title || "Yeni sohbet"}</span>
                              </span>
                              {isRunning ? (
                                <span
                                  className="text-[9.5px] font-medium text-[var(--accent-text)] shrink-0 group-hover:hidden animate-pulse"
                                  title="Model yanıt üretiyor"
                                >
                                  Çalışıyor
                                </span>
                              ) : isCompletedUnread ? (
                                <span
                                  className="inline-flex items-center gap-1 text-[9.5px] font-medium text-[var(--ok)] shrink-0 group-hover:hidden"
                                  title="Arka plandaki yanıt hazır"
                                >
                                  <span className="w-1.5 h-1.5 rounded-full bg-[var(--ok)]" />
                                  Hazır
                                </span>
                              ) : sCtxLabel ? (
                                <span
                                  className="text-[10px] font-mono tabular text-[var(--text-muted)] shrink-0 group-hover:hidden"
                                  title={`Son context: ${sCtx.toLocaleString()} token`}
                                >
                                  {sCtxLabel}
                                </span>
                              ) : null}
                              <div className="hidden group-hover:flex items-center gap-0.5 shrink-0">
                                <button
                                  type="button"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    toggleStarSession(s);
                                  }}
                                  className={`p-1 rounded-md transition cursor-pointer ${
                                    s.starred
                                      ? "text-[var(--warning)] hover:bg-[var(--bg-hover)]"
                                      : "text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                                  }`}
                                  title={s.starred ? "Yıldızı kaldır" : "Yıldızla"}
                                >
                                  <Star className={`w-3.5 h-3.5 ${s.starred ? "fill-current" : ""}`} />
                                </button>
                                <button
                                  type="button"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    startRenameSession(s);
                                  }}
                                  className="p-1 rounded-md text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] transition cursor-pointer"
                                  title="Yeniden adlandır"
                                >
                                  <Pencil className="w-3.5 h-3.5" />
                                </button>
                                <button
                                  type="button"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    requestDeleteSession(s);
                                  }}
                                  className="p-1 rounded-md text-[var(--text-muted)] hover:bg-[var(--danger-soft)] hover:text-[var(--danger-text)] transition cursor-pointer"
                                  title="Sohbeti sil"
                                >
                                  <Trash2 className="w-3.5 h-3.5" />
                                </button>
                              </div>
                            </>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </div>
              ));
          })()}
        </div>

        <KaggleJobsWidget toast={toast} />

        <div className="border-t border-[var(--border)] px-2.5 py-2 shrink-0">
          <div className="px-1.5 pb-1.5 pt-0.5 flex items-center justify-between text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
            <span>Yönetim</span>
            <span className="font-mono text-[9.5px] opacity-70">Ctrl+K</span>
          </div>
          <div className="rounded-xl bg-[var(--bg-canvas)]/60 border border-[var(--border-subtle)] p-1 space-y-0.5">
            <button
              type="button"
              onClick={async () => {
                let target = "calismalar";
                if (sessionId) {
                  try {
                    const sb = await fetch(`/api/sessions/${encodeURIComponent(sessionId)}/sandbox`, {
                      headers: getAuthHeaders(),
                    }).then((r) => r.json());
                    if (sb?.exists && sb?.path) target = sb.path;
                  } catch {}
                }
                fetch("/api/reveal-file", {
                  method: "POST",
                  headers: { "Content-Type": "application/json", ...getAuthHeaders() },
                  body: JSON.stringify({ path: target }),
                }).catch(() => {});
              }}
              title="Aktif sohbetin sandbox klasörünü (yoksa tüm calismalar/ klasörünü) Explorer'da aç"
              className="group w-full flex items-center gap-2.5 px-2 py-1.5 rounded-lg text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-surface)] transition cursor-pointer"
            >
              <FolderOpen className="w-3.5 h-3.5 text-amber-400/80 group-hover:text-amber-300 transition shrink-0" />
              <span className="flex-1 text-left truncate">Çalışmalar Klasörü</span>
            </button>
            {SIDEBAR_TOOLS.map((t) => {
              const Icon = t.icon;
              return (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => openStudio(t.id)}
                  className="group w-full flex items-center gap-2.5 px-2 py-1.5 rounded-lg text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-surface)] transition cursor-pointer"
                >
                  <Icon className="w-3.5 h-3.5 text-[var(--text-muted)] group-hover:text-[var(--accent-text)] transition shrink-0" />
                  <span className="flex-1 text-left truncate">{t.label}</span>
                  {t.dot !== undefined && (
                    <StatusDot state={t.dot ? "on" : "off"} className="w-1.5 h-1.5 shrink-0" />
                  )}
                </button>
              );
            })}
          </div>
        </div>

        <button
          type="button"
          onClick={() => openStudio("system")}
          className="border-t border-[var(--border)] px-3.5 py-2.5 flex items-center justify-between gap-2 shrink-0 hover:bg-[var(--bg-hover)] transition cursor-pointer text-left"
          title="Sistem & Konsol durumunu aç"
        >
          <div className="flex items-center gap-2 min-w-0">
            <StatusDot
              state={agentUp && modelUp ? "on" : agentUp ? "warn" : "off"}
              className="w-2 h-2 shrink-0"
            />
            <span className="text-[11.5px] font-medium text-[var(--text-secondary)] truncate">
              {agentUp
                ? modelUp
                  ? `Hazır${activeEngineLabel ? ` · ${activeEngineLabel}` : ""}`
                  : "Model Bekleniyor"
                : "Köprü Kapalı"}
            </span>
          </div>
          <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
        </button>
      </motion.aside>
    </>
  );
}
