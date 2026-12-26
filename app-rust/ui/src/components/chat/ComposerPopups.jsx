import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { CornerDownRight, FileCode2, Pencil, X } from "lucide-react";
import { EASE_OUT_EXPO, SPRING_SNAPPY } from "../MotionPrimitives.jsx";

export default function ComposerPopups({ ctx }) {
  const {
    atFiles, atIdx, atOpen, cancelQueuedPrompt, filteredCommands,
    inputRef, pickWorkspaceFile, queuedItems, runBuiltinSlashCommand,
    setAtIdx, setInput, setSlashIdx, setSlashOpen, slashIdx,
    slashNavByKeyRef, slashOpen, slashPopRef, steerMessage,
  } = ctx;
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
                  className="glass-panel absolute bottom-full left-0 right-0 mb-2.5 max-h-72 overflow-y-auto rounded-2xl p-1.5 z-40"
                >
                  <div className="px-2.5 py-1.5 flex items-center justify-between text-[10px] font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
                    <span>Hızlı Komutlar (/)</span>
                    <span className="font-mono normal-case text-[var(--text-muted)]">↑↓ seç · Enter çalıştır</span>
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
                            : "border border-transparent hover:bg-white/[0.05]"
                        }`}
                      >
                        <div className="flex items-center gap-2.5 min-w-0">
                          <span className="font-mono font-semibold text-[var(--accent-text)] shrink-0">
                            /{cmd.key}
                          </span>
                          <span className="text-[var(--text-secondary)] truncate">{cmd.desc}</span>
                        </div>
                        {cmd.badge && (
                          <span className="text-[10px] font-mono px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)]/45 border border-[var(--border-subtle)] text-[var(--text-muted)] shrink-0">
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
                  key="at-file-menu"
                  initial={{ opacity: 0, y: 8, scale: 0.98 }}
                  animate={{ opacity: 1, y: 0, scale: 1 }}
                  exit={{ opacity: 0, y: 6, scale: 0.98 }}
                  transition={SPRING_SNAPPY}
                  className="glass-panel absolute bottom-full left-0 right-0 mb-2.5 max-h-64 overflow-y-auto rounded-2xl p-1.5 z-40"
                >
                  <div className="px-2.5 py-1.5 flex items-center justify-between text-[10px] font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
                    <span className="inline-flex items-center gap-1.5">
                      <FileCode2 className="w-3 h-3 text-[var(--accent-text)]" />
                      Sembol & Dosya Referansı (@)
                    </span>
                    <span className="font-mono opacity-75">Enter seç · Esc kapat</span>
                  </div>
                  {atFiles.length === 0 ? (
                    <div className="px-3 py-3 text-xs text-[var(--text-muted)] text-center">
                      Eşleşen sembol veya dosya bulunamadı.
                    </div>
                  ) : (
                    atFiles.map((f, i) => (
                      <button
                        key={f.isSymbol ? `sym:${f.path}:${f.line}:${f.name}` : f.path}
                        type="button"
                        data-testid={f.isSymbol ? "at-symbol-item" : "at-file-item"}
                        onClick={() => pickWorkspaceFile(f)}
                        className={`w-full text-left px-3 py-1.5 rounded-xl flex items-center justify-between gap-2 text-xs font-mono cursor-pointer transition ${
                          i === atIdx
                            ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                            : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                        }`}
                      >
                        {f.isSymbol ? (
                          <>
                            <span className="inline-flex items-center gap-1.5 min-w-0">
                              <span className="px-1.5 py-0.5 rounded bg-sky-500/20 text-sky-300 text-[9.5px] uppercase font-bold shrink-0">
                                {f.kind}
                              </span>
                              <span className="font-semibold truncate">{f.name}</span>
                              <span className="text-[10px] opacity-60 truncate">
                                {f.rel}:{f.line}
                              </span>
                            </span>
                            <span className="text-[10px] text-emerald-300/80 shrink-0">sembol</span>
                          </>
                        ) : (
                          <>
                            <span className="truncate">{f.rel}</span>
                            <span className="text-[10px] opacity-65 shrink-0">
                              {Math.max(1, Math.round((f.size || 0) / 1024))} KB
                            </span>
                          </>
                        )}
                      </button>
                    ))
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
                  className="mb-2 flex flex-wrap items-center justify-end gap-1.5"
                >
                  <span className="text-[10.5px] font-mono uppercase tracking-wider text-[var(--text-muted)] px-1">
                    Kuyruk ({queuedItems.length}):
                  </span>
                  {queuedItems.map((it) => (
                    <span
                      key={it.id}
                      className="glass-btn inline-flex items-center gap-1.5 pl-2.5 pr-1.5 py-1 rounded-xl text-[11px] max-w-[360px]"
                    >
                      <span className="truncate text-[var(--text-secondary)]">{it.content}</span>
                      <button
                        type="button"
                        onClick={() => steerMessage?.(it.content, it.id)}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg text-[10.5px] font-medium bg-[var(--accent-soft)] text-[var(--accent-text)] hover:brightness-110 cursor-pointer shrink-0 transition"
                        title="Mevcut işlemi durdurup bu mesajı hemen gönder"
                      >
                        <CornerDownRight className="w-3 h-3" />
                        <span>Mesajı yönlendir</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          cancelQueuedPrompt(it.id);
                          setInput(it.content);
                          setTimeout(() => inputRef.current?.focus(), 20);
                        }}
                        className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 p-0.5"
                        title="Düzenle"
                      >
                        <Pencil className="w-3 h-3" />
                      </button>
                      <button
                        type="button"
                        onClick={() => cancelQueuedPrompt(it.id)}
                        className="text-[var(--text-muted)] hover:text-[var(--danger-text)] cursor-pointer shrink-0 p-0.5"
                        title="Kuyruktan çıkar"
                      >
                        <X className="w-3 h-3" />
                      </button>
                    </span>
                  ))}
                </motion.div>
              )}
            </AnimatePresence>

    </>
  );
}
