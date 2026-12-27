import ComposerPopups from "./ComposerPopups.jsx";
import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Plus, ArrowUp, ArrowDown, Square, X, Mic, MicOff } from "lucide-react";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";
import { EffortToggle } from "./ChatWidgets.jsx";
import ContextRing from "./ContextRing.jsx";
import TodoDock from "./TodoDock.jsx";
import FileChangesDock from "./FileChangesDock.jsx";

export default function ChatComposer({ ctx }) {
  const { activeCtx, atFiles, atIdx, atOpen, attachAnyFile, attachedDocs, attachImageFile, attachUrl, cancelQueuedPrompt, commandsList, compacting, currentSessionCtx, diffDismissedBySession, diffFile, effort, enqueuePrompt, fileRef, filteredCommands, input, inputRef, listening, liveMetrics, markPathsReverted, messages, onAcceptOrDismissDiff, openDiffDrawer, pickWorkspaceFile, queuedItems, revertedPaths, runBuiltinSlashCommand, runCompactSession, scrollToBottom, sendMessage, sessionId, setAtIdx, setAtOpen, setAtQuery, setAttachedDocs, setAttachUrl, setEffort, setInput, setSlashIdx, setSlashOpen, showScrollDown, slashBtnRef, slashIdx, slashNavByKeyRef, slashOpen, slashPopRef, slots, steerMessage, stopStream, streaming, toast, todos, toggleMic, tokenMeta } = ctx;
  return (
    <>
        <div className="px-4 pb-3.5 pt-2 shrink-0 composer-fade relative z-20">
          <div className="max-w-[760px] mx-auto relative">
            <AnimatePresence>
              {showScrollDown && (
                <motion.button
                  key="scroll-to-bottom"
                  type="button"
                  onClick={() => scrollToBottom("smooth")}
                  initial={{ opacity: 0, y: 8, scale: 0.9 }}
                  animate={{ opacity: 1, y: 0, scale: 1 }}
                  exit={{ opacity: 0, y: 8, scale: 0.9 }}
                  transition={SPRING_SNAPPY}
                  whileHover={{ y: -1, scale: 1.04 }}
                  whileTap={{ scale: 0.94 }}
                  title="En alta in"
                  aria-label="En alta in"
                  className="glass-panel absolute -top-12 left-1/2 -translate-x-1/2 w-8 h-8 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] flex items-center justify-center z-30 cursor-pointer transition-colors"
                >
                  <ArrowDown className="w-4 h-4" />
                </motion.button>
              )}
            </AnimatePresence>
            <TodoDock todos={todos} streaming={streaming} />
            <FileChangesDock
              sessionId={sessionId}
              messages={messages}
              streaming={streaming}
              diffFile={diffFile}
              onOpenDiff={openDiffDrawer}
              revertedPaths={revertedPaths}
              onMarkReverted={markPathsReverted}
              dismissedSig={diffDismissedBySession?.[sessionId || "__none__"] || ""}
              onAcceptOrDismiss={onAcceptOrDismissDiff}
              toast={toast}
            />
            <ComposerPopups ctx={ctx} />
            <div className="composer-dock rounded-[24px] flex flex-col">
              <AnimatePresence>
                {attachUrl && (
                  <motion.div
                    key="attach-preview"
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: "auto" }}
                    exit={{ opacity: 0, height: 0 }}
                    transition={SPRING_SNAPPY}
                    className="px-4 pt-3.5 overflow-hidden"
                  >
                    <div className="glass-btn inline-flex items-center gap-2.5 p-1.5 pr-2.5 rounded-xl">
                      <img
                        src={attachUrl}
                        alt="ek"
                        className="h-11 w-11 object-cover rounded-lg border border-[var(--border)]"
                      />
                      <div className="text-left">
                        <div className="text-[11.5px] font-medium text-[var(--text-primary)]">
                          Ekli görsel
                        </div>
                        <div className="text-[10px] text-[var(--text-muted)]">
                          Mesajla birlikte gönderilecek
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => setAttachUrl("")}
                        className="ml-1 w-6 h-6 rounded-lg hover:bg-[var(--bg-hover)] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
                        title="Görseli kaldır"
                      >
                        <X className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </motion.div>
                )}
                {attachedDocs.length > 0 && (
                  <motion.div
                    key="attach-docs"
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: "auto" }}
                    exit={{ opacity: 0, height: 0 }}
                    transition={SPRING_SNAPPY}
                    className="px-4 pt-3 flex flex-wrap gap-1.5 overflow-hidden"
                  >
                    {attachedDocs.map((doc) => {
                      const docKey = doc.key || doc.path || doc.filename;
                      const docLabel = doc.label || doc.filename;
                      return (
                      <div
                        key={docKey}
                        className="glass-btn-accent inline-flex items-center gap-2 px-2.5 py-1 rounded-xl text-xs"
                      >
                        <span className="font-mono font-medium text-[var(--accent-text)] truncate max-w-[220px]" title={docLabel}>
                          📎 {docLabel}
                        </span>
                        <span className="text-[10px] text-[var(--text-muted)] font-mono">
                          {doc.chars} krk
                        </span>
                        <button
                          type="button"
                          onClick={() =>
                            setAttachedDocs((prev) =>
                              prev.filter((d) => (d.key || d.path || d.filename) !== docKey)
                            )
                          }
                          className="p-0.5 rounded hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                          title="Dosyayı kaldır"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      </div>
                      );
                    })}
                  </motion.div>
                )}
              </AnimatePresence>

              <textarea
                ref={inputRef}
                rows={1}
                value={input}
                onChange={(e) => {
                  const val = e.target.value;
                  setInput(val);
                  e.target.style.height = "auto";
                  e.target.style.height = Math.min(220, e.target.scrollHeight) + "px";
                  const isSlash = val.startsWith("/") && !val.includes(" ");
                  setSlashOpen(isSlash);
                  if (isSlash) {
                    setSlashIdx(0);
                    setAtOpen(false);
                  } else {
                    const atMatch = /(?:^|\s)@([^\s@]*)$/.exec(val);
                    if (atMatch) {
                      setAtOpen(true);
                      setAtQuery(atMatch[1] || "");
                    } else {
                      setAtOpen(false);
                    }
                  }
                }}
                onPaste={(e) => {
                  const items = Array.from(e.clipboardData?.items || []);
                  const imgItem = items.find((it) => it.type && it.type.startsWith("image/"));
                  if (imgItem) {
                    const f = imgItem.getAsFile();
                    if (f) {
                      e.preventDefault();
                      attachImageFile(f);
                    }
                  }
                }}
                onKeyDown={(e) => {
                  if (atOpen && atFiles.length > 0) {
                    if (e.key === "ArrowDown") {
                      e.preventDefault();
                      setAtIdx((i) => (Math.min(Math.max(0, i), atFiles.length - 1) + 1) % atFiles.length);
                      return;
                    }
                    if (e.key === "ArrowUp") {
                      e.preventDefault();
                      setAtIdx((i) => (Math.min(Math.max(0, i), atFiles.length - 1) - 1 + atFiles.length) % atFiles.length);
                      return;
                    }
                    if (e.key === "Enter" || e.key === "Tab") {
                      e.preventDefault();
                      const picked = atFiles[Math.min(atIdx, atFiles.length - 1)];
                      if (picked) pickWorkspaceFile(picked);
                      return;
                    }
                    if (e.key === "Escape") {
                      e.preventDefault();
                      setAtOpen(false);
                      return;
                    }
                  }
                  if (slashOpen && filteredCommands.length > 0) {
                    if (e.key === "ArrowDown") {
                      e.preventDefault();
                      slashNavByKeyRef.current = true;
                      setSlashIdx((i) => (i + 1) % filteredCommands.length);
                      return;
                    }
                    if (e.key === "ArrowUp") {
                      e.preventDefault();
                      slashNavByKeyRef.current = true;
                      setSlashIdx((i) => (i - 1 + filteredCommands.length) % filteredCommands.length);
                      return;
                    }
                    if (e.key === "Enter" || e.key === "Tab") {
                      e.preventDefault();
                      const picked = filteredCommands[Math.min(slashIdx, filteredCommands.length - 1)];
                      if (picked) {
                        setSlashOpen(false);
                        setSlashIdx(0);
                        if (e.key === "Enter" && picked.kind === "action") {
                          setInput("");
                          runBuiltinSlashCommand(picked.key);
                        } else {
                          setInput(`/${picked.key} `);
                        }
                      }
                      return;
                    }
                    if (e.key === "Escape") {
                      e.preventDefault();
                      setSlashOpen(false);
                      return;
                    }
                  }
                  if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    if (streaming && input.trim()) {
                      enqueuePrompt(input);
                    } else {
                      sendMessage();
                    }
                  }
                }}
                placeholder="Minus'a bir şey sor… (/ komut · @ dosya)"
                className="w-full min-w-0 bg-transparent text-[14.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none resize-none leading-relaxed min-h-[46px] max-h-[220px] px-4 pt-3.5 pb-2"
              />

              <div className="flex items-center justify-between gap-2 px-3 pb-3 pt-1">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => fileRef.current?.click()}
                    className="glass-btn h-8 px-2.5 rounded-full flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0"
                    title="Görsel veya belge ekle (PDF, DOCX, TXT, kod · sürükle-bırak · Ctrl+V)"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    <span className="hidden sm:inline">Ekle</span>
                  </button>
                  <input
                    ref={fileRef}
                    type="file"
                    multiple
                    accept="image/*,.pdf,.docx,.txt,.md,.rs,.js,.jsx,.ts,.tsx,.py,.cs,.json,.yaml,.yml,.toml,.csv,.html,.css,.sql"
                    hidden
                    onChange={(e) => {
                      const files = Array.from(e.target.files || []);
                      e.target.value = "";
                      for (const f of files) attachAnyFile(f);
                    }}
                  />
                  {commandsList.length > 0 && (
                    <button
                      ref={slashBtnRef}
                      type="button"
                      onClick={() => {
                        setSlashOpen((v) => !v);
                        setSlashIdx(0);
                        inputRef.current?.focus();
                      }}
                      className={`h-8 px-2.5 rounded-full flex items-center gap-1 text-[11.5px] font-medium cursor-pointer shrink-0 ${
                        slashOpen
                          ? "glass-btn-accent"
                          : "glass-btn text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      }`}
                      title="Hızlı komutları aç (/)"
                    >
                      <span className="font-mono text-[12px]">/</span>
                      <span className="hidden sm:inline">Komutlar</span>
                    </button>
                  )}

                </div>

                <div className="flex items-center gap-1.5">
                  <EffortToggle
                    value={effort}
                    onChange={setEffort}
                    disabled={streaming}
                  />
                  <ContextRing
                    streaming={streaming}
                    slots={slots}
                    sessionCtx={currentSessionCtx}
                    maxCtx={activeCtx}
                    cloudActive={Boolean(ctx?.status?.active?.cloud_provider)}
                    messages={messages}
                    cachedTokens={liveMetrics.cached || 0}
                    onCompact={runCompactSession}
                    compacting={compacting}
                    canCompact={Boolean(sessionId && messages.length >= 2)}
                  />
                  <button
                    type="button"
                    onClick={toggleMic}
                    className={`w-8 h-8 rounded-full flex items-center justify-center cursor-pointer shrink-0 transition ${
                      listening
                        ? "glass-btn-accent animate-pulse"
                        : "glass-btn text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    }`}
                    title={
                      listening
                        ? "Dinlemeyi durdur"
                        : "Mikrofonla yaz (Whisper / Tarayıcı STT)"
                    }
                  >
                    {listening ? <MicOff className="w-3.5 h-3.5" /> : <Mic className="w-3.5 h-3.5" />}
                  </button>
                  <AnimatePresence mode="wait" initial={false}>
                    {streaming && !input.trim() ? (
                      <motion.button
                        key="stop-btn"
                        type="button"
                        initial={{ opacity: 0, scale: 0.8 }}
                        animate={{ opacity: 1, scale: 1 }}
                        exit={{ opacity: 0, scale: 0.8 }}
                        whileHover={{ scale: 1.05 }}
                        whileTap={{ scale: 0.92 }}
                        transition={SPRING_SNAPPY}
                        onClick={stopStream}
                        style={{ background: "var(--text-primary)", color: "var(--bg-canvas)" }}
                        className="w-8 h-8 rounded-full flex items-center justify-center hover:opacity-90 cursor-pointer shrink-0"
                        title="Durdur"
                      >
                        <Square className="w-3 h-3 fill-current" />
                      </motion.button>
                    ) : streaming ? (
                      <motion.button
                        key="queue-send-btn"
                        type="button"
                        initial={{ opacity: 0, scale: 0.8 }}
                        animate={{ opacity: 1, scale: 1 }}
                        exit={{ opacity: 0, scale: 0.8 }}
                        whileHover={{ scale: 1.05 }}
                        whileTap={{ scale: 0.92 }}
                        transition={SPRING_SNAPPY}
                        onClick={() => enqueuePrompt(input)}
                        style={{
                          background: "var(--accent)",
                          color: "var(--accent-fg)",
                          boxShadow: "0 2px 10px var(--accent-soft)",
                        }}
                        className="w-8 h-8 rounded-full flex items-center justify-center hover:brightness-110 cursor-pointer shrink-0 transition"
                        title="Kuyruğa gönder / Yönlendir (Enter)"
                      >
                        <ArrowUp className="w-4 h-4 stroke-[2.5]" />
                      </motion.button>
                    ) : (
                      <motion.button
                        key="send-btn"
                        type="button"
                        initial={{ opacity: 0, scale: 0.8 }}
                        animate={{ opacity: 1, scale: 1 }}
                        exit={{ opacity: 0, scale: 0.8 }}
                        whileHover={!input.trim() && !attachUrl && attachedDocs.length === 0 ? undefined : { scale: 1.05 }}
                        whileTap={!input.trim() && !attachUrl && attachedDocs.length === 0 ? undefined : { scale: 0.92 }}
                        transition={SPRING_SNAPPY}
                        onClick={() => sendMessage()}
                        disabled={!input.trim() && !attachUrl && attachedDocs.length === 0}
                        style={{
                          background: "var(--accent)",
                          color: "var(--accent-fg)",
                          boxShadow:
                            input.trim() || attachUrl || attachedDocs.length > 0
                              ? "0 2px 10px var(--accent-soft)"
                              : undefined,
                        }}
                        className="w-8 h-8 rounded-full flex items-center justify-center hover:brightness-110 disabled:opacity-30 cursor-pointer shrink-0 transition"
                        title="Gönder (Enter)"
                      >
                        <ArrowUp className="w-4 h-4 stroke-[2.5]" />
                      </motion.button>
                    )}
                  </AnimatePresence>
                </div>
              </div>
            </div>

            <div className="text-center text-[10.5px] text-[var(--text-muted)] mt-2">
              {tokenMeta || "Enter gönder · Shift+Enter yeni satır · Ctrl+V görsel yapıştır · Ctrl+K Stüdyo"}
            </div>
          </div>
        </div>
    </>
  );
}
