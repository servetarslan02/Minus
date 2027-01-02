import { Suspense, lazy } from "react";
import { UiErrorBoundary } from "../../UiErrorBoundary.jsx";
import { ReviewDrawer } from '../drawers/ReviewDrawer.jsx';
import { BrowserDrawer } from '../drawers/BrowserDrawer.jsx';
import { StudioDrawer } from '../drawers/StudioDrawer.jsx';

export const StudioModal = lazy(() => import("../studio/StudioModal.jsx"));

const CompareModal = lazy(() => import("../compare/CompareModal.jsx"));

const CommandPalette = lazy(() => import("../palette/CommandPalette.jsx"));

const ArtifactDrawer = lazy(() => import("../drawers/ArtifactDrawer.jsx"));

export const AgentBrowserDrawer = lazy(() => import("../drawers/AgentBrowserDrawer.jsx"));

// Ayarlar, komut paleti, tarayıcı, karşılaştırma, değişiklik ve önizleme panelleri.
export default function AppDrawers({
  studioMounted,
  studioOpen,
  studioTab,
  setStudioOpen,
  toast,
  askConfirm,
  refreshStatus,
  loadModels,
  setCompareOpen,
  setEffort,
  status,
  strataUpdate,
  theme,
  setTheme,
  autoSpeak,
  toggleAutoSpeak,
  insertText,
  cmdOpen,
  setCmdOpen,
  sessions,
  modelsData,
  newChat,
  openSession,
  openStudio,
  activateModel,
  browserOpen,
  previewArtifact,
  confirmDialog,
  compareOpen,
  layout,
  setRightPaneWidth,
  browserRefreshTick,
  setAttachedDocs,
  inputRef,
  setBrowserOpen,
  activeModel,
  reviewOpen,
  fileSummary,
  allSessionFileSummary,
  reviewInitialPath,
  markPathsReverted,
  onAcceptOrDismissDiff,
  setReviewWidth,
  streaming,
  setReviewOpen,
  setArtifactWidth,
  setPreviewArtifact,
}) {
  return (
    <>
      {/* ================= STUDIO MODAL (Lazy) ================= */}
      <UiErrorBoundary
        onRecover={() => {
          setStudioOpen(false);
          setCmdOpen(false);
          setBrowserOpen(false);
          setPreviewArtifact(null);
        }}
      >
      <Suspense fallback={null}>
        <StudioDrawer
          {...{
            studioMounted, studioOpen, studioTab, setStudioOpen, toast, askConfirm, refreshStatus,
            loadModels, setCompareOpen, setEffort, status, strataUpdate, theme, setTheme, autoSpeak,
            toggleAutoSpeak, insertText,
          }}
        />
      </Suspense>

      {/* ================= COMMAND PALETTE (Ctrl+P, Lazy) ================= */}
      <Suspense fallback={null}>
        {cmdOpen && (
          <CommandPalette
            open={cmdOpen}
            onClose={() => setCmdOpen(false)}
            sessions={sessions}
            models={modelsData?.models || []}
            theme={theme}
            onToggleTheme={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
            onNewChat={newChat}
            onOpenSession={openSession}
            onOpenStudio={openStudio}
            onActivateModel={activateModel}
            onInsertText={insertText}
            toast={toast}
          />
        )}
      </Suspense>

      {/* ================= LIVE AGENT BROWSER SPLIT-PANE (Native 60 FPS WebView2) ================= */}
      <Suspense fallback={null}>
        <BrowserDrawer
          {...{
            browserOpen, previewArtifact, studioOpen, cmdOpen, confirmDialog, compareOpen, layout,
            setRightPaneWidth, browserRefreshTick, setAttachedDocs, toast, inputRef, setBrowserOpen,
          }}
        />
      </Suspense>

      {/* ================= MODEL COMPARE ARENA MODAL (Lazy) ================= */}
      <Suspense fallback={null}>
        {compareOpen && (
          <CompareModal
            open={compareOpen}
            onClose={() => setCompareOpen(false)}
            activeModel={activeModel}
            models={modelsData?.models}
            onOpenCloud={() => {
              setCompareOpen(false);
              openStudio("cloud");
            }}
            theme={theme}
          />
        )}
      </Suspense>

      {/* ================= RIGHT ANTIGRAVITY REVIEW PANEL ================= */}
      {reviewOpen && (
        <ReviewDrawer
          {...{
            fileSummary, allSessionFileSummary, reviewInitialPath, askConfirm, markPathsReverted,
            onAcceptOrDismissDiff, layout, setReviewWidth, streaming, theme, setReviewOpen, toast,
          }}
        />
      )}

      {/* ================= ARTIFACT PREVIEW DRAWER (Lazy) ================= */}
      <Suspense fallback={null}>
        {previewArtifact && (
          <ArtifactDrawer
            artifact={previewArtifact}
            theme={theme}
            width={layout.paneWidth}
            onWidthWanted={setArtifactWidth}
            onClose={() => setPreviewArtifact(null)}
          />
        )}
      </Suspense>
      </UiErrorBoundary>
    </>
  );
}
