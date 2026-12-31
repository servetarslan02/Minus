import React from "react";
import { Plus, Trash2, GitBranch } from "lucide-react";
import { Badge, Button } from "../ui.jsx";
import { EmptyState, SearchInput } from "./StudioPrimitives.jsx";

export default function MemoryGraphSubTab({
  edges,
  newEdge,
  setNewEdge,
  addEdge,
  deleteEdge,
  graphQ,
  setGraphQ,
  lastExtract,
  graphMsg,
}) {
  return (
    <div className="flex-1 min-h-0 flex flex-col rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
      <div className="min-h-[52px] px-4 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex flex-wrap items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2.5 min-w-0">
          <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
            <GitBranch className="w-4 h-4 text-[var(--accent-text)]" />
          </span>
          <span className="text-xs font-semibold text-[var(--text-primary)] truncate">
            Bilgi Grafı (İlişki Ağı)
          </span>
          <Badge tone="neutral" className="tabular shrink-0">{edges.length} ilişki</Badge>
        </div>
        {lastExtract?.status === "error" && (
          <span className="text-[10.5px] text-[var(--danger-text)] truncate max-w-[420px]" title={lastExtract.reason}>
            Son çıkarım yapılamadı: {lastExtract.reason}
          </span>
        )}
        {lastExtract?.status === "ok" && (
          <span className="text-[10.5px] font-mono tabular text-[var(--text-muted)]">
            Son çıkarım: +{lastExtract.memories_added} hafıza, +{lastExtract.edges_added} ilişki
          </span>
        )}
      </div>

      <div className="p-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/25 space-y-3 shrink-0">
        <form onSubmit={addEdge} className="grid grid-cols-1 @xl:grid-cols-12 gap-2.5">
          <input
            type="text"
            value={newEdge.subject}
            onChange={(e) => setNewEdge((p) => ({ ...p, subject: e.target.value }))}
            placeholder="Özne (ör. Kullanıcı, Proje)"
            className="@xl:col-span-3 h-9 px-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--accent-border)]"
          />
          <input
            type="text"
            value={newEdge.predicate}
            onChange={(e) => setNewEdge((p) => ({ ...p, predicate: e.target.value }))}
            placeholder="İlişki (ör. motor, şehir)"
            className="@xl:col-span-3 h-9 px-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--accent-border)]"
          />
          <input
            type="text"
            value={newEdge.object}
            onChange={(e) => setNewEdge((p) => ({ ...p, object: e.target.value }))}
            placeholder="Nesne (ör. llama.cpp, Ankara)"
            className="@xl:col-span-3 h-9 px-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--accent-border)]"
          />
          <Button type="submit" size="sm" variant="primary" className="@xl:col-span-3 !h-9 !rounded-xl">
            <Plus className="w-3.5 h-3.5" /> İlişki Ekle
          </Button>
        </form>

        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="w-full max-w-sm">
            <SearchInput value={graphQ} onChange={setGraphQ} placeholder="Grafta ara (özne, ilişki, nesne)…" />
          </div>
          {graphMsg && (
            <div className="px-3 py-1.5 rounded-xl bg-[var(--bg-code)] border border-[var(--accent-border)] text-[11.5px] text-[var(--accent-text)]">
              {graphMsg}
            </div>
          )}
        </div>
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-4 space-y-2">
        {edges.length === 0 ? (
          <EmptyState
            icon={GitBranch}
            title="Bilgi grafı henüz boş"
            desc="Yukarıdan el ile bilgi bağlantısı ekleyebilir ya da sohbet ettikçe asistanın otomatik öğrenmesini bekleyebilirsin."
          />
        ) : (
          edges.map((ed) => {
            const isActive = ed.status === "active";
            return (
              <div
                key={ed.id}
                className={`rounded-xl border px-4 py-3 flex items-center justify-between gap-3 transition ${
                  isActive
                    ? "bg-[var(--bg-code)] border-[var(--border)] hover:border-[var(--border-strong)]"
                    : "bg-[var(--bg-canvas)]/40 border-[var(--border-subtle)] opacity-65"
                }`}
              >
                <div className="min-w-0 flex flex-wrap items-center gap-2 text-xs">
                  <span className="font-semibold text-[var(--text-primary)]">{ed.subject}</span>
                  <span className="px-2 py-0.5 rounded-md font-mono text-[10.5px] bg-[var(--accent-soft)] text-[var(--accent-text)] border border-[var(--accent-border)]">
                    {ed.predicate}
                  </span>
                  <span className="text-[var(--text-muted)]">→</span>
                  <span className="font-medium text-[var(--text-primary)]">{ed.object}</span>
                  <Badge tone={isActive ? "success" : "neutral"}>
                    {isActive ? "aktif" : "güncellendi"}
                  </Badge>
                  {ed.hop === 2 && <Badge tone="info">dolaylı</Badge>}
                  <span className="text-[10.5px] font-mono tabular text-[var(--text-muted)] ml-1">
                    {ed.valid_from}{ed.valid_until ? ` → ${ed.valid_until}` : ""}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => deleteEdge(ed.id)}
                  title="İlişkiyi Sil"
                  className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-soft)] transition cursor-pointer shrink-0"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
