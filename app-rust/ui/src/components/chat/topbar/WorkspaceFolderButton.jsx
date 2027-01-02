import { api } from '../../../api.js';
import { sessionUrl } from '../../../utils/app/sessionUrl.js';
import { FolderOpen } from 'lucide-react';

// Sohbetin çalışma klasörünü açan düğme.
export function WorkspaceFolderButton({ rightSplitOpen, sessionId, toast }) {
  return (
    <>
      {!rightSplitOpen && (
        <button
          type="button"
          onClick={async () => {
            let target = "calismalar";
            if (sessionId) {
              try {
                const sb = await api(sessionUrl(sessionId, "/sandbox"));
                if (sb?.exists && sb?.path) target = sb.path;
              } catch (e) {
                toast?.(`Çalışma klasörü sorgulanamadı: ${e?.message || "bağlantı hatası"}`, "err");
              }
            }
            try {
              const res = await api("/api/reveal-file", {
                method: "POST",
                body: JSON.stringify({ path: target }),
              });
              if (res?.ok === false) {
                toast?.(res?.error || "Klasör açılamadı.", "err");
              }
            } catch (e) {
              toast?.(`Klasör açılamadı: ${e?.message || "bağlantı hatası"}`, "err");
            }
          }}
          title="Bu sohbetin çalışma klasörünü aç"
          className="hidden @3xl:inline-flex items-center gap-1.5 h-7 px-2 rounded-lg text-[12px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
        >
          <FolderOpen className="w-3.5 h-3.5 opacity-80 shrink-0" />
          <span>Çalışmalar</span>
        </button>
      )}
    </>
  );
}
