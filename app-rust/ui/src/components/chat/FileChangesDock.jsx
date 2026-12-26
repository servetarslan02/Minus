import React, { useMemo, useState } from "react";
import { FileCode2, Undo2, CheckCircle2, Eye } from "lucide-react";
import { api } from "../../api.js";

const FILE_MUTATION_TOOLS = new Set(["dosya_duzenle", "dosya_yaz", "edit_file", "write_file"]);

export function extractSessionFileChanges(messages) {
  const map = new Map();
  // En son asistan mesajlarından dosya değişikliklerini topla
  for (const m of messages || []) {
    if (m?.role !== "assistant") continue;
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
      const name = p.split(/[\\/]/).pop() || p;
      let added = 0;
      let removed = 0;
      let toolDiff = "";
      if (typeof b.result === "string" && b.result.includes("```diff\n")) {
        const idx = b.result.indexOf("```diff\n");
        const rest = b.result.slice(idx + 8);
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
  }
  return Array.from(map.values());
}

export default function FileChangesDock({
  messages,
  streaming,
  diffFile,
  onOpenDiff,
  revertedPaths,
  onMarkReverted,
  toast,
}) {
  const [undoingAll, setUndoingAll] = useState(false);
  const files = useMemo(() => extractSessionFileChanges(messages), [messages]);

  if (streaming || files.length === 0) return null;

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
      className="mb-2 px-3 py-2 rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-surface)]/85 backdrop-blur-md flex flex-wrap items-center justify-between gap-2 shadow-sm"
    >
      <div className="flex flex-wrap items-center gap-1.5 min-w-0">
        {files.map((f) => {
          const isReverted = revertedPaths.has(f.path);
          const isSelected = diffFile?.path === f.path;
          return (
            <button
              key={f.path}
              type="button"
              onClick={() => onOpenDiff(f, files)}
              data-testid="changed-file-pill"
              title={`${f.path} — değişiklikleri sağ panelde incele`}
              className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-xl border text-[11.5px] font-mono transition cursor-pointer ${
                isSelected
                  ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--text-primary)]"
                  : isReverted
                  ? "border-emerald-500/25 bg-emerald-500/10 text-emerald-300/80 line-through"
                  : "border-[var(--border-subtle)] bg-[var(--bg-canvas)]/75 hover:border-[var(--accent-border)] hover:bg-[var(--bg-hover)] text-[var(--text-primary)]"
              }`}
            >
              <FileCode2 className="w-3.5 h-3.5 text-[var(--accent-text)] shrink-0" />
              <span className="font-semibold truncate max-w-[180px]">{f.name}</span>
              {(f.added > 0 || f.removed > 0) && (
                <span className="inline-flex items-center gap-1 text-[10.5px]">
                  {f.added > 0 && <span className="text-emerald-400">+{f.added}</span>}
                  {f.removed > 0 && <span className="text-rose-400">-{f.removed}</span>}
                </span>
              )}
              <Eye className="w-3 h-3 opacity-55 shrink-0" />
            </button>
          );
        })}
      </div>

      <button
        type="button"
        disabled={undoingAll || allReverted}
        onClick={handleUndoAll}
        data-testid="turn-undo-btn"
        className={`px-2.5 py-1 rounded-xl border text-[11px] font-semibold inline-flex items-center gap-1.5 cursor-pointer transition shrink-0 ${
          allReverted
            ? "border-emerald-500/35 bg-emerald-500/15 text-emerald-300"
            : "border-amber-500/35 bg-amber-500/15 hover:bg-amber-500/25 text-amber-200"
        }`}
      >
        {allReverted ? <CheckCircle2 className="w-3.5 h-3.5" /> : <Undo2 className="w-3.5 h-3.5" />}
        <span>{allReverted ? "Geri Alındı" : undoingAll ? "Geri Alınıyor…" : "Geri Al (Undo)"}</span>
      </button>
    </div>
  );
}
