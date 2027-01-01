import React, { useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { AlertTriangle, Download, FolderOpen, Globe, Moon, PanelLeft, PanelRight, Play, Search, Square, Star, Sun, Upload, Volume2 } from "lucide-react";
import { api } from "../../api.js";
import { engineList } from "../../utils/engines.js";
import { MinusLogo, Mark, Button } from "../ui.jsx";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import Pop from "../Popover.jsx";

const stateOf = (status, modelReady, streaming, updating) => (updating ? ["wait", "Strata güncelleniyor"] : !status ? ["off", "Kapalı"] : !modelReady ? ["wait", "Model bekleniyor"] : streaming ? ["on", "Çalışıyor"] : ["on", "Hazır"]);

/** Motorların durumu; buradan durdurulur ve başlatılır. */
function Engines({ status, modelsData, quickSvc, updating, onShowUpdate }) {
  const [busy, setBusy] = useState("");
  const run = async (e) => {
    setBusy(e.id);
    try {
      await quickSvc(e.id, e.running ? "stop" : "start");
    } finally {
      setBusy("");
    }
  };
  return (
    <>
      <h3 className="pop-title">Motorlar</h3>
      {engineList(status, modelsData).map((e) => (
        <div key={e.id} className="pop-row">
          <Mark state={e.running ? "on" : "off"} />
          <span className="pop-text">
            {e.name}
            <small>{updating && e.id === "strata" ? "Güncelleniyor" : e.running ? `Çalışıyor${e.port ? `, port ${e.port}` : ""}` : e.usable ? "Kapalı" : e.note}</small>
          </span>
          {updating && e.id === "strata" ? <Button size="xs" onClick={onShowUpdate}>Göster</Button> : e.usable && (
            <Button size="xs" variant={e.running ? "danger" : "secondary"} disabled={Boolean(busy)} onClick={() => run(e)}>
              {e.running ? <Square className="w-2.5 h-2.5 fill-current" aria-hidden="true" /> : <Play className="w-2.5 h-2.5 fill-current" aria-hidden="true" />}
              {busy === e.id ? "Bekle" : e.running ? "Durdur" : "Başlat"}
            </Button>
          )}
        </div>
      ))}
    </>
  );
}

export default function ChatTopBar({ ctx }) {
  const { activeMissing, activeModel, activeSession, autoSpeak, browserOpen, diffFile, dragOver, exportChatMarkdown, messages, modelReady, modelsData, openStudio, overviewOpen, previewArtifact, quickSvc, reviewOpen, sbOpen, sessionId, setBrowserOpen, setCmdOpen, setSbOpen, setTheme, showStrataUpdate, status, strataUpdating, streaming, theme, toast, toggleAutoSpeak, toggleOverviewOpen, toggleStarSession } = ctx;
  const rightSplitOpen = Boolean(browserOpen || reviewOpen || diffFile || previewArtifact);
  const [mark, label] = stateOf(status, modelReady, streaming, strataUpdating);
  const dark = theme === "dark";

  const openFolder = async () => {
    let target = "calismalar";
    try {
      if (sessionId) {
        const sb = await api(`/api/sessions/${encodeURIComponent(sessionId)}/sandbox`);
        if (sb?.exists && sb?.path) target = sb.path;
      }
      const res = await api("/api/reveal-file", { method: "POST", body: JSON.stringify({ path: target }) });
      if (res?.ok === false) toast?.(res.error || "Klasör açılamadı.", "err");
    } catch (e) {
      toast?.(`Klasör açılamadı: ${e?.message || "bağlantı hatası"}`, "err");
    }
  };

  return (
    <>
      <AnimatePresence>
        {dragOver && (
          <motion.div key="drop-overlay" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.14 }} className="drop-veil">
            <Upload className="w-6 h-6 text-[var(--accent-text)]" aria-hidden="true" />
            <strong>Sohbete eklemek için bırak</strong>
            <span>Görsel, PDF, Word, metin ve kod dosyaları</span>
          </motion.div>
        )}
      </AnimatePresence>

      <header className={`@container top-bar glass-header ${sbOpen ? "px-3.5" : "pl-2.5 pr-3.5"}`}>
        <div className="flex min-w-0 flex-1 items-center gap-1">
          {!sbOpen && (
            <>
              <button type="button" onClick={() => openStudio("models")} title="Ayarlar (Ctrl+K)" aria-label="Ayarlar" className="panel-btn">
                <MinusLogo size={22} />
              </button>
              <PanelButton icon={PanelLeft} label="Kenar çubuğunu aç" className="mr-1.5" onClick={() => setSbOpen(true)} />
            </>
          )}
          <h1 className="truncate text-[13.5px] font-medium text-[var(--text-primary)]" title={activeSession?.title}>{activeSession?.title || "Yeni görüşme"}</h1>
          {activeSession && (
            <PanelButton icon={Star} label={activeSession.starred ? "Yıldızı kaldır" : "Yıldızla"} aria-pressed={Boolean(activeSession.starred)} className={activeSession.starred ? "!text-[var(--warning)]" : ""} iconClassName={`!w-3.5 !h-3.5 ${activeSession.starred ? "fill-current" : ""}`} onClick={() => toggleStarSession(activeSession)} />
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Pop
            label="Motorlar"
            className="pop-engines"
            trigger={
              <button type="button" className="dock-btn" title={`Motor: ${label}`} aria-label={`Motor: ${label}`}>
                <Mark state={mark} busy={Boolean(strataUpdating || (modelReady && streaming))} />
                <span className="hidden @xl:inline">{label}</span>
              </button>
            }
          >
            {(close) => <Engines status={status} modelsData={modelsData} quickSvc={quickSvc} updating={strataUpdating} onShowUpdate={() => { close(); showStrataUpdate(); }} />}
          </Pop>
          <button type="button" className="dock-btn" title="Sohbet, model ya da ayar ara (Ctrl+P)" aria-label="Ara" onClick={() => setCmdOpen(true)}>
            <Search className="w-3.5 h-3.5" aria-hidden="true" />
            <kbd className="hidden @2xl:inline">Ctrl P</kbd>
          </button>
          <span className="top-line" aria-hidden="true" />
          <PanelButton icon={Globe} label={browserOpen ? "Tarayıcıyı kapat" : "Tarayıcıyı aç"} active={browserOpen} aria-pressed={Boolean(browserOpen)} onClick={() => setBrowserOpen((v) => !v)} />
          <PanelButton icon={PanelRight} label={overviewOpen ? "Genel bakışı gizle" : "Genel bakışı aç"} active={overviewOpen && !rightSplitOpen} aria-pressed={Boolean(overviewOpen && !rightSplitOpen)} data-testid="overview-toggle-btn" onClick={toggleOverviewOpen} />
          <PanelMenu
            label="Başka işlemler"
            items={[
              { id: "folder", label: "Çalışma klasörünü aç", icon: FolderOpen, onSelect: openFolder },
              { id: "export", label: "Sohbeti dosyaya kaydet", icon: Download, disabled: !messages.length, onSelect: exportChatMarkdown },
              null,
              { id: "speak", label: "Yanıtları sesli oku", icon: Volume2, checked: Boolean(autoSpeak), onSelect: () => toggleAutoSpeak() },
              { id: "theme", label: dark ? "Açık temaya geç" : "Koyu temaya geç", icon: dark ? Sun : Moon, onSelect: () => setTheme(dark ? "light" : "dark") },
            ]}
          />
        </div>
      </header>

      {activeMissing && (
        <div role="alert" className="top-alert" data-tone="warn">
          <AlertTriangle className="w-4 h-4 shrink-0" aria-hidden="true" />
          <span className="min-w-0 flex-1"><strong>{activeModel}</strong> modelinin dosyası diskte bulunamadı.</span>
          <Button size="xs" onClick={() => openStudio("models")}>Model seç</Button>
        </div>
      )}
    </>
  );
}
