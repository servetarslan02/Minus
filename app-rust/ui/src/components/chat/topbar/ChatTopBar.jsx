import React, { useState } from "react";
import { Monitor } from 'lucide-react';
import { MissingModelBanner } from './MissingModelBanner.jsx';
import { ServicesMenu } from './ServicesMenu.jsx';
import { TopBarTools } from './TopBarTools.jsx';
import { WorkspaceFolderButton } from './WorkspaceFolderButton.jsx';
import { TopBarTitle } from './TopBarTitle.jsx';
import { DropOverlay } from './DropOverlay.jsx';

export default function ChatTopBar({ ctx }) {
  const { activeMissing, activeModel, activeSession, autoSpeak, browserOpen, diffFile, dragOver, exportChatMarkdown, messages, modelReady, modelsData, openStudio, overviewOpen, previewArtifact, quickSvc, reviewOpen, sbOpen, sessionId, setBrowserOpen, setCmdOpen, setModelPopOpen, setSbOpen, setSvcPopOpen, setTheme, showStrataUpdate, status, strataUpdating, streaming, svcPopOpen, svcPopRef, theme, toast, toggleAutoSpeak, toggleOverviewOpen, toggleStarSession, } = ctx;
  const [busySvc, setBusySvc] = useState(null);
  const engineState = strataUpdating ? "Strata güncelleniyor" : !status ? "Kapalı" : !modelReady ? "Model bekleniyor" : streaming ? "Çalışıyor" : "Hazır";
  const rightSplitOpen = Boolean(browserOpen || reviewOpen || diffFile || previewArtifact);
  return (
    <>
        <DropOverlay dragOver={dragOver} />

        <header className={`@container h-[46px] ${sbOpen ? "px-4" : "pl-3 pr-4"} flex items-center justify-between gap-3 shrink-0 z-20 glass-header`}>
          <TopBarTitle
            sbOpen={sbOpen}
            openStudio={openStudio}
            setSbOpen={setSbOpen}
            activeSession={activeSession}
            rightSplitOpen={rightSplitOpen}
            toggleStarSession={toggleStarSession}
          />

          <div className="flex items-center gap-2 shrink-0">
            {/* Çalışmalar Klasörü (aktif sohbet sandbox'ı veya genel calismalar/) */}
            <WorkspaceFolderButton rightSplitOpen={rightSplitOpen} sessionId={sessionId} toast={toast} />

            {/* Birleşik Araç Grubu — Antigravity düz üst çubuk */}
            <TopBarTools
              {...{
                toggleAutoSpeak, autoSpeak, setCmdOpen, setTheme, theme, messages, exportChatMarkdown,
                toggleOverviewOpen, overviewOpen, rightSplitOpen,
              }}
            />

            <ServicesMenu
              {...{
                svcPopRef, setSvcPopOpen, setModelPopOpen, engineState, svcPopOpen, strataUpdating,
                status, modelReady, streaming, modelsData, showStrataUpdate, busySvc, setBusySvc,
                quickSvc,
              }}
            />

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

        <MissingModelBanner activeMissing={activeMissing} activeModel={activeModel} openStudio={openStudio} />

    </>
  );
}
