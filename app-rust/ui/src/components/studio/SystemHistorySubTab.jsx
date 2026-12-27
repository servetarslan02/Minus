import React from "react";
import { Undo2, RotateCcw, FolderArchive, Trash2 } from "lucide-react";
import { Badge, Button } from "../ui.jsx";
import { EmptyState } from "./StudioPrimitives.jsx";

export default function SystemHistorySubTab({
  fileHist,
  snapshotCount,
  histMsg,
  cacheStats,
  scanRetention,
  previewCompact,
  loadFileHist,
  runAutoClean,
  backupAll,
  loadCacheStats,
  clearToolCache,
  undoFile,
}) {
  return (
    <div className="flex-1 min-h-0 flex flex-col rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
      <div className="min-h-[52px] px-4 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex flex-wrap items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2.5 min-w-0">
          <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
            <Undo2 className="w-4 h-4 text-[var(--accent-text)]" />
          </span>
          <span className="text-xs font-semibold text-[var(--text-primary)] truncate">
            Dosya Değişiklik Geçmişi (FileHistory Undo)
          </span>
          <Badge tone="neutral" className="tabular shrink-0">
            {fileHist.length} dosya · {snapshotCount} sürüm
          </Badge>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          <Button size="xs" variant="secondary" onClick={scanRetention} className="!h-8 !rounded-xl">
            Eski Oturumları Tara (15g+)
          </Button>
          <Button size="xs" variant="secondary" onClick={previewCompact} className="!h-8 !rounded-xl">
            Sıkıştırma Önizleme
          </Button>
          <Button size="xs" variant="secondary" onClick={loadFileHist} className="!h-8 !rounded-xl">
            <RotateCcw className="w-3.5 h-3.5" /> Yenile
          </Button>
          <Button size="xs" variant="secondary" onClick={runAutoClean} className="!h-8 !rounded-xl">
            Oto Bakım & Temizlik
          </Button>
          <Button size="xs" variant="primary" onClick={backupAll} className="!h-8 !rounded-xl">
            <FolderArchive className="w-3.5 h-3.5" /> Tam Yedek Al
          </Button>
        </div>
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-4 space-y-4">
        {histMsg && (
          <div className="px-4 py-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--accent-border)] text-xs font-mono text-[var(--accent-text)] break-all">
            {histMsg}
          </div>
        )}

        <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-canvas)]/45 overflow-hidden">
          <div className="min-h-[48px] px-4 py-2 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 min-w-0">
              <span className="text-xs font-semibold text-[var(--text-primary)]">
                Araç Önbelleği (L1 + Semantik L2 Tool Cache)
              </span>
              <Badge tone="info" className="tabular">{cacheStats?.hit_rate_pct ?? 0}% isabet</Badge>
            </div>
            <div className="flex items-center gap-2">
              <Button size="xs" variant="secondary" onClick={loadCacheStats} className="!h-8 !rounded-xl">
                <RotateCcw className="w-3.5 h-3.5" /> Yenile
              </Button>
              <Button size="xs" variant="danger" onClick={clearToolCache} className="!h-8 !rounded-xl">
                <Trash2 className="w-3.5 h-3.5" /> Önbelleği Temizle
              </Button>
            </div>
          </div>
          <div className="p-4 grid grid-cols-2 sm:grid-cols-4 gap-3 text-xs">
            <div className="rounded-xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3.5 py-2.5">
              <div className="text-[10.5px] text-[var(--text-muted)]">Aktif Kayıt</div>
              <div className="text-base font-bold tabular text-[var(--text-primary)] mt-0.5">
                {cacheStats?.entries ?? 0}
              </div>
            </div>
            <div className="rounded-xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3.5 py-2.5">
              <div className="text-[10.5px] text-[var(--text-muted)]">İsabet (Hit)</div>
              <div className="text-base font-bold tabular text-[var(--success-text)] mt-0.5">
                {cacheStats?.hits ?? 0}
              </div>
            </div>
            <div className="rounded-xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3.5 py-2.5">
              <div className="text-[10.5px] text-[var(--text-muted)]">Semantik Hit</div>
              <div className="text-base font-bold tabular text-[var(--info-text)] mt-0.5">
                {cacheStats?.semantic_hits ?? 0}
              </div>
            </div>
            <div className="rounded-xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3.5 py-2.5">
              <div className="text-[10.5px] text-[var(--text-muted)]">Miss</div>
              <div className="text-base font-bold tabular text-[var(--text-secondary)] mt-0.5">
                {cacheStats?.misses ?? 0}
              </div>
            </div>
          </div>
        </div>

        {fileHist.length === 0 ? (
          <EmptyState
            icon={Undo2}
            title="Henüz düzenleme anlık görüntüsü yok"
            desc="/api/file üzerinden bir dosya kaydedildiğinde önceki sürüm otomatik olarak burada yedeklenir ve tek tıkla geri alınabilir."
          />
        ) : (
          <div className="space-y-2">
            {fileHist.map((it) => (
              <div
                key={it.path}
                className="flex items-center justify-between gap-3 px-4 py-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] hover:border-[var(--border)] transition"
              >
                <div className="min-w-0">
                  <div className="font-mono text-xs truncate text-[var(--text-primary)]">{it.path}</div>
                  <div className="text-[10.5px] font-mono tabular text-[var(--text-muted)] mt-0.5">
                    {it.count} sürüm kayıtlı
                  </div>
                </div>
                <Button
                  size="xs"
                  variant="secondary"
                  onClick={() => undoFile(it.path)}
                  className="!h-8 !rounded-xl shrink-0"
                >
                  <Undo2 className="w-3.5 h-3.5" /> Geri Al
                </Button>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
