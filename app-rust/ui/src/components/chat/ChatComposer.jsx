import ComposerPopups from "./ComposerPopups.jsx";
import React, { useMemo, useRef, useState } from "react";
import { ArrowDown, ArrowUp, FileText, Globe, Mic, MicOff, Paperclip, Plus, Square, Video, X } from "lucide-react";
import { api } from "../../api.js";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import EffortPicker from "./EffortPicker.jsx";
import ModelPicker from "./ModelPicker.jsx";
import ContextRing from "./ContextRing.jsx";
import { traitsOf } from "../../utils/modelSettings.js";
import { isActiveModel } from "../../utils/pickModels.js";
import { buildPromptHistory, loadInputHistory, pushInputHistory, stepInputHistory } from "../../utils/inputHistory.js";

export default function ChatComposer({ ctx, padClassName = "", corner = null }) {
  const { activateModel, activeCtx, activeModel, atFiles, atIdx, atOpen, attachAnyFile, attachedDocs, attachImageFile, attachUrl, compacting, currentSessionCtx, effort, enqueuePrompt, fileRef, filteredCommands, input, inputRef, listening, liveMetrics, loadModels, messages, modelLoading, modelsData, openStudio, pickWorkspaceFile, runBuiltinSlashCommand, runCompactSession, scrollToBottom, sendMessage, sessionId, setAtIdx, setAtOpen, setAtQuery, setAttachedDocs, setAttachUrl, setEffort, setInput, setSlashIdx, setSlashOpen, showScrollDown, slashIdx, slashNavByKeyRef, slashOpen, slots, stopStream, streaming, toast, toggleMic, tokenMeta } = ctx;
  const queueMode = Boolean(streaming || compacting || modelLoading);
  const [storedHistory, setStoredHistory] = useState(() => loadInputHistory());
  const historyNavRef = useRef({ cursor: -1, draft: "" });
  const promptHistory = useMemo(() => buildPromptHistory(messages, storedHistory), [messages, storedHistory]);

  const recordSentPrompt = (txt) => {
    if (String(txt || "").trim()) {
      setStoredHistory(pushInputHistory(txt));
    }
    historyNavRef.current = { cursor: -1, draft: "" };
  };
  const empty = !input.trim() && !attachUrl && attachedDocs.length === 0;
  const focusInput = () => setTimeout(() => inputRef.current?.focus(), 30);

  const startResearch = () => {
    setInput((prev) => (prev.startsWith("@derin-arastirma ") ? prev : `@derin-arastirma ${prev}`));
    focusInput();
  };

  const addYoutube = async () => {
    const link = String(input || "").match(/https?:\/\/(?:www\.)?(?:youtube\.com\/watch\?v=|youtu\.be\/)[^\s]+/i);
    focusInput();
    if (!link) {
      toast?.("Önce videonun YouTube bağlantısını mesaj kutusuna yapıştır.", "info");
      return;
    }
    toast?.("Videonun yazısı alınıyor.", "info");
    try {
      const res = await api("/api/youtube/transcript", { method: "POST", body: JSON.stringify({ url: link[0] }) });
      const txt = String(res?.transcript || res?.text || "").trim();
      if (!res?.ok || !txt) {
        toast?.(res?.error || "Videonun yazısı alınamadı.", "err");
        return;
      }
      setAttachedDocs((prev) => [...prev.slice(-4), { filename: `youtube-${res.video_id || "video"}.txt`, chars: txt.length, text: txt.slice(0, 18000) }]);
      toast?.("Videonun yazısı mesaja eklendi.");
    } catch (e) {
      toast?.(`Videonun yazısı alınamadı: ${e.message}`, "err");
    }
  };

  return (
    <>
        <div className={`@container pb-3.5 pt-2 shrink-0 composer-fade relative z-20 transition-[padding] duration-200 ${padClassName}`}>
         <div className="relative">
          {corner}
          <div className="max-w-[760px] mx-auto relative">
            {showScrollDown && (
              <button type="button" onClick={() => scrollToBottom("smooth")} title="En alta in" aria-label="En alta in" data-testid="scroll-to-bottom-btn" className="to-bottom">
                <ArrowDown className="w-4 h-4" aria-hidden="true" />
              </button>
            )}
            <ComposerPopups ctx={ctx} />
            <div className="composer-dock rounded-[18px] flex flex-col">
              {(attachUrl || attachedDocs.length > 0) && (
                <ul className="dock-files" aria-label="Mesaja eklenenler">
                  {attachUrl && (
                    <li>
                      <img src={attachUrl} alt="" />
                      <span className="pop-text">Görsel</span>
                      <PanelButton icon={X} label="Görseli kaldır" iconClassName="!w-3.5 !h-3.5" onClick={() => setAttachUrl("")} />
                    </li>
                  )}
                  {attachedDocs.map((doc) => {
                    const docKey = doc.key || doc.path || doc.filename;
                    const docLabel = doc.label || doc.filename;
                    return (
                      <li key={docKey}>
                        <FileText className="w-4 h-4 shrink-0" aria-hidden="true" />
                        <span className="pop-text" title={docLabel}>
                          {docLabel}
                          <small>{Number(doc.chars || 0).toLocaleString("tr-TR")} karakter</small>
                        </span>
                        <PanelButton icon={X} label={`${docLabel}: kaldır`} iconClassName="!w-3.5 !h-3.5" onClick={() => setAttachedDocs((prev) => prev.filter((d) => (d.key || d.path || d.filename) !== docKey))} />
                      </li>
                    );
                  })}
                </ul>
              )}

              <textarea
                ref={inputRef}
                rows={1}
                value={input}
                onChange={(e) => {
                  const val = e.target.value;
                  historyNavRef.current = { cursor: -1, draft: "" };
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
                          inputRef.current.style.height = "auto";
                          inputRef.current.style.height = Math.min(220, inputRef.current.scrollHeight) + "px";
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
                          inputRef.current.style.height = "auto";
                          inputRef.current.style.height = Math.min(220, inputRef.current.scrollHeight) + "px";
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
                placeholder="Bir şey sor. Dosya için @, komut için /"
                className="w-full min-w-0 bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] placeholder:truncate outline-none resize-none leading-relaxed min-h-[44px] max-h-[220px] px-4 pt-3.5 pb-2"
              />

              <div className="dock-row">
                <div className="flex min-w-0 flex-1 items-center gap-1">
                  <PanelMenu
                    label="Dosya ya da kaynak ekle"
                    icon={Plus}
                    side="top"
                    align="start"
                    testId="composer-plus-btn"
                    items={[
                      { id: "file", label: "Dosya ya da görsel ekle", icon: Paperclip, onSelect: () => fileRef.current?.click() },
                      { id: "research", label: "Derin araştırma yap", icon: Globe, onSelect: startResearch },
                      { id: "youtube", label: "YouTube videosunun yazısını ekle", icon: Video, onSelect: addYoutube },
                    ]}
                  />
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
                  <ModelPicker activeModel={activeModel} models={modelsData?.models} onOpen={() => loadModels?.()} onActivate={activateModel} onSettings={() => openStudio?.("models")} />
                </div>

                <div className="flex shrink-0 items-center gap-1">
                  <EffortPicker value={effort} onChange={setEffort} streaming={streaming} qwen4={!ctx?.status?.active?.cloud_provider && traitsOf((modelsData?.models || []).find((m) => isActiveModel(m, activeModel))).qwen4} />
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
                  <PanelButton icon={listening ? MicOff : Mic} label={listening ? "Dinlemeyi durdur" : "Konuşarak yaz"} active={listening} aria-pressed={Boolean(listening)} onClick={toggleMic} />
                  {streaming && !input.trim() && !attachUrl && attachedDocs.length === 0 ? (
                    <button key="stop-btn" type="button" className="dock-send" data-kind="stop" title="Durdur" aria-label="Durdur" onClick={stopStream}>
                      <Square className="w-3 h-3 fill-current" aria-hidden="true" />
                    </button>
                  ) : queueMode ? (
                    <button
                      key="queue-send-btn"
                      type="button"
                      className="dock-send"
                      disabled={empty}
                      aria-label="Kuyruğa ekle"
                      title={compacting ? "Sıkıştırma bitince gönder (kuyruğa ekle)" : modelLoading ? "Model yüklenince gönder (kuyruğa ekle)" : "Yanıt bitince gönder (Enter)"}
                      onClick={() => {
                        recordSentPrompt(input);
                        if (input.trim().startsWith("/")) sendMessage();
                        else enqueuePrompt(input);
                      }}
                    >
                      <ArrowUp className="w-4 h-4" aria-hidden="true" />
                    </button>
                  ) : (
                    <button
                      key="send-btn"
                      type="button"
                      className="dock-send"
                      disabled={empty}
                      aria-label="Gönder"
                      title="Gönder (Enter)"
                      onClick={() => {
                        recordSentPrompt(input);
                        sendMessage();
                      }}
                    >
                      <ArrowUp className="w-4 h-4" aria-hidden="true" />
                    </button>
                  )}
                </div>
              </div>
            </div>

            {tokenMeta && (
              <div className="text-center text-[12px] text-[var(--text-muted)] mt-1.5">
                {tokenMeta}
              </div>
            )}
          </div>
         </div>
        </div>
    </>
  );
}
