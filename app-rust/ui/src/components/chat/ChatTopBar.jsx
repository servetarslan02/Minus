import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { PanelLeft, Search, ChevronDown, ChevronRight, Square, AlertTriangle, Play, Sun, Moon, Star, Download, Upload, Volume2, VolumeX, Monitor, Folder, Columns2 } from "lucide-react";
import { fmtCtx } from "../../api.js";
import { Badge, StatusDot, Button } from "../ui.jsx";
import { EASE_OUT_EXPO, SPRING_SNAPPY } from "../MotionPrimitives.jsx";
import ContextRing from "./ContextRing.jsx";

export default function ChatTopBar({ ctx }) {
  const { activateModel, activeCtx, activeEngineLabel, activeMissing, activeModel, activeSession, agentUp, autoSpeak, browserOpen, diffFile, dragOver, exportChatMarkdown, input, latestCheckpoint, llamaUp, loadModels, messages, modelPopOpen, modelPopRef, modelsData, modelUp, openStudio, previewArtifact, quickSvc, recentDirs, sbOpen, selectWorkspaceDir, setBrowserOpen, setCmdOpen, setCompareOpen, setDragOver, setModelPopOpen, setSbOpen, setSvcPopOpen, setTheme, setWsDraft, setWsPopOpen, status, strataUp, svcPopOpen, svcPopRef, theme, toggleAutoSpeak, toggleStarSession, workDir, wsDraft, wsPopOpen, wsPopRef } = ctx;
  const rightSplitOpen = Boolean(browserOpen || diffFile || previewArtifact);
  return (
    <>
        <AnimatePresence>
          {dragOver && (
            <motion.div
              key="drop-overlay"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.14 }}
              onDragLeave={() => setDragOver(false)}
              className="absolute inset-3 z-50 rounded-2xl border-2 border-dashed border-[var(--accent)] bg-[var(--bg-canvas)]/90 backdrop-blur-sm flex flex-col items-center justify-center gap-2 pointer-events-none"
            >
              <div className="w-12 h-12 rounded-2xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)]">
                <Upload className="w-5 h-5" />
              </div>
              <div className="text-[14px] font-semibold text-[var(--text-primary)]">
                Görsel veya belgeyi sohbete eklemek için bırakın
              </div>
              <div className="text-[12px] text-[var(--text-muted)]">
                PNG, JPG, WebP · PDF, DOCX, TXT, MD, kod dosyaları desteklenir
              </div>
            </motion.div>
          )}
        </AnimatePresence>

        <header className="h-12.5 px-4 flex items-center justify-between gap-3 shrink-0 z-20 border-b border-[var(--border-subtle)] glass-header">
          <div className="flex items-center gap-2 min-w-0">
            {!sbOpen && (
              <button
                type="button"
                onClick={() => setSbOpen(true)}
                className="w-8 h-8 rounded-xl flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition shrink-0"
                title="Kenar çubuğunu aç"
              >
                <PanelLeft className="w-4 h-4" />
              </button>
            )}

            <div ref={modelPopRef} className="relative min-w-0">
              <button
                type="button"
                onClick={() => {
                  setModelPopOpen((v) => !v);
                  setSvcPopOpen(false);
                  setWsPopOpen(false);
                  loadModels();
                }}
                className="inline-flex items-center gap-2 h-8 pl-2.5 pr-2 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]/75 hover:bg-[var(--bg-surface)] hover:border-[var(--border)] transition cursor-pointer max-w-full min-w-0"
              >
                <StatusDot state={modelUp ? "on" : "off"} className="w-1.5 h-1.5 shrink-0" />
                <span className={`text-[12.5px] font-medium text-[var(--text-primary)] truncate ${rightSplitOpen ? "max-w-[96px]" : "max-w-[180px]"}`}>
                  {activeModel}
                </span>
                {!rightSplitOpen && (
                  <span className="hidden sm:inline-flex items-center gap-1 text-[10.5px] font-mono tabular text-[var(--text-muted)] px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] leading-none shrink-0">
                    {activeEngineLabel && <span className="text-[var(--accent-text)]">{activeEngineLabel}</span>}
                    {activeEngineLabel && <span className="opacity-40">·</span>}
                    <span>{fmtCtx(activeCtx)}</span>
                  </span>
                )}
                {activeMissing && <AlertTriangle className="w-3.5 h-3.5 text-[var(--warning-text)] shrink-0" />}
                <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
              </button>

              <AnimatePresence>
                {modelPopOpen && (
                  <motion.div
                    key="model-pop"
                    initial={{ opacity: 0, y: -6, scale: 0.97 }}
                    animate={{ opacity: 1, y: 0, scale: 1 }}
                    exit={{ opacity: 0, y: -4, scale: 0.97 }}
                    transition={SPRING_SNAPPY}
                    className="glass-panel absolute top-10 left-0 w-[340px] max-h-[420px] overflow-y-auto rounded-2xl p-1.5 z-50"
                  >
                    <div className="px-2.5 py-1.5 text-[10.5px] font-medium uppercase tracking-wider text-[var(--text-muted)]">
                      HuggingFace Hub LLM Modelleri
                    </div>
                    <div className="space-y-0.5">
                      {(modelsData?.models || [])
                        .filter((m) => m.kind !== "embedding")
                        .map((m) => {
                          const isActive =
                            (m.in_ini && m.in_ini === activeModel) ||
                            m.id === activeModel ||
                            Boolean(m.active_strata);
                          return (
                            <button
                              key={`${m.id}-${m.path}`}
                              type="button"
                              onClick={() => activateModel(m)}
                              style={
                                isActive
                                  ? {
                                      background: "var(--accent-soft)",
                                      borderColor: "var(--accent-border)",
                                    }
                                  : undefined
                              }
                              className={`w-full text-left px-2.5 py-2 rounded-lg flex items-center justify-between gap-2 transition cursor-pointer border ${
                                isActive ? "" : "border-transparent hover:bg-[var(--bg-hover)]"
                              }`}
                            >
                              <div className="min-w-0">
                                <div className="text-[12.5px] font-medium text-[var(--text-primary)] truncate">
                                  {m.name}
                                </div>
                                <div className="text-[11px] font-mono text-[var(--text-muted)] truncate mt-0.5">
                                  {m.quant} · {m.size_gb} GB · parça {m.shards}
                                </div>
                              </div>
                              {m.missing_on_disk ? (
                                <Badge tone="warn">Diskte Yok</Badge>
                              ) : !m.is_complete ? (
                                <Badge tone="danger">Eksik</Badge>
                              ) : isActive ? (
                                <Badge tone="accent">Aktif</Badge>
                              ) : null}
                            </button>
                          );
                        })}
                    </div>
                    <div className="border-t border-[var(--border)] mt-1.5 pt-1.5">
                      <button
                        type="button"
                        onClick={() => openStudio("models")}
                        className="w-full px-2.5 py-2 rounded-lg text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center justify-between cursor-pointer"
                      >
                        <span>Model & context parametrelerini yönet</span>
                        <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                      </button>
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>
            </div>

            {!rightSplitOpen && activeSession && (
              <div className="hidden md:flex items-center gap-2 min-w-0 pl-2 ml-1 border-l border-[var(--border)]">
                <span className="text-[12.5px] text-[var(--text-secondary)] truncate max-w-[240px]">
                  {activeSession.title || "Yeni sohbet"}
                </span>
                <button
                  type="button"
                  onClick={() => toggleStarSession(activeSession)}
                  className={`p-1 rounded-md transition cursor-pointer shrink-0 ${
                    activeSession.starred
                      ? "text-[var(--warning)] hover:bg-[var(--bg-hover)]"
                      : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                  }`}
                  title={activeSession.starred ? "Yıldızı kaldır" : "Sohbeti yıldızla"}
                >
                  <Star className={`w-3.5 h-3.5 ${activeSession.starred ? "fill-current" : ""}`} />
                </button>
              </div>
            )}
          </div>

          <div className="flex items-center gap-2 shrink-0">
            {/* Workspace Switcher */}
            {!rightSplitOpen && (
            <div ref={wsPopRef} className="relative hidden lg:block">
              <button
                type="button"
                onClick={() => {
                  setWsPopOpen((v) => !v);
                  setModelPopOpen(false);
                  setSvcPopOpen(false);
                }}
                title={`Çalışma klasörü: ${workDir || status?.root_dir || "varsayılan"}`}
                className="inline-flex items-center gap-1.5 h-8 px-2.5 rounded-xl text-[11.5px] font-mono text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer max-w-[160px] transition"
              >
                <Folder className="w-3.5 h-3.5 shrink-0 opacity-70" />
                <span className="truncate">
                  {(workDir || status?.root_dir || "Minus").split(/[\\/]/).filter(Boolean).pop() || "Minus"}
                </span>
                <ChevronDown className="w-3 h-3 shrink-0 opacity-60" />
              </button>
              <AnimatePresence>
                {wsPopOpen && (
                  <motion.div
                    key="ws-pop"
                    initial={{ opacity: 0, y: -6, scale: 0.97 }}
                    animate={{ opacity: 1, y: 0, scale: 1 }}
                    exit={{ opacity: 0, y: -4, scale: 0.97 }}
                    transition={SPRING_SNAPPY}
                    className="glass-panel absolute top-10 right-0 w-80 rounded-2xl p-2.5 z-50 space-y-2"
                  >
                    <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-secondary)] px-1">
                      Çalışma Klasörü (Workspace)
                    </div>
                    <div className="flex gap-1.5">
                      <input
                        value={wsDraft}
                        onChange={(e) => setWsDraft(e.target.value)}
                        onKeyDown={(e) => e.key === "Enter" && selectWorkspaceDir(wsDraft)}
                        placeholder="C:\proje\klasor"
                        className="flex-1 ui-input font-mono text-[11px]"
                      />
                      <Button size="xs" variant="primary" onClick={() => selectWorkspaceDir(wsDraft)}>
                        Seç
                      </Button>
                    </div>
                    {recentDirs.length > 0 && (
                      <div className="space-y-0.5 pt-1 border-t border-[var(--border-subtle)]">
                        {recentDirs.map((d) => (
                          <button
                            key={d}
                            type="button"
                            onClick={() => selectWorkspaceDir(d)}
                            className="w-full text-left px-2 py-1.5 rounded-lg text-[11px] font-mono truncate text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer"
                          >
                            {d}
                          </button>
                        ))}
                      </div>
                    )}
                  </motion.div>
                )}
              </AnimatePresence>
            </div>
            )}

            {latestCheckpoint && (
              <Badge tone="info" className="hidden md:inline-flex">
                Checkpoint · Tur #{latestCheckpoint.round ?? 0}
              </Badge>
            )}

            {/* Birleşik Araç Grubu */}
            <div className="inline-flex items-center gap-0.5 h-8 p-0.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]/75">
              <button
                type="button"
                onClick={toggleAutoSpeak}
                className={`w-7 h-7 rounded-lg flex items-center justify-center cursor-pointer transition ${
                  autoSpeak
                    ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                }`}
                title={
                  autoSpeak
                    ? "Canlı Sesli Okuma Açık (SentenceStreamBuffer) — kapatmak için tıkla"
                    : "Canlı Sesli Okumayı Aç (SentenceStreamBuffer)"
                }
              >
                {autoSpeak ? <Volume2 className="w-3.5 h-3.5" /> : <VolumeX className="w-3.5 h-3.5" />}
              </button>

              <button
                type="button"
                onClick={() => setCmdOpen(true)}
                className="hidden sm:inline-flex items-center gap-1 h-7 px-2 rounded-lg text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
                title="Komut Paleti (Ctrl+P)"
              >
                <Search className="w-3.5 h-3.5" />
                <span className="font-mono text-[10px] opacity-75">Ctrl+P</span>
              </button>

              <motion.button
                type="button"
                whileTap={{ scale: 0.92 }}
                transition={SPRING_SNAPPY}
                onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
                className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer overflow-hidden transition"
                title={theme === "dark" ? "Açık temaya geç" : "Koyu temaya geç"}
              >
                <AnimatePresence mode="wait" initial={false}>
                  <motion.span
                    key={theme}
                    initial={{ opacity: 0, rotate: -45, scale: 0.7 }}
                    animate={{ opacity: 1, rotate: 0, scale: 1 }}
                    exit={{ opacity: 0, rotate: 45, scale: 0.7 }}
                    transition={{ duration: 0.16, ease: EASE_OUT_EXPO }}
                    className="flex items-center justify-center"
                  >
                    {theme === "dark" ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
                  </motion.span>
                </AnimatePresence>
              </motion.button>

              {messages.length > 0 && (
                <button
                  type="button"
                  onClick={exportChatMarkdown}
                  className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
                  title="Sohbeti Markdown (.md) olarak dışa aktar"
                >
                  <Download className="w-3.5 h-3.5" />
                </button>
              )}
            </div>

            <div ref={svcPopRef} className="relative">
              <button
                type="button"
                onClick={() => {
                  setSvcPopOpen((v) => !v);
                  setModelPopOpen(false);
                  setWsPopOpen(false);
                }}
                className="inline-flex items-center gap-1.5 h-8 px-2.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]/75 hover:bg-[var(--bg-surface)] text-[11.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition"
              >
                <StatusDot
                  state={agentUp && modelUp ? "on" : agentUp ? "warn" : "off"}
                  className="w-1.5 h-1.5"
                />
                <span>{agentUp && modelUp ? "Hazır" : agentUp ? "Model bekleniyor" : "Kapalı"}</span>
              </button>

              <AnimatePresence>
                {svcPopOpen && (
                  <motion.div
                    key="svc-pop"
                    initial={{ opacity: 0, y: -6, scale: 0.97 }}
                    animate={{ opacity: 1, y: 0, scale: 1 }}
                    exit={{ opacity: 0, y: -4, scale: 0.97 }}
                    transition={SPRING_SNAPPY}
                    className="glass-panel absolute top-10 right-0 w-72 rounded-2xl p-2 z-50 space-y-1.5"
                  >
                    <div className="px-2 py-1 text-[10.5px] font-medium uppercase tracking-wider text-[var(--text-muted)]">
                      Servis Kontrolleri
                    </div>
                    {[
                      ["Ajan API", ":18090", agentUp, "agent", true],
                      ["Strata Motoru", ":47831", strataUp, "strata", false],
                      ["llama-server", ":18081", llamaUp, "llama", true],
                    ].map(([lbl, port, up, key, controllable]) => (
                      <div
                        key={key}
                        className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-lg bg-[var(--bg-sidebar)] border border-[var(--border-subtle)]"
                      >
                        <div className="flex items-center gap-2 min-w-0">
                          <StatusDot state={up ? "on" : "off"} className="w-1.5 h-1.5" />
                          <div className="min-w-0">
                            <div className="text-xs font-medium text-[var(--text-primary)] truncate">
                              {lbl}
                            </div>
                            <div className="text-[10.5px] font-mono text-[var(--text-muted)]">
                              {port}
                            </div>
                          </div>
                        </div>
                        {controllable ? (
                          <Button
                            size="xs"
                            variant={up ? "danger" : "accentSoft"}
                            onClick={() => quickSvc(key, up ? "stop" : "start")}
                          >
                            {up ? (
                              <Square className="w-2.5 h-2.5 fill-current" />
                            ) : (
                              <Play className="w-2.5 h-2.5 fill-current" />
                            )}
                            {up ? "Durdur" : "Başlat"}
                          </Button>
                        ) : (
                          <Badge tone={up ? "success" : "neutral"}>
                            {up ? "Aktif" : "Kapalı"}
                          </Badge>
                        )}
                      </div>
                    ))}
                  </motion.div>
                )}
              </AnimatePresence>
            </div>

            <Button
              size="sm"
              variant="ghost"
              onClick={() => setCompareOpen(true)}
              data-testid="open-compare-btn"
              title="İki modeli yan yana karşılaştır (Arena)"
            >
              <Columns2 className="w-3.5 h-3.5" />
              {!rightSplitOpen && <span className="hidden lg:inline">Karşılaştır</span>}
            </Button>

            <Button
              size="sm"
              variant={browserOpen ? "primary" : "accentSoft"}
              onClick={() => setBrowserOpen((v) => !v)}
              title="Canlı Ajan Tarayıcısı (sağ bölünmüş ekran)"
            >
              <Monitor className="w-3.5 h-3.5" />
              <span className="hidden sm:inline">Tarayıcı</span>
            </Button>
          </div>
        </header>

        {activeMissing && (
          <div className="px-4 pt-3 shrink-0">
            <div
              style={{
                background: "var(--warning-soft)",
                borderColor: "var(--warning-border)",
                color: "var(--warning-text)",
              }}
              className="max-w-[740px] mx-auto px-3.5 py-2.5 rounded-xl border text-xs flex items-center justify-between gap-3"
            >
              <div className="flex items-center gap-2 min-w-0">
                <AlertTriangle className="w-4 h-4 shrink-0" />
                <span className="truncate">
                  <strong>{activeModel}</strong> dosyası HF Hub diskinde bulunamadı.
                </span>
              </div>
              <button
                type="button"
                onClick={() => openStudio("models")}
                className="font-semibold underline underline-offset-2 shrink-0 cursor-pointer"
              >
                Model seç
              </button>
            </div>
          </div>
        )}

    </>
  );
}
