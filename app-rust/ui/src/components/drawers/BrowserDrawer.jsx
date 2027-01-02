import { AgentBrowserDrawer } from '../app/AppDrawers.jsx';

// Tarayıcı paneli.
export function BrowserDrawer({
  browserOpen, previewArtifact, studioOpen, cmdOpen, confirmDialog, compareOpen, layout,
  setRightPaneWidth, browserRefreshTick, setAttachedDocs, toast, inputRef, setBrowserOpen,
}) {
  return (
    <>
      {browserOpen && (
        <AgentBrowserDrawer
          open={!previewArtifact}
          obstructed={Boolean(studioOpen || cmdOpen || confirmDialog || compareOpen)}
          width={layout.paneWidth}
          onResize={setRightPaneWidth}
          refreshTick={browserRefreshTick}
          onSendPageToChat={(page) => {
            const title = String(page?.title || page?.url || "Web Sayfası").trim();
            const url = String(page?.url || "").trim();
            const txt = String(page?.text || "").trim().slice(0, 6000);
            setAttachedDocs((prev) => [
              ...prev.slice(-4),
              {
                filename: `${title.slice(0, 40)}.web`,
                chars: txt.length,
                text: `URL: ${url}\n\n${txt}`,
              },
            ]);
            toast(`Sayfa sohbete eklendi: ${title.slice(0, 36)}`, "ok");
            setTimeout(() => inputRef.current?.focus(), 40);
          }}
          onClose={() => setBrowserOpen(false)}
        />
      )}
    </>
  );
}
