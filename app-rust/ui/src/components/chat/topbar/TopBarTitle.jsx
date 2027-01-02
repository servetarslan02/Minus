import { MinusLogo } from '../../common/ui.jsx';
import { ChevronDown, PanelLeft, Star } from 'lucide-react';
import { sessionTitle } from '../../../utils/chat/chatHelpers.js';

// Sohbet başlığı ve kenar çubuğu düğmeleri.
export function TopBarTitle({ sbOpen, openStudio, setSbOpen, activeSession, rightSplitOpen, toggleStarSession }) {
  return (
    <div className="flex items-center gap-1.5 min-w-0 flex-1">
      {!sbOpen && (
        <>
          <button
            type="button"
            onClick={() => openStudio("models")}
            title="Minus ayarları"
            className="inline-flex items-center gap-1 px-1.5 py-1 rounded-lg hover:bg-[var(--bg-hover)] transition cursor-pointer shrink-0"
          >
            <MinusLogo size={22} />
            <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)]" />
          </button>
          <button
            type="button"
            onClick={() => setSbOpen(true)}
            className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition shrink-0 mr-1.5"
            title="Kenar çubuğunu aç"
          >
            <PanelLeft className="w-4 h-4" />
          </button>
        </>
      )}

      {/* Temiz Antigravity Başlık */}
      <div className="flex items-center gap-1.5 min-w-0 text-[13.5px] select-none">
        <span className="hidden @xl:inline text-[var(--text-muted)] font-medium shrink-0">Minus</span>
        <span className="hidden @xl:inline text-[var(--text-muted)]/50 shrink-0">/</span>
        <span className="text-[var(--text-primary)] font-medium truncate max-w-[440px]" title={activeSession ? sessionTitle(activeSession) : undefined}>
          {sessionTitle(activeSession)}
        </span>
        {!rightSplitOpen && activeSession && (
          <button
            type="button"
            onClick={() => toggleStarSession(activeSession)}
            className={`p-1 rounded-md transition cursor-pointer shrink-0 ${
              activeSession.starred
                ? "text-[var(--warning)] hover:bg-[var(--bg-hover)]"
                : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
            }`}
            title={activeSession.starred ? "Yıldızı kaldır" : "Görüşmeyi yıldızla"}
          >
            <Star className={`w-3.5 h-3.5 ${activeSession.starred ? "fill-current" : ""}`} />
          </button>
        )}
      </div>
    </div>
  );
}
