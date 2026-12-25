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
    <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] p-4 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Undo2 className="w-4 h-4 text-[var(--accent-text)]" />
          <span className="text-xs font-semibold">Dosya Değişiklik Geçmişi (FileHistory Undo)</span>
          <Badge tone="neutral">{fileHist.length} dosya · {snapshotCount} sürüm</Badge>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          <Button size="xs" variant="secondary" onClick={scanRetention}>
            Eski Oturumları Tara (15g+)
          </Button>
          <Button size="xs" variant="secondary" onClick={previewCompact}>
            Sıkıştırma Önizleme
          </Button>
          <Button size="xs" variant="secondary" onClick={loadFileHist}>
            <RotateCcw className="w-3 h-3" /> Yenile
          </Button>
          <Button size="xs" variant="secondary" onClick={runAutoClean}>
            Oto Bakım & Temizlik
          </Button>
          <Button size="xs" variant="primary" onClick={backupAll}>
            <FolderArchive className="w-3 h-3" /> Tam Yedek Al
          </Button>
        </div>
      </div>
      {histMsg && (
        <div className="px-3 py-2 rounded-xl bg-[var(--bg-code)] border border-[var(--accent-border)] text-xs font-mono text-[var(--accent-text)] break-all">
          {histMsg}
        </div>
      )}
      <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-code)]/60 p-3.5 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <span className="text-xs font-semibold text-[var(--text-primary)]">
              Araç Önbelleği (L1 + Semantik L2 Tool Cache)
            </span>
            <Badge tone="info">{cacheStats?.hit_rate_pct ?? 0}% isabet</Badge>
          </div>
          <div className="flex items-center gap-1.5">
            <Button size="xs" variant="secondary" onClick={loadCacheStats}>
              <RotateCcw className="w-3 h-3" /> Yenile
            </Button>
            <Button size="xs" variant="danger" onClick={clearToolCache}>
              <Trash2 className="w-3 h-3" /> Önbelleği Temizle
            </Button>
          </div>
        </div>
        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
          <div className="rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3 py-2">
            <div className="text-[10px] text-[var(--text-muted)]">Aktif Kayıt</div>
            <div className="font-semibold tabular-nums">{cacheStats?.entries ?? 0}</div>
          </div>
          <div className="rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3 py-2">
            <div className="text-[10px] text-[var(--text-muted)]">İsabet (Hit)</div>
            <div className="font-semibold tabular-nums text-[var(--success-text)]">{cacheStats?.hits ?? 0}</div>
          </div>
          <div className="rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3 py-2">
            <div className="text-[10px] text-[var(--text-muted)]">Semantik Hit</div>
            <div className="font-semibold tabular-nums text-[var(--info-text)]">{cacheStats?.semantic_hits ?? 0}</div>
          </div>
          <div className="rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3 py-2">
            <div className="text-[10px] text-[var(--text-muted)]">Miss</div>
            <div className="font-semibold tabular-nums text-[var(--text-secondary)]">{cacheStats?.misses ?? 0}</div>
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
        <div className="space-y-1.5">
          {fileHist.map((it) => (
            <div
              key={it.path}
              className="flex items-center justify-between gap-3 px-3 py-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]"
            >
              <div className="min-w-0">
                <div className="font-mono text-xs truncate text-[var(--text-primary)]">{it.path}</div>
                <div className="text-[10.5px] font-mono text-[var(--text-muted)]">
                  {it.count} sürüm kayıtlı
                </div>
              </div>
              <Button size="xs" variant="secondary" onClick={() => undoFile(it.path)}>
                <Undo2 className="w-3 h-3" /> Geri Al
              </Button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
