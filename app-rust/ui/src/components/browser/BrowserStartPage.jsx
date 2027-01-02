import BrowserStart from "./BrowserStart.jsx";
import { ENGINES, getFaviconUrl } from "./browserTabs.jsx";

// Boş sekmede gösterilen başlangıç sayfası.
export default function BrowserStartPage({ atHome, bookmarks, clearHistory, engine, handleNavigate, historyList, saveBookmarks, selectEngine }) {
  return (
    <>
      {atHome && (
        <BrowserStart
          engines={ENGINES}
          engine={engine}
          onEngine={selectEngine}
          bookmarks={bookmarks}
          history={historyList}
          iconOf={getFaviconUrl}
          onOpen={(url) => handleNavigate(null, url)}
          onRemoveBookmark={(url) => saveBookmarks(bookmarks.filter((b) => b.url !== url))}
          onClearHistory={clearHistory}
        />
      )}
    </>
  );
}
