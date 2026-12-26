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
      if (b.args) {
        try {
          const parsed = typeof b.args === "string" ? JSON.parse(b.args) : b.args;
          p = String(parsed?.dosya || parsed?.path || parsed?.file_path || "").trim();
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
      }
      const prev = map.get(p);
      map.set(p, {
        path: p,
        name,
        added: (prev?.added || 0) + added,
        removed: (prev?.removed || 0) + removed,
        toolDiff: toolDiff || prev?.toolDiff || "",
      });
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
      className="mb-2 h-10 px-2 rounded-2xl border border-white/[0.08] bg-[var(--bg-surface)]/75 backdrop-blur-xl flex items-center justify-between gap-2 shadow-[0_6px_24px_-8px_rgba(0,0,0,0.45)] overflow-hidden"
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
                  ? "border-sky-400/50 bg-sky-500/[0.14] text-sky-100 shadow-[0_0_0_1px_rgba(56,189,248,0.2)]"
                  : isReverted
                  ? "border-emerald-500/20 bg-emerald-500/[0.08] text-emerald-300/75 line-through"
                  : "border-white/[0.08] bg-white/[0.03] hover:border-white/[0.16] text-[var(--text-primary)]"
              }`}
            >
              <button
                type="button"
                onClick={() => onOpenDiff(f, files, "full")}
                data-testid="changed-file-name-btn"
                title={`${f.path} — dosyanın tamamını sağ panelde aç`}
                className="inline-flex items-center gap-1.5 pl-2 pr-1.5 h-6.5 hover:bg-white/[0.06] cursor-pointer transition"
              >
                <FileCode2 className="w-3 h-3 text-sky-400 shrink-0" />
                <span className="font-medium truncate max-w-[140px]">{f.name}</span>
              </button>
              {(f.added > 0 || f.removed > 0) && (
                <button
                  type="button"
                  onClick={() => onOpenDiff(f, files, "diff")}
                  data-testid="changed-file-diff-btn"
                  title="Kırmızı/yeşil satır farklarını sağ panelde aç"
                  className="inline-flex items-center gap-1 px-1.5 h-6.5 border-l border-white/[0.08] hover:bg-white/[0.09] text-[10.5px] font-semibold cursor-pointer transition"
                >
                  {f.added > 0 && <span className="text-emerald-400">+{f.added}</span>}
                  {f.removed > 0 && <span className="text-rose-400">-{f.removed}</span>}
                </button>
              )}
            </div>
          );
        })}
      </div>

      {/* Sağ: Sabit tek satır aksiyon grubu */}
      <div className="flex items-center gap-1 pl-2 border-l border-white/[0.08] shrink-0">
        <button
          type="button"
          onClick={() => {
            onAcceptOrDismiss(signature, true);
            toast("Değişiklikler onaylandı.");
          }}
          data-testid="turn-accept-btn"
          title="Değişiklikleri onayla ve bu çubuğu kapat"
          className="h-6.5 px-2 rounded-lg border border-emerald-400/30 bg-emerald-500/[0.12] hover:bg-emerald-500/[0.22] text-emerald-300 text-[10.5px] font-semibold inline-flex items-center gap-1 cursor-pointer transition"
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
              ? "border-emerald-400/25 bg-emerald-500/[0.12] text-emerald-300"
              : "border-amber-400/30 bg-amber-500/[0.12] hover:bg-amber-500/[0.22] text-amber-200"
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
          className="w-6.5 h-6.5 rounded-lg hover:bg-white/[0.08] text-[var(--text-muted)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  );
}
