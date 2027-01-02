import { StudioModal } from '../app/AppDrawers.jsx';

// Ayarlar penceresi.
export function StudioDrawer({
  studioMounted, studioOpen, studioTab, setStudioOpen, toast, askConfirm, refreshStatus, loadModels,
  setCompareOpen, setEffort, status, strataUpdate, theme, setTheme, autoSpeak, toggleAutoSpeak,
  insertText,
}) {
  return (
    <>
      {studioMounted && (
        <StudioModal
          open={studioOpen}
          initialTab={studioTab}
          onClose={() => setStudioOpen(false)}
          toast={toast}
          askConfirm={askConfirm}
          onRefreshStatus={() => {
            refreshStatus();
            loadModels();
          }}
          onOpenCompare={() => setCompareOpen(true)}
          onEffortChange={(next) => setEffort(next, false)}
          status={status}
          strataUpdate={strataUpdate}
          onPollStatus={refreshStatus}
          theme={theme}
          onThemeChange={setTheme}
          autoSpeak={autoSpeak}
          onToggleAutoSpeak={toggleAutoSpeak}
          onInsertText={insertText}
        />
      )}
    </>
  );
}
