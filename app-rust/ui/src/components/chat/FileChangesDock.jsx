import React, { useMemo, useState } from "react";
import { Check, CheckCircle2, FileCode2, Undo2, X } from "lucide-react";
import { api } from "../../api.js";

const FILE_MUTATION_TOOLS = new Set(["dosya_duzenle", "dosya_yaz", "edit_file", "write_file"]);

export function extractSessionFileChanges(messages) {
  const map = new Map();
  let lastMutationMsgIdx = -1;
  (messages || []).forEach((m, idx) => {
    if (m?.role !== "assistant") return;
    for (const b of m.blocks || []) {
      if (b?.type !== "tool" || !FILE_MUTATION_TOOLS.has(b.name)) continue;
      let p = "";
      let parsedArgs = null;
      if (b.args) {
        try {
          parsedArgs = typeof b.args === "string" ? JSON.parse(b.args) : b.args;
          p = String(parsedArgs?.dosya || parsedArgs?.path || parsedArgs?.file_path || "").trim();
        } catch {}
      }
      if (!p && typeof b.result === "string") {
        const match = b.result.match(/(?:Düzenlendi|Yazıldı):\s*([^\r\n(]+)/);
        if (match) p = match[1].trim();
      }
      if (!p) continue;
      lastMutationMsgIdx = idx;
      const name = p.split(/[\\/]/).pop() || p;
      let added = 0;
      let removed = 0;
      let toolDiff = "";
      if (typeof b.result === "string" && b.result.includes("```diff\n")) {
        const i = b.result.indexOf("```diff\n");
        const rest = b.result.slice(i + 8);
        const end = rest.lastIndexOf("```");
        toolDiff = (end >= 0 ? rest.slice(0, end) : rest).replace(/\n$/, "");
        for (const ln of toolDiff.split("\n")) {
          if (ln.startsWith("+") && !ln.startsWith("+++")) added += 1;
          else if (ln.startsWith("-") && !ln.startsWith("---")) removed += 1;
        }
      } else if (
        (b.name === "dosya_yaz" || b.name === "write_file") &&
        parsedArgs &&
        typeof parsedArgs.content === "string"
      ) {
        const norm = parsedArgs.content.replace(/\r\n/g, "\n");
        const lineCnt = norm.length === 0 ? 0 : norm.replace(/\n$/, "").split("\n").length;
        added += lineCnt;
      }
      const prev = map.get(p);
      const isWriteTool = b.name === "dosya_yaz" || b.name === "write_file";
      if (isWriteTool) {
        // Yeni dosya yazıldıysa (veya baştan üzerine yazıldıysa) net satır sayısı yazılan içerik kadardır
        map.set(p, {
          path: p,
          name,
          added,
          removed: 0,
          createdInSession: true,
          toolDiff: prev?.toolDiff || "",
        });
      } else if (prev?.createdInSession) {
        // Bu oturumda sıfırdan yazılıp ardından düzenlenen dosya: net satır sayısını tutarlı hesapla
        const netAdded = Math.max(0, (prev.added || 0) + added - removed);
        map.set(p, {
          path: p,
          name,
          added: netAdded,
          removed: 0,
          createdInSession: true,
          toolDiff: toolDiff || prev.toolDiff || "",
        });
      } else {
        map.set(p, {
          path: p,
          name,
          added: (prev?.added || 0) + added,
          removed: (prev?.removed || 0) + removed,
          createdInSession: false,
          toolDiff: toolDiff || prev?.toolDiff || "",
        });
      }
    }
  });
  return { files: Array.from(map.values()), signature: `${lastMutationMsgIdx}:${map.size}` };
}

export default function FileChangesDock({
  sessionId,
  messages,
  streaming,
  diffFile,
  onOpenDiff,
  revertedPaths,
  onMarkReverted,
  dismissedSig,
  onAcceptOrDismiss,
  toast,
}) {
  const [undoingAll, setUndoingAll] = useState(false);
  const { files, signature } = useMemo(
    () => (streaming ? { files: [], signature: "" } : extractSessionFileChanges(messages)),
    [messages, streaming]
  );

  if (streaming || files.length === 0) return null;
  if (dismissedSig && dismissedSig === signature) return null;

  const activeFiles = files.filter((f) => !revertedPaths.has(f.path));
  const allReverted = activeFiles.length === 0;

  const handleUndoAll = async () => {
    if (undoingAll || allReverted) return;
    setUndoingAll(true);
    try {
      const res = await api("/api/undo/revert-files", {
        method: "POST",
        body: JSON.stringify({ paths: activeFiles.map((f) => f.path) }),
      });
      if (res?.ok) {
        onMarkReverted(res.reverted || []);
        toast(`Geri alındı: ${(res.reverted || []).length} dosya eski haline döndürüldü.`);
      } else {
        toast((res?.errors && res.errors[0]) || res?.error || "Geri alınacak kayıt bulunamadı.", "err");
      }
    } catch (e) {
      toast(`Geri alma hatası: ${e.message}`, "err");
    } finally {
      setUndoingAll(false);
    }
  };

  return (
    <div
      data-testid="file-changes-dock"
      data-session-id={sessionId || ""}
      className="mb-2 h-10 px-2 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)]/90 backdrop-blur-xl flex items-center justify-between gap-2 shadow-[var(--shadow-card)] overflow-hidden"
    >
      {/* Sol: Tek satır yatay kaydırılabilir dosya rozetleri (çok dosya birikse bile taşmaz) */}
      <div className="flex-1 min-w-0 flex items-center gap-1.5 overflow-x-auto py-0.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
        {files.map((f) => {
          const isReverted = revertedPaths.has(f.path);
          const isSelected = diffFile?.path === f.path;
          return (
            <div
              key={f.path}
              data-testid="changed-file-pill"
              className={`inline-flex items-center rounded-xl border text-[11px] font-mono overflow-hidden shrink-0 transition-all ${
                isSelected
                  ? "border-[var(--info-border)] bg-[var(--info-soft)] text-[var(--info-text)]"
                  : isReverted
                  ? "border-[var(--success-border)] bg-[var(--success-soft)] text-[var(--success-text)] opacity-80 line-through"
                  : "border-[var(--border)] bg-[var(--bg-canvas)] hover:border-[var(--border-strong)] text-[var(--text-primary)]"
              }`}
            >
              <button
                type="button"
                onClick={() => onOpenDiff(f, files, "full")}
                data-testid="changed-file-name-btn"
                title={`${f.path} — dosyanın tamamını sağ panelde aç`}
                className="inline-flex items-center gap-1.5 pl-2 pr-1.5 h-6.5 hover:bg-[var(--bg-hover)] cursor-pointer transition"
              >
                <FileCode2 className="w-3 h-3 text-[var(--info-text)] shrink-0" />
                <span className="font-medium truncate max-w-[140px]">{f.name}</span>
              </button>
              {(f.added > 0 || f.removed > 0) && (
                <button
                  type="button"
                  onClick={() => onOpenDiff(f, files, "diff")}
                  data-testid="changed-file-diff-btn"
                  title="Kırmızı/yeşil satır farklarını sağ panelde aç"
                  className="inline-flex items-center gap-1 px-1.5 h-6.5 border-l border-[var(--border)] hover:bg-[var(--bg-hover)] text-[10.5px] font-semibold tabular cursor-pointer transition"
                >
                  {f.added > 0 && <span className="text-[var(--success-text)]">+{f.added}</span>}
                  {f.removed > 0 && <span className="text-[var(--danger-text)]">-{f.removed}</span>}
                </button>
              )}
            </div>
          );
        })}
      </div>

      {/* Sağ: Sabit tek satır aksiyon grubu */}
      <div className="flex items-center gap-1 pl-2 border-l border-[var(--border)] shrink-0">
        <button
          type="button"
          onClick={() => {
            onAcceptOrDismiss(signature, true);
            toast("Değişiklikler onaylandı.");
          }}
          data-testid="turn-accept-btn"
          title="Değişiklikleri onayla ve bu çubuğu kapat"
          className="h-6.5 px-2 rounded-lg border border-[var(--success-border)] bg-[var(--success-soft)] hover:brightness-110 text-[var(--success-text)] text-[10.5px] font-semibold inline-flex items-center gap-1 cursor-pointer transition"
        >
          <Check className="w-3 h-3" />
          <span>Onayla</span>
        </button>

        <button
          type="button"
          disabled={undoingAll || allReverted}
          onClick={handleUndoAll}
          data-testid="turn-undo-btn"
          title="Değişiklikleri eski haline geri al"
          className={`h-6.5 px-2 rounded-lg border text-[10.5px] font-semibold inline-flex items-center gap-1 cursor-pointer transition ${
            allReverted
              ? "border-[var(--success-border)] bg-[var(--success-soft)] text-[var(--success-text)]"
              : "border-[var(--warning-border)] bg-[var(--warning-soft)] hover:brightness-110 text-[var(--warning-text)]"
          }`}
        >
          {allReverted ? <CheckCircle2 className="w-3 h-3" /> : <Undo2 className="w-3 h-3" />}
          <span>{allReverted ? "Geri Alındı" : undoingAll ? "…" : "Geri Al"}</span>
        </button>

        <button
          type="button"
          onClick={() => onAcceptOrDismiss(signature, false)}
          data-testid="turn-dismiss-btn"
          title="Bu çubuğu kapat"
          className="w-6.5 h-6.5 rounded-lg hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  );
}
