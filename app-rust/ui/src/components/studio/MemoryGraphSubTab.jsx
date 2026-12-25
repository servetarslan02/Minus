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
    <div className="flex-1 min-h-0 flex flex-col gap-3 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] p-4 overflow-hidden">
      <form onSubmit={addEdge} className="grid grid-cols-1 md:grid-cols-4 gap-2 shrink-0">
        <input
          type="text"
          value={newEdge.subject}
          onChange={(e) => setNewEdge((p) => ({ ...p, subject: e.target.value }))}
          placeholder="Özne (ör. Kullanıcı, Proje)"
          className="h-9 px-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--accent-border)]"
        />
        <input
          type="text"
          value={newEdge.predicate}
          onChange={(e) => setNewEdge((p) => ({ ...p, predicate: e.target.value }))}
          placeholder="İlişki (ör. motor, şehir)"
          className="h-9 px-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--accent-border)]"
        />
        <input
          type="text"
          value={newEdge.object}
          onChange={(e) => setNewEdge((p) => ({ ...p, object: e.target.value }))}
          placeholder="Nesne (ör. llama.cpp, Ankara)"
          className="h-9 px-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--accent-border)]"
        />
        <Button type="submit" size="sm" variant="primary">
          <Plus className="w-3.5 h-3.5" /> İlişki Ekle
        </Button>
      </form>

      <div className="flex flex-wrap items-center justify-between gap-2 shrink-0">
        <div className="w-full max-w-xs">
          <SearchInput value={graphQ} onChange={setGraphQ} placeholder="Grafta ara (özne, ilişki, nesne)…" />
        </div>
        {lastExtract?.status === "ok" && (
          <span className="text-[10.5px] font-mono text-[var(--text-muted)]">
            Son çıkarım: +{lastExtract.memories_added} hafıza, +{lastExtract.edges_added} ilişki
          </span>
        )}
      </div>

      {graphMsg && (
        <div className="px-3 py-1.5 rounded-xl bg-[var(--bg-code)] border border-[var(--accent-border)] text-[11.5px] text-[var(--accent-text)] shrink-0">
          {graphMsg}
        </div>
      )}

      <div className="flex-1 min-h-0 overflow-y-auto space-y-2 pr-1">
        {edges.length === 0 ? (
          <EmptyState
            icon={GitBranch}
            title="Bilgi grafı henüz boş"
            desc="Yukarıdan manuel (Özne → İlişki → Nesne) ekleyebilir veya sohbet ettikçe arka plan bulut çıkarımının otomatik doldurmasını bekleyebilirsin."
          />
        ) : (
          edges.map((ed) => {
            const isActive = ed.status === "active";
            return (
              <div
                key={ed.id}
                className={`rounded-xl border px-3.5 py-2.5 flex items-center justify-between gap-3 ${
                  isActive
                    ? "bg-[var(--bg-code)] border-[var(--border-subtle)]"
                    : "bg-[var(--bg-canvas)]/40 border-[var(--border-subtle)] opacity-65"
                }`}
              >
                <div className="min-w-0 flex flex-wrap items-center gap-1.5 text-xs">
                  <span className="font-semibold text-[var(--text-primary)]">{ed.subject}</span>
                  <span className="px-2 py-0.5 rounded-md font-mono text-[10.5px] bg-[var(--accent-soft)] text-[var(--accent-text)] border border-[var(--accent-border)]">
                    {ed.predicate}
                  </span>
                  <span className="text-[var(--text-muted)]">→</span>
                  <span className="font-medium text-[var(--text-primary)]">{ed.object}</span>
                  <Badge tone={isActive ? "success" : "neutral"}>
                    {isActive ? "aktif" : "superseded"}
                  </Badge>
                  {ed.hop === 2 && <Badge tone="info">2-hop</Badge>}
                  <span className="text-[10px] font-mono text-[var(--text-muted)] ml-1">
                    {ed.valid_from}{ed.valid_until ? ` → ${ed.valid_until}` : ""}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => deleteEdge(ed.id)}
                  title="İlişkiyi Sil"
                  className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-soft)] transition cursor-pointer shrink-0"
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
