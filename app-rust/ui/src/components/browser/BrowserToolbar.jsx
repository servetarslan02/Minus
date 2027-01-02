import { ArrowLeft, ArrowRight, Home, Loader2, MessageSquarePlus, MoreHorizontal, RotateCw, Star } from "lucide-react";
import { PanelButton } from "../drawers/SidePanel.jsx";

// Adres çubuğu ve gezinme düğmeleri.
export default function BrowserToolbar({ atHome, extracting, handleExtractToChat, handleNavigate, isBookmarked, moreOpen, onSendPageToChat, schedule, sendAction, setMoreOpen, setUrlFocused, setUrlInput, toggleBookmark, urlInput, urlInputRef }) {
  return (
    <form onSubmit={handleNavigate} className="side-panel-tools !h-[50px] !gap-0.5">
      <PanelButton icon={ArrowLeft} label="Geri" onClick={() => sendAction({ action: "back" })} />
      <PanelButton icon={ArrowRight} label="İleri" onClick={() => sendAction({ action: "forward" })} />
      <PanelButton icon={RotateCw} label="Yenile" iconClassName="!w-3.5 !h-3.5" disabled={atHome} onClick={() => sendAction({ action: "reload" })} />
      <PanelButton icon={Home} label="Başlangıç sayfası" iconClassName="!w-3.5 !h-3.5" disabled={atHome} onClick={() => sendAction({ action: "home" })} />
      <div className="browser-address">
        <input
          ref={urlInputRef}
          data-browser-url="1"
          type="text"
          aria-label="Adres ya da arama"
          spellCheck={false}
          value={urlInput}
          onChange={(e) => setUrlInput(e.target.value)}
          onFocus={(e) => { setUrlFocused(true); e.target.select(); }}
          onBlur={() => schedule(() => setUrlFocused(false), 160)}
          onKeyDown={(e) => e.key === "Escape" && e.currentTarget.blur()}
          placeholder="Ara ya da adres yaz"
        />
        {!atHome && <PanelButton icon={Star} label={isBookmarked ? "Yer iminden çıkar" : "Yer imine ekle"} aria-pressed={isBookmarked} className="!w-7 !h-7" iconClassName={`!w-3.5 !h-3.5 ${isBookmarked ? "fill-current text-[var(--warning)]" : ""}`} onClick={toggleBookmark} />}
      </div>
      {onSendPageToChat && <PanelButton icon={extracting ? Loader2 : MessageSquarePlus} label="Sayfayı sohbete ekle" iconClassName={extracting ? "animate-spin" : ""} disabled={extracting || atHome} onClick={handleExtractToChat} />}
      <PanelButton icon={MoreHorizontal} label="Sayfa araçları" active={moreOpen && !atHome} disabled={atHome} aria-expanded={moreOpen && !atHome} onClick={() => setMoreOpen((v) => !v)} />
    </form>
  );
}
