import { foldTr } from "../../utils/chat/chatHelpers.js";
import { isHome } from '../browser/browserTabs.jsx';
import { useBrowserShortcuts } from '../browser/useBrowserShortcuts.js';
import { useBrowserPageTools } from '../browser/useBrowserPageTools.js';
import { useBrowserFields } from '../browser/useBrowserFields.js';
import { BrowserPanel } from '../browser/BrowserPanel.jsx';
import { useBrowserActions } from '../browser/useBrowserActions.js';

export default function AgentBrowserDrawer({
  open,
  obstructed = false,
  width = 580,
  onResize,
  refreshTick = 0,
  onSendPageToChat,
  onClose,
}) {
  const {
    tabs, urlInput, bookmarks, activeTabRef, setHistoryList, setUrlInput, setTabs, setAgentAction,
    setBrowserErr, hostRef, schedule, draggingRef, setResizing, setExpanded, setUrlFocused, engine,
    extracting, setExtracting, setMoreOpen, savingRag, setSavingRag, setRagSavedMsg, setBookmarks,
    setEngine, expanded, savedWidthRef, zoomPct, setZoomPct, closedTabsRef, urlInputRef, setFindOpen,
    findInputRef, urlFocused, historyList, resizing, moreOpen, setCopiedUrl, copiedUrl, ragSavedMsg,
    findOpen, findQuery, setFindQuery, agentAction, browserErr,
  } = useBrowserFields({ width });

  const activeTab = tabs.find((t) => t.active) || null;
  const activeTabId = activeTab?.id;
  const currentUrl = activeTab?.url || urlInput;
  const atHome = isHome(activeTab?.url);
  const isBookmarked = bookmarks.some((b) => b.url === currentUrl);

  const { sendAction, startResize, onResizeMove, endResize, handleNavigate } = useBrowserActions({
    activeTabRef, activeTabId, tabs, setHistoryList, setUrlInput, setTabs, setAgentAction, setBrowserErr,
    hostRef, open, obstructed, schedule, refreshTick, draggingRef, setResizing, onResize, setExpanded,
    urlInput, setUrlFocused, engine,
  });

  const {
    handleExtractToChat, toggleBookmark, handleSaveToRag, handleSendErrorsToChat, clearHistory,
    saveBookmarks, selectEngine,
  } = useBrowserPageTools({
    extracting, onSendPageToChat, setExtracting, setBrowserErr, setMoreOpen, currentUrl, savingRag,
    setSavingRag, setRagSavedMsg, activeTab, schedule, setBookmarks, setHistoryList, isBookmarked,
    bookmarks, setEngine,
  });

  const { toggleExpand, adjustZoom } = useBrowserShortcuts({
    onResize, expanded, savedWidthRef, width, setExpanded, zoomPct, setZoomPct, sendAction, open,
    obstructed, closedTabsRef, activeTabId, activeTab, urlInputRef, setFindOpen, schedule, findInputRef,
  });

  const qLow = foldTr(urlInput.trim());
  const suggestions = urlFocused
    ? [...bookmarks.map((b) => ({ ...b, bm: true })), ...historyList.filter((h) => !bookmarks.some((b) => b.url === h.url))]
        .filter((s) => !qLow || foldTr(s.url).includes(qLow) || foldTr(s.title).includes(qLow))
        .slice(0, 6)
    : [];

  const openTool = (next) => () => {
    setMoreOpen(false);
    next();
  };
  const shownTabs = tabs.length > 0 ? tabs : [{ id: 1, title: "Yeni Sekme", active: true }];
  const closeTab = (t) => {
    if (t.url && !t.url.includes("/browser-home")) closedTabsRef.current.push(t.url);
    sendAction({ action: "close_tab", id: t.id });
  };
  if (!open) return null;

  // Siteler WebView2'nin kendi penceresinde çizilir ve HTML'in üstünde kalır. Bu yüzden araçlar ve öneriler açılır
  // menü değil, sayfayı aşağı iten satırlardır.
  return (
    <BrowserPanel
      {...{
        width, startResize, onResizeMove, endResize, resizing, activeTabRef, closeTab, expanded, onClose,
        sendAction, shownTabs, toggleExpand, atHome, extracting, handleExtractToChat, handleNavigate,
        isBookmarked, moreOpen, onSendPageToChat, schedule, setMoreOpen, setUrlFocused, setUrlInput,
        toggleBookmark, urlInput, urlInputRef, openTool, setFindOpen, findInputRef, currentUrl,
        setCopiedUrl, copiedUrl, savingRag, handleSaveToRag, ragSavedMsg, handleSendErrorsToChat,
        zoomPct, adjustZoom, suggestions, findOpen, findQuery, setFindQuery, agentAction, browserErr,
        setBrowserErr, hostRef, bookmarks, clearHistory, engine, historyList, saveBookmarks,
        selectEngine,
      }}
    />
  );
}
