import { apiOk } from '../../api.js';
import { writeStored, removeStored } from '../../utils/app/storage.js';

// Sayfayı sohbete ya da belge aramasına aktarma, yer imleri ve arama motoru.
export function useBrowserPageTools({
  extracting, onSendPageToChat, setExtracting, setBrowserErr, setMoreOpen, currentUrl, savingRag,
  setSavingRag, setRagSavedMsg, activeTab, schedule, setBookmarks, setHistoryList, isBookmarked,
  bookmarks, setEngine,
}) {
  const handleExtractToChat = async () => {
    if (extracting || !onSendPageToChat) return;
    setExtracting(true);
    try {
      const d = await apiOk("/api/browser/native/extract", { method: "POST" });
      const preferred = d.selection ? `[Seçili Metin]\n${d.selection}` : d.text;
      setBrowserErr("");
      onSendPageToChat({ ...d, text: preferred });
    } catch (e) {
      setBrowserErr(`Sayfa içeriği alınamadı: ${e?.message || "bağlantı hatası"}`);
    } finally { setExtracting(false); }
  };

  const handleSendErrorsToChat = async () => {
    if (extracting || !onSendPageToChat) return;
    setExtracting(true);
    setMoreOpen(false);
    try {
      const d = await apiOk("/api/browser/native/extract", { method: "POST" });
      const cErrs = Array.isArray(d.console_errors) ? d.console_errors : [];
      const nErrs = Array.isArray(d.net_errors) ? d.net_errors : [];
      const lines = [];
      if (cErrs.length > 0) {
        lines.push("Konsol Hataları:");
        for (const e of cErrs) lines.push(`- [${e.level || "error"}] ${e.text || ""}`);
      }
      if (nErrs.length > 0) {
        lines.push("Ağ Hataları (HTTP >= 400 / Bağlantı):");
        for (const e of nErrs) lines.push(`- [${e.status ?? 0}] ${e.url || ""} ${e.error || ""}`.trim());
      }
      const report = lines.length > 0
        ? lines.join("\n")
        : "Bu sayfada şu ana kadar konsol veya ağ hatası yakalanmadı.";
      setBrowserErr("");
      onSendPageToChat({ url: d.url || currentUrl, title: `${d.title || "Sayfa"} hata raporu`, text: report });
    } catch (e) {
      setBrowserErr(`Sayfa hata raporu alınamadı: ${e?.message || "bağlantı hatası"}`);
    } finally { setExtracting(false); }
  };

  const handleSaveToRag = async () => {
    if (savingRag) return;
    setSavingRag(true);
    setRagSavedMsg("");
    try {
      await apiOk("/api/browser/native/rag-save", {
        method: "POST",
        body: JSON.stringify({ url: currentUrl, title: activeTab?.title || "" }),
      });
      setRagSavedMsg("Kaydedildi");
      schedule(() => setRagSavedMsg(""), 2400);
    } catch {
      setRagSavedMsg("Kaydedilemedi");
      schedule(() => setRagSavedMsg(""), 2400);
    } finally {
      setSavingRag(false);
    }
  };

  const saveBookmarks = (next) => {
    setBookmarks(next);
    writeStored("minus-browser-bookmarks", JSON.stringify(next));
  };

  const clearHistory = () => {
    setHistoryList([]);
    try { removeStored("minus-browser-history"); } catch {}
  };

  const toggleBookmark = () => {
    if (!currentUrl || currentUrl.includes("/browser-home")) return;
    saveBookmarks(isBookmarked
      ? bookmarks.filter((b) => b.url !== currentUrl)
      : [{ url: currentUrl, title: activeTab?.title || currentUrl }, ...bookmarks].slice(0, 20));
  };

  const selectEngine = (id) => {
    setEngine(id);
    writeStored("minus-search-engine", id);
  };
  return {
    handleExtractToChat, toggleBookmark, handleSaveToRag, handleSendErrorsToChat, clearHistory,
    saveBookmarks, selectEngine,
  };
}
