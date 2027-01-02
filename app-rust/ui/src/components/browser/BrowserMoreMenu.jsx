import { Search, BookOpen, Check, Copy, Loader2, Database, Bug, ZoomOut, ZoomIn } from 'lucide-react';
import { copyText } from '../../utils/files/clipboard.js';
import { PanelButton } from '../drawers/SidePanel.jsx';

// Sayfa araçları menüsü.
export function BrowserMoreMenu({
  moreOpen, atHome, openTool, setFindOpen, schedule, findInputRef, sendAction, currentUrl, setCopiedUrl,
  copiedUrl, savingRag, handleSaveToRag, ragSavedMsg, onSendPageToChat, handleSendErrorsToChat, zoomPct,
  adjustZoom,
}) {
  return (
    <>
      {moreOpen && !atHome && (
        <div className="browser-tools">
          <button type="button" onClick={openTool(() => { setFindOpen(true); schedule(() => findInputRef.current?.focus(), 40); })}><Search aria-hidden="true" /> Sayfada bul</button>
          <button type="button" onClick={openTool(() => sendAction({ action: "reader_mode" }))}><BookOpen aria-hidden="true" /> Okuma görünümü</button>
          <button type="button" onClick={async () => { if (await copyText(currentUrl)) { setCopiedUrl(true); schedule(() => setCopiedUrl(false), 1200); } }}>{copiedUrl ? <Check aria-hidden="true" /> : <Copy aria-hidden="true" />} {copiedUrl ? "Kopyalandı" : "Adresi kopyala"}</button>
          <button type="button" disabled={savingRag} title="Sayfayı belge aramasına ekler" onClick={handleSaveToRag}>{savingRag ? <Loader2 className="animate-spin" aria-hidden="true" /> : <Database aria-hidden="true" />} {ragSavedMsg || "Belgelere kaydet"}</button>
          {onSendPageToChat && <button type="button" title="Konsol ve ağ hatalarını sohbete ekler" onClick={handleSendErrorsToChat}><Bug aria-hidden="true" /> Hataları ekle</button>}
          <div role="group" aria-label="Yakınlık">
            <PanelButton icon={ZoomOut} label="Uzaklaştır" iconClassName="!w-3.5 !h-3.5" disabled={zoomPct <= 60} onClick={() => adjustZoom(-10)} />
            <span className="tabular">%{zoomPct}</span>
            <PanelButton icon={ZoomIn} label="Yakınlaştır" iconClassName="!w-3.5 !h-3.5" disabled={zoomPct >= 180} onClick={() => adjustZoom(10)} />
          </div>
        </div>
      )}
    </>
  );
}
