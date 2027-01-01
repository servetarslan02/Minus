import React, { useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { PanelLeft, PanelRight, Search, ChevronDown, Square, AlertTriangle, Play, Sun, Moon, Star, Download, Upload, Volume2, VolumeX, Monitor, FolderOpen } from "lucide-react";
import { api } from "../../api.js";
import { sessionTitle } from "../../utils/chatHelpers.js";
import { engineList } from "../../utils/engines.js";
import { MinusLogo, StatusDot, Button } from "../ui.jsx";
import { EASE_OUT_EXPO, SPRING_SNAPPY } from "../MotionPrimitives.jsx";

export default function ChatTopBar({ ctx }) {
  const { activeMissing, activeModel, activeSession, autoSpeak, browserOpen, diffFile, dragOver, exportChatMarkdown, messages, modelReady, modelsData, openStudio, overviewOpen, previewArtifact, quickSvc, reviewOpen, sbOpen, sessionId, setBrowserOpen, setCmdOpen, setModelPopOpen, setSbOpen, setSvcPopOpen, setTheme, showStrataUpdate, status, strataUpdating, streaming, svcPopOpen, svcPopRef, theme, toast, toggleAutoSpeak, toggleOverviewOpen, toggleStarSession, } = ctx;
  const [busySvc, setBusySvc] = useState(null);
  const engineState = strataUpdating ? "Strata güncelleniyor" : !status ? "Kapalı" : !modelReady ? "Model bekleniyor" : streaming ? "Çalışıyor" : "Hazır";
  const rightSplitOpen = Boolean(browserOpen || reviewOpen || diffFile || previewArtifact);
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
              className="absolute inset-3 z-50 rounded-2xl border-2 border-dashed border-[var(--accent)] bg-[var(--bg-canvas)]/90 backdrop-blur-sm flex flex-col items-center justify-center gap-2 pointer-events-none"
            >
              <div className="w-12 h-12 rounded-2xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)]">
                <Upload className="w-5 h-5" />
              </div>
              <div className="text-[14px] font-semibold text-[var(--text-primary)]">
                Görsel veya belgeyi sohbete eklemek için bırakın
              </div>
              <div className="text-[12px] text-[var(--text-muted)]">
                PNG, JPG, WebP, PDF, DOCX, TXT, MD ve kod dosyaları desteklenir
              </div>
            </motion.div>
          )}
        </AnimatePresence>

        <header className={`@container h-[46px] ${sbOpen ? "px-4" : "pl-3 pr-4"} flex items-center justify-between gap-3 shrink-0 z-20 glass-header`}>
          <div className="flex items-center gap-1.5 min-w-0 flex-1">
            {!sbOpen && (
              <>
                <button
                  type="button"
                  onClick={() => openStudio("models")}
                  title="Minus ayarları"
                  className="inline-flex items-center gap-1 px-1.5 py-1 rounded-lg hover:bg-[var(--bg-hover)] transition cursor-pointer shrink-0"
                >
                  <MinusLogo size={22} />
                  <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                </button>
                <button
                  type="button"
                  onClick={() => setSbOpen(true)}
                  className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition shrink-0 mr-1.5"
                  title="Kenar çubuğunu aç"
                >
                  <PanelLeft className="w-4 h-4" />
                </button>
              </>
            )}

            {/* Temiz Antigravity Başlık */}
            <div className="flex items-center gap-1.5 min-w-0 text-[13.5px] select-none">
              <span className="hidden @xl:inline text-[var(--text-muted)] font-medium shrink-0">Minus</span>
              <span className="hidden @xl:inline text-[var(--text-muted)]/50 shrink-0">/</span>
              <span className="text-[var(--text-primary)] font-medium truncate max-w-[440px]" title={activeSession ? sessionTitle(activeSession) : undefined}>
                {sessionTitle(activeSession)}
              </span>
              {!rightSplitOpen && activeSession && (
                <button
                  type="button"
                  onClick={() => toggleStarSession(activeSession)}
                  className={`p-1 rounded-md transition cursor-pointer shrink-0 ${
                    activeSession.starred
                      ? "text-[var(--warning)] hover:bg-[var(--bg-hover)]"
                      : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                  }`}
                  title={activeSession.starred ? "Yıldızı kaldır" : "Görüşmeyi yıldızla"}
                >
                  <Star className={`w-3.5 h-3.5 ${activeSession.starred ? "fill-current" : ""}`} />
                </button>
              )}
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            {/* Çalışmalar Klasörü (aktif sohbet sandbox'ı veya genel calismalar/) */}
            {!rightSplitOpen && (
              <button
                type="button"
                onClick={async () => {
                  let target = "calismalar";
                  if (sessionId) {
                    try {
                      const sb = await api(`/api/sessions/${encodeURIComponent(sessionId)}/sandbox`);
                      if (sb?.exists && sb?.path) target = sb.path;
                    } catch (e) {
                      toast?.(`Çalışma klasörü sorgulanamadı: ${e?.message || "bağlantı hatası"}`, "err");
                    }
                  }
                  try {
                    const res = await api("/api/reveal-file", {
                      method: "POST",
                      body: JSON.stringify({ path: target }),
                    });
                    if (res?.ok === false) {
                      toast?.(res?.error || "Klasör açılamadı.", "err");
                    }
                  } catch (e) {
                    toast?.(`Klasör açılamadı: ${e?.message || "bağlantı hatası"}`, "err");
                  }
                }}
                title="Bu sohbetin çalışma klasörünü aç"
                className="hidden @3xl:inline-flex items-center gap-1.5 h-7 px-2 rounded-lg text-[12px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
              >
                <FolderOpen className="w-3.5 h-3.5 opacity-80 shrink-0" />
                <span>Çalışmalar</span>
              </button>
            )}

            {/* Birleşik Araç Grubu — Antigravity düz üst çubuk */}
            <div className="inline-flex items-center gap-0.5 h-7">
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
                    ? "Yanıtlar sesli okunuyor, kapatmak için tıkla"
                    : "Yanıtları sesli oku"
                }
              >
                {autoSpeak ? <Volume2 className="w-3.5 h-3.5" /> : <VolumeX className="w-3.5 h-3.5" />}
              </button>

              <span className="hidden @md:block w-px h-3.5 bg-[var(--border)] mx-0.5" />

              <button
                type="button"
                onClick={() => setCmdOpen(true)}
                className="inline-flex items-center gap-1 h-7 px-2 rounded-lg text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
                title="Sohbet, model ya da ayar ara (Ctrl+P)"
              >
                <Search className="w-3.5 h-3.5" />
                <span className="hidden @2xl:inline font-mono text-[11px] opacity-80">Ctrl+P</span>
              </button>

              <span className="w-px h-3.5 bg-[var(--border)] mx-0.5" />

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
                  className="w-7 h-7 rounded-lg hidden @lg:flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
                  title="Sohbeti dosyaya kaydet"
                  aria-label="Sohbeti dosyaya kaydet"
                >
                  <Download className="w-3.5 h-3.5" />
                </button>
              )}

              <span className="w-px h-3.5 bg-[var(--border)] mx-0.5" />

              <button
                  type="button"
                  data-testid="overview-toggle-btn"
                  onClick={toggleOverviewOpen}
                  className={`w-7 h-7 rounded-lg flex items-center justify-center cursor-pointer transition ${
                    overviewOpen && !rightSplitOpen
                      ? "bg-[var(--bg-active)] text-[var(--text-primary)]"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                  }`}
                  title={overviewOpen ? "Genel Bakış panelini gizle" : "Genel Bakış panelini aç"}
                >
                  <PanelRight className="w-3.5 h-3.5" />
                </button>
            </div>

            <div ref={svcPopRef} className="relative">
              <button
                type="button"
                onClick={() => {
                  setSvcPopOpen((v) => !v);
                  setModelPopOpen(false);
                }}
                title={`Motor: ${engineState}`}
                aria-label={`Motor: ${engineState}`}
                aria-expanded={Boolean(svcPopOpen)}
                className="inline-flex items-center gap-1.5 h-7 px-2 rounded-lg text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
              >
                <StatusDot
                  state={strataUpdating ? "warn" : !status ? "off" : modelReady ? "on" : "warn"}
                  pulse={Boolean(strataUpdating || (modelReady && streaming))}
                  className="w-1.5 h-1.5"
                />
                <span className="hidden @xl:inline">{engineState}</span>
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
                    <div className="px-2 py-1 text-[13px] font-semibold text-[var(--text-primary)]">
                      Motorlar
                    </div>
                    {engineList(status, modelsData).map(({ id: key, name, running: up, port, usable, note }) => {
                      const updating = strataUpdating && key === "strata";
                      return (
                      <div
                        key={key}
                        className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-lg bg-[var(--bg-sidebar)] border border-[var(--border-subtle)]"
                      >
                        <div className="flex items-center gap-2 min-w-0">
                          <StatusDot state={updating ? "warn" : up ? "on" : "off"} pulse={Boolean(updating)} className="w-1.5 h-1.5" />
                          <div className="min-w-0">
                            <div className="text-xs font-medium text-[var(--text-primary)] truncate">
                              {name}
                            </div>
                            <div className="text-[11px] font-mono text-[var(--text-muted)]">
                              {updating ? "güncelleniyor" : usable ? (port ? `:${port}` : up ? "çalışıyor" : "kapalı") : note}
                            </div>
                          </div>
                        </div>
                        {updating ? (
                          <Button size="xs" className="!h-7 !rounded-lg shrink-0" onClick={() => { setSvcPopOpen(false); showStrataUpdate(); }}>Göster</Button>
                        ) : usable && <Button
                          size="xs"
                          variant={up ? "danger" : "accentSoft"}
                          disabled={busySvc === key}
                          onClick={async () => {
                            if (busySvc === key) return;
                            setBusySvc(key);
                            try {
                              await quickSvc(key, up ? "stop" : "start");
                            } finally {
                              setBusySvc(null);
                            }
                          }}
                          className="!h-7 !rounded-lg shrink-0"
                        >
                          {up ? (
                            <Square className="w-2.5 h-2.5 fill-current" />
                          ) : (
                            <Play className="w-2.5 h-2.5 fill-current" />
                          )}
                          {busySvc === key ? "Bekle" : up ? "Durdur" : "Başlat"}
                        </Button>}
                      </div>
                      );
                    })}
                  </motion.div>
                )}
              </AnimatePresence>
            </div>

            <button
              type="button"
              onClick={() => setBrowserOpen((v) => !v)}
              className={`inline-flex items-center gap-1.5 h-7 px-2.5 rounded-lg text-[12px] font-medium transition cursor-pointer ${
                browserOpen
                  ? "bg-[var(--bg-active)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
              }`}
              title={browserOpen ? "Tarayıcıyı kapat" : "Tarayıcıyı aç"}
              aria-pressed={Boolean(browserOpen)}
            >
              <Monitor className="w-3.5 h-3.5" />
              <span className="hidden @xl:inline">Tarayıcı</span>
            </button>
          </div>
        </header>

        <AnimatePresence initial={false}>
          {activeMissing && (
            <motion.div
              key="active-missing-banner"
              initial={{ height: 0, opacity: 0, y: -6 }}
              animate={{ height: "auto", opacity: 1, y: 0 }}
              exit={{ height: 0, opacity: 0, y: -6 }}
              transition={{ duration: 0.2, ease: EASE_OUT_EXPO }}
              className="overflow-hidden px-4 pt-3 shrink-0"
            >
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
                    <strong>{activeModel}</strong> modelinin dosyası diskte bulunamadı.
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => openStudio("models")}
                  className="px-3 py-1 rounded-full text-[11px] font-semibold border border-[var(--warning-border)] bg-[var(--bg-elevated)]/75 hover:bg-[var(--bg-elevated)] text-[var(--warning-text)] shadow-xs transition-all shrink-0 cursor-pointer"
                >
                  Model seç
                </button>
              </div>
            </motion.div>
          )}
        </AnimatePresence>

    </>
  );
}
