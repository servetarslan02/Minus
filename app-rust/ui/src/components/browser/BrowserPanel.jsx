import BrowserTabStrip from './BrowserTabStrip.jsx';
import BrowserToolbar from './BrowserToolbar.jsx';
import { BrowserMoreMenu } from './BrowserMoreMenu.jsx';
import { BrowserSuggestions } from './BrowserSuggestions.jsx';
import { Search, X } from 'lucide-react';
import { PanelButton } from '../drawers/SidePanel.jsx';
import BrowserStartPage from './BrowserStartPage.jsx';

// Tarayıcı panelinin görünümü.
export function BrowserPanel({
  width, startResize, onResizeMove, endResize, resizing, activeTabRef, closeTab, expanded, onClose,
  sendAction, shownTabs, toggleExpand, atHome, extracting, handleExtractToChat, handleNavigate,
  isBookmarked, moreOpen, onSendPageToChat, schedule, setMoreOpen, setUrlFocused, setUrlInput,
  toggleBookmark, urlInput, urlInputRef, openTool, setFindOpen, findInputRef, currentUrl, setCopiedUrl,
  copiedUrl, savingRag, handleSaveToRag, ragSavedMsg, handleSendErrorsToChat, zoomPct, adjustZoom,
  suggestions, findOpen, findQuery, setFindQuery, agentAction, browserErr, setBrowserErr, hostRef,
  bookmarks, clearHistory, engine, historyList, saveBookmarks, selectEngine,
}) {
  return (
    <aside data-browser-drawer="1" aria-label="Tarayıcı" style={{ width: `${width}px` }} className="side-panel select-none">
      <div
        role="separator"
        aria-orientation="vertical"
        aria-label="Panel genişliği"
        onPointerDown={startResize}
        onPointerMove={onResizeMove}
        onPointerUp={endResize}
        onPointerCancel={endResize}
        data-dragging={resizing || undefined}
        className="side-panel-grip"
      />
      <BrowserTabStrip {...{ activeTabRef, closeTab, expanded, onClose, sendAction, shownTabs, toggleExpand }} />

      <div className="side-panel-card">
        <BrowserToolbar {...{ atHome, extracting, handleExtractToChat, handleNavigate, isBookmarked, moreOpen, onSendPageToChat, schedule, sendAction, setMoreOpen, setUrlFocused, setUrlInput, toggleBookmark, urlInput, urlInputRef }} />

        <BrowserMoreMenu
          {...{
            moreOpen, atHome, openTool, setFindOpen, schedule, findInputRef, sendAction, currentUrl,
            setCopiedUrl, copiedUrl, savingRag, handleSaveToRag, ragSavedMsg, onSendPageToChat,
            handleSendErrorsToChat, zoomPct, adjustZoom,
          }}
        />

        <BrowserSuggestions suggestions={suggestions} handleNavigate={handleNavigate} />

        {findOpen && (
          <form onSubmit={(e) => { e.preventDefault(); sendAction({ action: "find", query: findQuery }); }} className="panel-search">
            <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
            <input ref={findInputRef} type="text" aria-label="Sayfada bul" value={findQuery} onChange={(e) => setFindQuery(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); setFindOpen(false); } }} placeholder="Sayfada bul, sonraki için Enter" />
            <PanelButton icon={X} label="Aramayı kapat" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => setFindOpen(false)} />
          </form>
        )}
        {agentAction?.tool && (
          <div className="browser-agent" role="status"><span className="overview-bar" data-state="live" aria-hidden="true" /> Minus bu sayfada çalışıyor</div>
        )}
        {browserErr && (
          <div role="alert" className="browser-error">
            <span className="flex-1 min-w-0 break-words">{browserErr}</span>
            <PanelButton icon={X} label="Hatayı kapat" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => setBrowserErr("")} />
          </div>
        )}

        <div ref={hostRef} className="browser-page">
          <BrowserStartPage {...{ atHome, bookmarks, clearHistory, engine, handleNavigate, historyList, saveBookmarks, selectEngine }} />
        </div>
      </div>
    </aside>
  );
}
