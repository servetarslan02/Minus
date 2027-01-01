import React, { useEffect, useRef } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { CornerDownRight, FileCode2, Pencil, X } from "lucide-react";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";

export default function ComposerPopups({ ctx }) {
  const {
    atFiles, atIdx, atOpen, cancelQueuedPrompt, compacting, filteredCommands,
    inputRef, modelLoading, pickWorkspaceFile, queuedItems, runBuiltinSlashCommand,
    setAtIdx, setInput, setSlashIdx, setSlashOpen, slashIdx,
    slashOpen, slashPopRef, steerMessage,
  } = ctx;

  const atPopRef = useRef(null);
  const atHoverRef = useRef(false);

  useEffect(() => {
    if (!atOpen) return;
    if (atHoverRef.current) {
      atHoverRef.current = false;
      return;
    }
    const container = atPopRef.current;
    if (!container || atFiles.length === 0) return;
    const clampedIdx = Math.min(Math.max(0, atIdx), atFiles.length - 1);
    if (clampedIdx === 0) {
      container.scrollTop = 0;
      return;
    }
    const el = container.querySelector(`[data-at-idx="${clampedIdx}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [atOpen, atIdx, atFiles.length]);

  return (
    <>
            <AnimatePresence>
              {slashOpen && filteredCommands.length > 0 && (
                <motion.div
                  ref={slashPopRef}
                  key="slash-menu"
                  initial={{ opacity: 0, y: 8, scale: 0.98 }}
                  animate={{ opacity: 1, y: 0, scale: 1 }}
                  exit={{ opacity: 0, y: 6, scale: 0.98 }}
                  transition={SPRING_SNAPPY}
                  className="glass-panel backdrop-blur-xl absolute bottom-full left-0 right-0 mb-2.5 max-h-72 overflow-y-auto rounded-2xl p-1.5 space-y-0.5 z-40"
                >
                  <div className="px-2.5 py-1.5 flex items-center justify-between text-[12.5px] font-semibold text-[var(--text-primary)]">
                    <span>Komutlar</span>
                    <span className="font-normal text-[12px] text-[var(--text-muted)]">Ok tuşlarıyla seç, Enter ile çalıştır</span>
                  </div>
                  {filteredCommands.map((cmd, ci) => {
                    const isSel = ci === Math.min(slashIdx, filteredCommands.length - 1);
                    return (
                      <button
                        key={cmd.key}
                        data-slash-idx={ci}
                        type="button"
                        onMouseEnter={() => setSlashIdx(ci)}
                        onClick={() => {
                          setSlashOpen(false);
                          setSlashIdx(0);
                          if (cmd.kind === "action") {
                            setInput("");
                            runBuiltinSlashCommand(cmd.key);
                          } else {
                            setInput(`/${cmd.key} `);
                            inputRef.current?.focus();
                          }
                        }}
                        className={`w-full text-left px-3 py-2 rounded-xl text-xs flex items-center justify-between gap-2.5 cursor-pointer transition ${
                          isSel
                            ? "glass-btn-accent text-[var(--text-primary)]"
                            : "border border-transparent hover:bg-[var(--bg-hover)]"
                        }`}
                      >
                        <div className="flex items-center gap-2.5 min-w-0">
                          <span className="font-mono font-semibold text-[var(--accent-text)] shrink-0">
                            /{cmd.key}
                          </span>
                          <span className="text-[var(--text-secondary)] truncate">{cmd.desc}</span>
                        </div>
                        {cmd.badge && (
                          <span className="text-[11px] font-mono px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-muted)] shrink-0">
                            {cmd.badge}
                          </span>
                        )}
                      </button>
                    );
                  })}
                </motion.div>
              )}
            </AnimatePresence>

            <AnimatePresence>
              {atOpen && (
                <motion.div
                  ref={atPopRef}
                  key="at-file-menu"
                  initial={{ opacity: 0, y: 8, scale: 0.98 }}
                  animate={{ opacity: 1, y: 0, scale: 1 }}
                  exit={{ opacity: 0, y: 6, scale: 0.98 }}
                  transition={SPRING_SNAPPY}
                  className="glass-panel backdrop-blur-xl absolute bottom-full left-0 right-0 mb-2.5 max-h-64 overflow-y-auto rounded-2xl p-1.5 space-y-0.5 z-40"
                >
                  <div className="px-2.5 py-1.5 flex items-center justify-between text-[11px] font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
                    <span className="inline-flex items-center gap-1.5">
                      <FileCode2 className="w-3 h-3 text-[var(--accent-text)]" />
                      Dosya ya da koddan ad (@)
                    </span>
                    <span className="font-mono opacity-75">↑↓ seç · Enter ekle · Esc kapat</span>
                  </div>
                  {atFiles.length === 0 ? (
                    <div className="px-3 py-3 text-xs text-[var(--text-muted)] text-center">
                      Eşleşen dosya yok.
                    </div>
                  ) : (
                    atFiles.map((f, i) => {
                      const isSel = i === Math.min(Math.max(0, atIdx), atFiles.length - 1);
                      return (
                      <button
                        key={f.isSymbol ? `sym:${f.path}:${f.line}:${f.name}` : f.path}
                        data-at-idx={i}
                        type="button"
                        data-testid={f.isSymbol ? "at-symbol-item" : "at-file-item"}
                        onMouseEnter={() => {
                          atHoverRef.current = true;
                          setAtIdx(i);
                        }}
                        onClick={() => pickWorkspaceFile(f)}
                        className={`w-full text-left px-3 py-2 rounded-xl flex items-center justify-between gap-2 text-xs font-mono cursor-pointer transition ${
                          isSel
                            ? "glass-btn-accent text-[var(--text-primary)]"
                            : "border border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                        }`}
                      >
                        {f.isSymbol ? (
                          <>
                            <span className="inline-flex items-center gap-1.5 min-w-0">
                              <span className="px-1.5 py-0.5 rounded bg-[var(--accent-soft)] text-[var(--accent-text)] text-[11px] uppercase font-bold shrink-0">
                                {f.kind}
                              </span>
                              <span className="font-semibold truncate">{f.name}</span>
                              <span className="text-[11px] opacity-60 truncate">
                                {f.rel}:{f.line}
                              </span>
                            </span>
                            <span className="text-[11px] text-[var(--success-text)] shrink-0">sembol</span>
                          </>
                        ) : (
                          <>
                            <span className="truncate">{f.rel}</span>
                            <span className="text-[11px] opacity-65 shrink-0">
                              {Math.max(1, Math.round((f.size || 0) / 1024)).toLocaleString("tr-TR")} KB
                            </span>
                          </>
                        )}
                      </button>
                      );
                    })
                  )}
                </motion.div>
              )}
              {queuedItems.length > 0 && (
                <motion.div
                  key="queue-strip"
                  initial={{ opacity: 0, y: 4 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={{ opacity: 0, y: 4 }}
                  transition={SPRING_SNAPPY}
                  className="mb-2 w-full rounded-2xl glass-panel px-2.5 py-2 flex flex-col gap-1.5"
                >
                  <div className="flex items-center justify-between gap-2 px-1">
                    <span className="text-[11px] font-mono uppercase tracking-wider text-[var(--text-muted)]">
                      Mesaj Kuyruğu ({queuedItems.length})
                    </span>
                    <span className="text-[11px] text-[var(--text-muted)]/80">
                      {compacting
                        ? "Sıkıştırma bitince sırayla gönderilir"
                        : modelLoading
                          ? "Model yüklenince sırayla gönderilir"
                          : "Yanıt bitince sırayla gönderilir"}
                    </span>
                  </div>
                  <div className="flex flex-col gap-1.5 w-full">
                    {queuedItems.map((it) => (
                      <div
                        key={it.id}
                        className="glass-btn w-full flex items-center justify-between gap-2.5 pl-3 pr-1.5 py-1.5 rounded-xl text-[12px] min-w-0"
                      >
                        <span
                          className="flex-1 min-w-0 truncate text-[var(--text-primary)]"
                          title={it.content}
                        >
                          {it.content}
                        </span>
                        <div className="flex items-center gap-1 shrink-0">
                          {!compacting && !modelLoading && (
                            <button
                              type="button"
                              onClick={() => steerMessage?.(it.content, it.id)}
                              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-medium bg-[var(--accent-soft)] text-[var(--accent-text)] hover:brightness-110 cursor-pointer shrink-0 transition"
                              title="Süren yanıtı durdurur ve bu mesajı hemen gönderir"
                            >
                              <CornerDownRight className="w-3 h-3" />
                              <span>Hemen gönder</span>
                            </button>
                          )}
                          <button
                            type="button"
                            onClick={() => {
                              cancelQueuedPrompt(it.id);
                              setInput((draft) => (draft.trim() ? `${draft.trimEnd()}\n${it.content}` : it.content));
                              setTimeout(() => inputRef.current?.focus(), 20);
                            }}
                            className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 p-1 rounded-lg hover:bg-[var(--bg-hover)] transition"
                            title="Düzenle"
                            aria-label="Düzenle"
                          >
                            <Pencil className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            onClick={() => cancelQueuedPrompt(it.id)}
                            className="text-[var(--text-muted)] hover:text-[var(--danger-text)] cursor-pointer shrink-0 p-1 rounded-lg hover:bg-[var(--bg-hover)] transition"
                            title="Kuyruktan çıkar"
                            aria-label="Kuyruktan çıkar"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                </motion.div>
              )}
            </AnimatePresence>

    </>
  );
}
