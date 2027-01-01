import ComposerPopups from "./ComposerPopups.jsx";
import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Plus, ArrowRight, ArrowDown, Square, X, Mic, MicOff, Paperclip, Globe, Video, ChevronDown, ChevronRight } from "lucide-react";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";
import { api } from "../../api.js";
import { Badge } from "../ui.jsx";
import ModelBrandIcon from "../ModelBrandIcon.jsx";
import { EffortToggle } from "./ChatWidgets.jsx";
import CharacterPicker from "./CharacterPicker.jsx";
import ContextRing from "./ContextRing.jsx";
import { traitsOf } from "../../utils/modelSettings.js";
import { activeTitle, isActiveModel, modelTitle, pickModels } from "../../utils/pickModels.js";
import { buildPromptHistory, loadInputHistory, pushInputHistory, stepInputHistory } from "../../utils/inputHistory.js";

/** Aramasız açılışta çizilen en çok model; gerisi aramayla bulunur. */
const FIRST_MODELS = 40;
/** Bundan çok model varsa arama kutusu gelir. */
const MANY_MODELS = 6;

/** Model seçme listesi: kullanılan en üstte, dosyası eksik olanlar en altta. */
function ModelList({ models, activeModel, onPick }) {
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const listRef = useRef(null);
  const total = models.filter((m) => m.kind !== "embedding").length;
  const found = pickModels(models, activeModel, query);
  const shown = found.slice(0, FIRST_MODELS);
  const sel = Math.min(at, shown.length - 1);
  const onKeyDown = (e) => {
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (step && shown.length) {
      e.preventDefault();
      const next = (sel + step + shown.length) % shown.length;
      setAt(next);
      listRef.current?.querySelector(`[data-idx="${next}"]`)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter" && e.target.tagName === "INPUT") {
      e.preventDefault();
      if (shown[sel]) onPick(shown[sel].model);
    }
  };
  return (
    <div onKeyDown={onKeyDown}>
      <div className="px-2.5 py-1.5 text-[11px] font-medium uppercase tracking-wider text-[var(--text-muted)]">Modeller</div>
      {total > MANY_MODELS && (
        <input
          autoFocus
          aria-label="Model ara"
          placeholder={`${total} model içinde ara…`}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setAt(0);
          }}
          className="ui-input w-full h-8 px-2.5 mb-1 rounded-lg text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
        />
      )}
      <div ref={listRef} role="listbox" aria-label="Modeller" className="space-y-0.5">
        {shown.map(({ model: m, active, note, problem }, i) => (
          <button
            key={`${m.id}-${m.path}`}
            type="button"
            role="option"
            aria-selected={active}
            data-idx={i}
            title={modelTitle(m)}
            onMouseMove={() => setAt(i)}
            onFocus={() => setAt(i)}
            onClick={() => onPick(m)}
            className={`w-full text-left px-2.5 py-2 rounded-[9px] flex items-center justify-between gap-2.5 transition cursor-pointer border ${
              active ? "bg-[var(--accent-soft)] border-[var(--accent-border)]" : i === sel ? "border-transparent bg-[var(--bg-hover)]" : "border-transparent"
            }`}
          >
            <div className="flex items-center gap-2.5 min-w-0">
              <ModelBrandIcon name={modelTitle(m)} size={18} />
              <div className="min-w-0">
                <div className="text-[12.5px] font-medium text-[var(--text-primary)] truncate">{modelTitle(m)}</div>
                <div className="text-[11px] font-mono text-[var(--text-muted)] truncate mt-0.5">{problem || note}</div>
              </div>
            </div>
            {problem ? <Badge tone="warn">{m.missing_on_disk ? "Diskte yok" : "Eksik"}</Badge> : active ? <Badge tone="accent">Aktif</Badge> : null}
          </button>
        ))}
        {shown.length === 0 && <p className="px-2.5 py-3 text-[12px] text-[var(--text-muted)]">{total ? `"${query}" adında model yok` : "Henüz model yok"}</p>}
        {found.length > shown.length && <p className="px-2.5 py-2 text-[11.5px] text-[var(--text-muted)]">{found.length - shown.length} model daha var, adını yazarak bul</p>}
      </div>
    </div>
  );
}

export default function ChatComposer({ ctx, padClassName = "", corner = null }) {
  const { activateModel, activeCtx, activeModel, atFiles, atIdx, atOpen, attachAnyFile, attachedDocs, attachImageFile, attachUrl, character, characterBusy, compacting, pickCharacter, currentSessionCtx, effort, enqueuePrompt, fileRef, filteredCommands, input, inputRef, listening, liveMetrics, loadModels, messages, modelLoading, modelPopOpen, modelPopRef, modelsData, openStudio, pickWorkspaceFile, runBuiltinSlashCommand, runCompactSession, scrollToBottom, sendMessage, sessionId, setAtIdx, setAtOpen, setAtQuery, setAttachedDocs, setAttachUrl, setEffort, setInput, setModelPopOpen, setSlashIdx, setSlashOpen, setSvcPopOpen, showScrollDown, slashIdx, slashNavByKeyRef, slashOpen, slots, stopStream, streaming, toast, toggleMic } = ctx;
  const queueMode = Boolean(streaming || compacting || modelLoading);
  const [storedHistory, setStoredHistory] = useState(() => loadInputHistory());
  const [plusMenuOpen, setPlusMenuOpen] = useState(false);
  const plusMenuRef = useRef(null);
  const historyNavRef = useRef({ cursor: -1, draft: "" });
  const promptHistory = useMemo(() => buildPromptHistory(messages, storedHistory), [messages, storedHistory]);

  useEffect(() => {
    if (!plusMenuOpen) return;
    const onDown = (e) => {
      if (plusMenuRef.current && !plusMenuRef.current.contains(e.target)) {
        setPlusMenuOpen(false);
      }
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  }, [plusMenuOpen]);

  // Kutunun boyu hep içindeki metinden çıkar; metin nereden gelirse gelsin (yazma, geri alma, geçmiş, ses).
  useLayoutEffect(() => {
    const box = inputRef.current;
    if (!box) return undefined;
    const fit = () => {
      box.style.height = "auto";
      box.style.height = `${Math.min(220, box.scrollHeight)}px`;
    };
    fit();
    let width = box.clientWidth;
    const seen = new ResizeObserver(() => {
      if (box.clientWidth === width) return;
      width = box.clientWidth;
      fit();
    });
    seen.observe(box);
    return () => seen.disconnect();
  }, [input, inputRef]);

  const recordSentPrompt = (txt) => {
    if (String(txt || "").trim()) {
      setStoredHistory(pushInputHistory(txt));
    }
    historyNavRef.current = { cursor: -1, draft: "" };
  };
  const focusInput = () => setTimeout(() => inputRef.current?.focus(), 30);

  const addYoutube = async () => {
    const link = String(input || "").match(/https?:\/\/(?:(?:www|m|music)\.)?(?:youtube\.com\/(?:watch\?|shorts\/|live\/|embed\/)|youtu\.be\/)[^\s]+/i);
    focusInput();
    if (!link) {
      toast?.("Önce videonun YouTube bağlantısını mesaj kutusuna yapıştır.", "info");
      return;
    }
    toast?.("Videonun yazısı alınıyor.", "info");
    try {
      const res = await api("/api/youtube/transcript", { method: "POST", body: JSON.stringify({ url: link[0] }) });
      const txt = String(res?.transcript || "").trim();
      if (!res?.ok || !txt) {
        toast?.(res?.error || "Videonun yazısı alınamadı.", "err");
        return;
      }
      const rest = txt.length > 18000 ? `\n[Yazının ilk bölümü eklendi. Tamamı için web_fetch_content: ${link[0]}]` : "";
      const text = `${res.title}\n${txt.slice(0, 18000)}${rest}`;
      setAttachedDocs((prev) => [...prev.slice(-4), { filename: `youtube-${res.video_id}.txt`, chars: text.length, text }]);
      toast?.("Videonun yazısı mesaja eklendi.");
    } catch (e) {
      toast?.(`Videonun yazısı alınamadı: ${e.message}`, "err");
    }
  };

  const modelName = activeTitle(modelsData?.models, activeModel);
  const qwen4 = !ctx?.status?.active?.cloud_provider && traitsOf((modelsData?.models || []).find((m) => isActiveModel(m, activeModel))).qwen4;

  return (
    <>
        <div className={`@container pb-3.5 pt-2 shrink-0 composer-fade relative z-20 transition-[padding] duration-200 ${padClassName}`}>
         <div className="relative">
          {corner}
          <div className="chat-col relative">
            <AnimatePresence>
              {showScrollDown && messages.length > 0 && (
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
                  data-testid="scroll-to-bottom-btn"
                  className="to-bottom absolute -top-11 left-1/2 -translate-x-1/2 w-8 h-8 rounded-full bg-[var(--bg-elevated)] border border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-active)] shadow-[0_6px_18px_rgba(0,0,0,0.45)] flex items-center justify-center z-30 cursor-pointer transition-colors"
                >
                  <ArrowDown className="w-4 h-4" />
                </motion.button>
              )}
            </AnimatePresence>
            <ComposerPopups ctx={ctx} />
            <div className="composer-dock rounded-[18px] flex flex-col">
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
                        <div className="text-[11px] text-[var(--text-muted)]">
                          Mesajla birlikte gönderilecek
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => setAttachUrl("")}
                        className="ml-1 w-6 h-6 rounded-lg hover:bg-[var(--bg-hover)] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
                        title="Görseli kaldır"
                        aria-label="Görseli kaldır"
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
                        <span className="text-[11px] text-[var(--text-muted)] font-mono">
                          {Number(doc.chars || 0).toLocaleString("tr-TR")} karakter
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
                          aria-label={`${docLabel}: kaldır`}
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
                  historyNavRef.current = { cursor: -1, draft: "" };
                  setInput(val);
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
                  if ((e.key === "ArrowUp" || e.key === "ArrowDown") && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey) {
                    const ta = e.currentTarget;
                    const selStart = ta.selectionStart ?? 0;
                    const selEnd = ta.selectionEnd ?? 0;
                    const onFirstLine = !input.slice(0, selStart).includes("\n");
                    const onLastLine = !input.slice(selEnd).includes("\n");
                    if (e.key === "ArrowUp" && onFirstLine) {
                      const res = stepInputHistory({
                        history: promptHistory,
                        cursor: historyNavRef.current.cursor,
                        draft: historyNavRef.current.draft,
                        currentInput: input,
                        direction: "up",
                      });
                      if (res.changed) {
                        e.preventDefault();
                        historyNavRef.current = { cursor: res.cursor, draft: res.draft };
                        setInput(res.nextInput);
                        requestAnimationFrame(() => {
                          if (!inputRef.current) return;
                          const pos = res.nextInput.length;
                          inputRef.current.setSelectionRange(pos, pos);
                        });
                        return;
                      }
                    } else if (e.key === "ArrowDown" && historyNavRef.current.cursor !== -1 && onLastLine) {
                      const res = stepInputHistory({
                        history: promptHistory,
                        cursor: historyNavRef.current.cursor,
                        draft: historyNavRef.current.draft,
                        currentInput: input,
                        direction: "down",
                      });
                      if (res.changed) {
                        e.preventDefault();
                        historyNavRef.current = { cursor: res.cursor, draft: res.draft };
                        setInput(res.nextInput);
                        requestAnimationFrame(() => {
                          if (!inputRef.current) return;
                          const pos = res.nextInput.length;
                          inputRef.current.setSelectionRange(pos, pos);
                        });
                        return;
                      }
                    }
                  }
                  if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    if (!input.trim() && !attachUrl && attachedDocs.length === 0) return;
                    recordSentPrompt(input);
                    const trimmed = input.trim();
                    if (queueMode && !trimmed.startsWith("/")) {
                      enqueuePrompt(input);
                    } else {
                      sendMessage();
                    }
                  }
                }}
                aria-label="Mesaj"
                placeholder="İstediğinizi sorun, dosya için @, işlemler için /"
                className="w-full min-w-0 bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] placeholder:truncate outline-none resize-none leading-relaxed min-h-[44px] max-h-[220px] px-4 pt-3.5 pb-2"
              />

              <div className="flex items-center justify-between gap-2 px-3 pb-2.5 pt-1">
                <div className="flex items-center gap-1.5 min-w-0 flex-1">
                  <div ref={plusMenuRef} className="relative">
                    <button
                      type="button"
                      data-testid="composer-plus-btn"
                      onClick={() => setPlusMenuOpen((v) => !v)}
                      className={`w-7 h-7 rounded-lg flex items-center justify-center cursor-pointer shrink-0 transition ${
                        plusMenuOpen
                          ? "bg-[var(--bg-active)] text-[var(--text-primary)]"
                          : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                      }`}
                      title="Dosya ya da kaynak ekle"
                      aria-label="Dosya ya da kaynak ekle"
                      aria-expanded={plusMenuOpen}
                    >
                      <Plus className="w-4 h-4" />
                    </button>
                    {plusMenuOpen && (
                      <div
                        data-testid="composer-plus-popover"
                        className="absolute left-0 bottom-9 w-[256px] rounded-[12px] border border-[var(--border)] bg-[var(--bg-elevated)] py-1.5 shadow-[0_14px_36px_rgba(0,0,0,0.65)] z-50"
                      >
                        <button
                          type="button"
                          onClick={() => {
                            setPlusMenuOpen(false);
                            fileRef.current?.click();
                          }}
                          className="w-full px-3 py-2 text-left text-[12.5px] text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center gap-2.5 cursor-pointer transition"
                        >
                          <Paperclip className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                          <span>Dosya veya görsel ekle</span>
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setPlusMenuOpen(false);
                            setInput((prev) =>
                              prev.startsWith("@derin-arastirma ")
                                ? prev
                                : `@derin-arastirma ${prev}`
                            );
                            setTimeout(() => inputRef.current?.focus(), 30);
                          }}
                          className="w-full px-3 py-2 text-left text-[12.5px] text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center gap-2.5 cursor-pointer transition"
                        >
                          <Globe className="w-3.5 h-3.5 text-[#3b76f6]" />
                          <span>Derin Araştırma</span>
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setPlusMenuOpen(false);
                            addYoutube();
                          }}
                          className="w-full px-3 py-2 text-left text-[12.5px] text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center gap-2.5 cursor-pointer transition"
                        >
                          <Video className="w-3.5 h-3.5 text-[#f85149]" />
                          <span>YouTube videosunun yazısını ekle</span>
                        </button>
                      </div>
                    )}
                  </div>
                  <input
                    ref={fileRef}
                    type="file"
                    multiple
                    accept="image/*,.pdf,.docx,.xlsx,.xlsm,.xlsb,.xls,.pptx,.pptm,.ppsx,.txt,.md,.rs,.js,.jsx,.ts,.tsx,.py,.cs,.json,.yaml,.yml,.toml,.csv,.html,.css,.sql"
                    hidden
                    onChange={(e) => {
                      const files = Array.from(e.target.files || []);
                      e.target.value = "";
                      for (const f of files) attachAnyFile(f);
                    }}
                  />
                  {/* Model Seçici (Mesaj Kutusunun İçinde — Antigravity Stili + Marka İkonları) */}
                  <div ref={modelPopRef} className="@2xl:relative min-w-0">
                    <button
                      type="button"
                      data-testid="composer-model-btn"
                      onClick={() => {
                        setModelPopOpen((v) => !v);
                        setSvcPopOpen?.(false);
                        setPlusMenuOpen(false);
                        loadModels?.();
                      }}
                      className="inline-flex items-center gap-1.5 h-7 px-2 rounded-lg text-[12.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer min-w-0 max-w-full"
                      title={modelName || "Model seç"}
                      aria-expanded={Boolean(modelPopOpen)}
                    >
                      <ModelBrandIcon name={modelName} size={15} />
                      <span className="truncate max-w-[210px]">{modelName || "Model seç"}</span>
                      <ChevronDown className="w-3.5 h-3.5 opacity-65 shrink-0" />
                    </button>

                    {modelPopOpen && (
                      <div
                        data-testid="composer-model-popover"
                        className="glass-panel absolute bottom-full mb-2 left-0 w-[348px] max-w-full @2xl:max-w-none max-h-[420px] overflow-y-auto rounded-[14px] p-1.5 z-50"
                      >
                        <ModelList
                          models={modelsData?.models || []}
                          activeModel={activeModel}
                          onPick={(m) => {
                            setModelPopOpen(false);
                            activateModel?.(m);
                          }}
                        />
                        <div className="border-t border-[var(--border)] mt-1.5 pt-1.5">
                          <button
                            type="button"
                            onClick={() => {
                              setModelPopOpen(false);
                              openStudio?.("models");
                            }}
                            className="w-full px-2.5 py-2 rounded-lg text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center justify-between cursor-pointer transition"
                          >
                            <span>Model ayarları</span>
                            <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                  <CharacterPicker character={character} busy={characterBusy} started={messages.length > 0} onPick={pickCharacter} onManage={() => openStudio?.("characters")} toast={toast} />
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  <EffortToggle
                    value={effort}
                    onChange={setEffort}
                    streaming={streaming}
                    qwen4={qwen4}
                  />
                  <ContextRing
                    sessionId={sessionId}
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
                    className={`w-7 h-7 rounded-lg flex items-center justify-center cursor-pointer shrink-0 transition ${
                      listening
                        ? "bg-[var(--accent-soft)] text-[var(--accent-text)] animate-pulse"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                    }`}
                    title={
                      listening
                        ? "Dinlemeyi durdur"
                        : "Konuşarak yaz"
                    }
                    aria-label={listening ? "Dinlemeyi durdur" : "Konuşarak yaz"}
                    aria-pressed={Boolean(listening)}
                  >
                    {listening ? <MicOff className="w-3.5 h-3.5" /> : <Mic className="w-3.5 h-3.5" />}
                  </button>
                  <AnimatePresence mode="wait" initial={false}>
                    {streaming && !input.trim() && !attachUrl && attachedDocs.length === 0 ? (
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
                        className="w-8 h-8 rounded-full bg-[var(--danger-soft)] border border-[var(--danger-border)] text-[var(--danger-text)] hover:brightness-110 flex items-center justify-center cursor-pointer shrink-0 transition"
                        title="Durdur"
                        aria-label="Durdur"
                      >
                        <Square className="w-3 h-3 fill-current" />
                      </motion.button>
                    ) : queueMode ? (
                      <motion.button
                        key="queue-send-btn"
                        type="button"
                        initial={{ opacity: 0, scale: 0.8 }}
                        animate={{ opacity: 1, scale: 1 }}
                        exit={{ opacity: 0, scale: 0.8 }}
                        whileHover={!input.trim() && !attachUrl && attachedDocs.length === 0 ? undefined : { scale: 1.05 }}
                        whileTap={!input.trim() && !attachUrl && attachedDocs.length === 0 ? undefined : { scale: 0.92 }}
                        transition={SPRING_SNAPPY}
                        disabled={!input.trim() && !attachUrl && attachedDocs.length === 0}
                        onClick={() => {
                          recordSentPrompt(input);
                          const trimmed = input.trim();
                          if (trimmed.startsWith("/")) {
                            sendMessage();
                          } else {
                            enqueuePrompt(input);
                          }
                        }}
                        style={
                          input.trim() || attachUrl || attachedDocs.length > 0
                            ? {
                                background: "var(--accent)",
                                color: "var(--accent-fg)",
                                boxShadow: "0 2px 10px var(--accent-soft)",
                              }
                            : {
                                background: "var(--bg-hover)",
                                color: "var(--text-muted)",
                              }
                        }
                        className="w-8 h-8 rounded-full flex items-center justify-center hover:brightness-110 disabled:cursor-not-allowed cursor-pointer shrink-0 transition"
                        title={
                          compacting
                            ? "Sıkıştırma bitince gönder (kuyruğa ekle)"
                            : modelLoading
                              ? "Model yüklenince gönder (kuyruğa ekle)"
                              : "Yanıt bitince gönder (Enter)"
                        }
                        aria-label="Kuyruğa ekle"
                      >
                        <ArrowRight className="w-4 h-4 stroke-[2.2]" />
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
                        onClick={() => {
                          recordSentPrompt(input);
                          sendMessage();
                        }}
                        disabled={!input.trim() && !attachUrl && attachedDocs.length === 0}
                        style={
                          input.trim() || attachUrl || attachedDocs.length > 0
                            ? {
                                background: "var(--accent)",
                                color: "var(--accent-fg)",
                              }
                            : {
                                background: "var(--bg-hover)",
                                color: "var(--text-muted)",
                              }
                        }
                        className="w-8 h-8 rounded-full flex items-center justify-center hover:brightness-110 disabled:cursor-not-allowed cursor-pointer shrink-0 transition"
                        title="Gönder (Enter)"
                        aria-label="Gönder"
                      >
                        <ArrowRight className="w-4 h-4 stroke-[2.2]" />
                      </motion.button>
                    )}
                  </AnimatePresence>
                </div>
              </div>
            </div>

          </div>
         </div>
        </div>
    </>
  );
}
