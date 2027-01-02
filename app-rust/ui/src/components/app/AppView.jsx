import { AnimatePresence, motion } from 'framer-motion';
import ChatSidebar from '../chat/sidebar/ChatSidebar.jsx';
import ChatStage from '../chat/ChatStage.jsx';
import AppDrawers from './AppDrawers.jsx';
import { ToastStack, ConfirmDialog } from '../status/Notifications.jsx';

// Ana ekranın yerleşimi.
export function AppView({
  modelPopOpen, svcPopOpen, setModelPopOpen, setSvcPopOpen, ctx, layout, attachAnyFile, setDragOver,
  setInput, toast, inputRef, messages, viewportW, sbOpen, overviewOpen, rightDrawerOpen, strataUpdate,
  strataUp, cloudActive, quickSvc, scrollRef, chatContentRef, character, theme, sessionId, todos,
  streaming, fileSummary, latestCheckpoint, resumeRun, openReviewPanel, clearAllTodos,
  onAcceptOrDismissDiff, studioMounted, studioOpen, studioTab, setStudioOpen, askConfirm, refreshStatus,
  loadModels, setCompareOpen, setEffort, status, setTheme, autoSpeak, toggleAutoSpeak, insertText,
  cmdOpen, setCmdOpen, sessions, modelsData, newChat, openSession, openStudio, activateModel,
  browserOpen, previewArtifact, confirmDialog, compareOpen, setRightPaneWidth, browserRefreshTick,
  setAttachedDocs, setBrowserOpen, activeModel, reviewOpen, allSessionFileSummary, reviewInitialPath,
  markPathsReverted, setReviewWidth, setReviewOpen, setArtifactWidth, setPreviewArtifact, toasts,
  dismissToast, resolveConfirm,
}) {
  return (
    <div className="flex h-dvh w-screen app-glass-bg text-[var(--text-primary)] overflow-hidden">
      <AnimatePresence>
        {(modelPopOpen || svcPopOpen) && (
          <motion.div
            key="popover-backdrop"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.14 }}
            className="fixed inset-0 z-10"
            onClick={() => {
              setModelPopOpen(false);
              setSvcPopOpen(false);
            }}
          />
        )}
      </AnimatePresence>

      {/* ================= SIDEBAR ================= */}
      <ChatSidebar ctx={ctx} />

      {/* ================= MAIN STAGE ================= */}
      <ChatStage
        {...{
          ctx, layout, attachAnyFile, setDragOver, setInput, toast, inputRef, messages, viewportW, sbOpen,
          overviewOpen, rightDrawerOpen, strataUpdate, strataUp, cloudActive, quickSvc, scrollRef,
          chatContentRef, character, theme, sessionId, todos, streaming, fileSummary, latestCheckpoint,
          resumeRun, openReviewPanel, clearAllTodos, onAcceptOrDismissDiff,
        }}
      />

      <AppDrawers
        {...{
          studioMounted, studioOpen, studioTab, setStudioOpen, toast, askConfirm, refreshStatus, loadModels,
          setCompareOpen, setEffort, status, strataUpdate, theme, setTheme, autoSpeak, toggleAutoSpeak,
          insertText, cmdOpen, setCmdOpen, sessions, modelsData, newChat, openSession, openStudio,
          activateModel, browserOpen, previewArtifact, confirmDialog, compareOpen, layout, setRightPaneWidth,
          browserRefreshTick, setAttachedDocs, inputRef, setBrowserOpen, activeModel, reviewOpen, fileSummary,
          allSessionFileSummary, reviewInitialPath, markPathsReverted, onAcceptOrDismissDiff, setReviewWidth,
          streaming, setReviewOpen, setArtifactWidth, setPreviewArtifact,
        }}
      />

      {/* ================= TOASTS & CONFIRM DIALOG ================= */}
      <ToastStack toasts={toasts} onDismiss={dismissToast} />
      <ConfirmDialog dialog={confirmDialog} onResolve={resolveConfirm} />
    </div>
  );
}
