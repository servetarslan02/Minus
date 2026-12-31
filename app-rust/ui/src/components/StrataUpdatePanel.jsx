import React from "react";
import { AlertTriangle, CheckCircle2, Download, ExternalLink, RefreshCw, X } from "lucide-react";
import { Button } from "./ui.jsx";
import { formatBytes, formatEta, overallPercent } from "../utils/strataUpdate.js";

function ComponentRow({ item, job }) {
  const done = job?.completed_components?.includes(item.component);
  const current = job?.active && !done && job.component === item.component;
  return (
    <div className={`px-3 py-2 min-h-[36px] flex flex-wrap items-center justify-between gap-x-3 gap-y-1 ${current ? "bg-[var(--accent-soft)]/45" : ""}`}>
      <span className="flex items-center gap-1.5 min-w-0 text-[12px] font-medium text-[var(--text-primary)]">
        {done && <CheckCircle2 className="w-3.5 h-3.5 text-[var(--success-text)] shrink-0" />}
        {current && <RefreshCw className="w-3.5 h-3.5 text-[var(--accent-text)] animate-spin shrink-0" />}
        <span className="truncate">{item.title}</span>
      </span>
      <span className="flex items-center gap-2 text-[11px] tabular-nums whitespace-nowrap">
        {item.installed && <span className="font-mono text-[var(--text-secondary)]">{item.installed} →</span>}
        <span className="font-mono font-semibold text-[var(--accent-text)]">{item.offered}</span>
        <span className="text-[var(--text-muted)]">{formatBytes(item.download_bytes)}</span>
      </span>
    </div>
  );
}

function JobProgress({ job, items }) {
  const percent = overallPercent(job, items);
  const downloading = job.phase === "download" && job.total_bytes > 0;
  return (
    <div className="space-y-1.5" role="status">
      <div className="flex items-center justify-between gap-2 text-[11.5px]">
        <span className="text-[var(--text-primary)] font-medium truncate" title={job.detail || undefined}>{job.message}</span>
        {percent !== null && <span className="tabular-nums text-[var(--accent-text)] font-semibold shrink-0">%{percent}</span>}
      </div>
      <div
        className="h-1.5 rounded-full bg-[var(--bg-hover)] overflow-hidden"
        role="progressbar"
        aria-label="Güncelleme ilerlemesi"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent ?? undefined}
      >
        <div
          className={`h-full rounded-full bg-[var(--accent)] transition-all duration-300 ${percent === null ? "w-1/3 animate-pulse" : ""}`}
          style={percent === null ? undefined : { width: `${percent}%` }}
        />
      </div>
      <div className="min-h-[16px] flex items-center justify-between gap-2 text-[11px] tabular-nums text-[var(--text-muted)]">
        {downloading && (
          <>
            <span>{formatBytes(job.done_bytes)} / {formatBytes(job.total_bytes)}</span>
            <span>{[job.bytes_per_second > 0 && `${formatBytes(job.bytes_per_second)}/sn`, formatEta(job.eta_seconds)].filter(Boolean).join(" · ")}</span>
          </>
        )}
      </div>
    </div>
  );
}

function JobFailure({ job }) {
  const tone = job.cancelled ? "border-[var(--border-subtle)] text-[var(--text-secondary)]" : "border-[var(--danger-border)] bg-[var(--danger-soft)] text-[var(--danger-text)]";
  return (
    <div role="alert" className={`rounded-xl border px-3 py-2 text-[11.5px] leading-snug ${tone}`}>
      <div className="flex items-start gap-1.5">
        {!job.cancelled && <AlertTriangle className="w-3.5 h-3.5 mt-px shrink-0" />}
        <span>{job.message}</span>
      </div>
      {job.model_restarted === false && <div className="mt-1">Model yeniden açılamadı; Ayarlar'dan başlat.</div>}
      {job.detail && <div className="mt-1 text-[11px] text-[var(--text-muted)] break-words line-clamp-3" title={job.detail}>{job.detail}</div>}
    </div>
  );
}

function ReleaseNotes({ info }) {
  const notes = info.release_notes || [];
  const link = String(info.release_url || "").startsWith("https://github.com/") ? info.release_url : "";
  if (!notes.length && !link) return null;
  return (
    <div className="space-y-1 text-[11.5px]">
      {notes.length > 0 && (
        <ul className="space-y-0.5 text-[var(--text-secondary)] leading-snug list-disc pl-4" lang="en">
          {notes.map((line) => (
            <li key={line} className="[@media(max-height:640px)]:truncate">{line}</li>
          ))}
        </ul>
      )}
      {link && (
        <a href={link} target="_blank" rel="noopener noreferrer" className="inline-flex items-center gap-1 text-[11px] font-medium text-[var(--accent-text)] hover:underline">
          {info.release_tag ? `${info.release_tag} notlarının tümü` : "Notların tümü"} <ExternalLink className="w-3 h-3" />
        </a>
      )}
    </div>
  );
}

/** Köşedeki güncelleme kartının içeriği. */
export default function StrataUpdatePanel({ strata }) {
  const { info, job, active } = strata;
  const items = info?.items || [];
  const total = items.reduce((sum, item) => sum + (Number(item.download_bytes) || 0), 0);

  return (
    <div>
      <div className="px-4 py-2.5 flex items-center justify-between gap-2 border-b border-[var(--border-subtle)]">
        <span className="flex items-center gap-2 min-w-0 text-[12.5px] font-semibold text-[var(--text-primary)]">
          <Download className="w-4 h-4 text-[var(--accent-text)] shrink-0" />
          <span className="truncate">Strata güncellemesi</span>
        </span>
        {!active && (
          <button
            type="button"
            onClick={strata.dismiss}
            aria-label="Kapat"
            className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
          >
            <X className="w-4 h-4" />
          </button>
        )}
      </div>

      <div className="px-4 py-3 space-y-3">
        {items.length > 0 && (
          <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/65 overflow-hidden divide-y divide-[var(--border-subtle)]/70">
            {items.map((item) => (
              <ComponentRow key={item.component} item={item} job={job} />
            ))}
          </div>
        )}
        {active && <JobProgress job={job} items={items} />}
        {job && !active && !job.ok && <JobFailure job={job} />}
        {!job && (
          <>
            <ReleaseNotes info={info} />
            <p className="text-[11px] text-[var(--text-muted)]">Çalışan model kapanır, bitince yeniden açılır.</p>
          </>
        )}

        {(!active || job.can_cancel) && (
          <div className="flex items-center justify-end gap-2">
            <Button size="sm" variant="ghost" onClick={active ? strata.cancel : strata.dismiss}>
              {active ? "İndirmeyi durdur" : "Sonra"}
            </Button>
            {!active && (
              <Button size="sm" variant="primary" onClick={strata.update}>
                {job ? "Yeniden dene" : `Güncelle · ${formatBytes(total)}`}
              </Button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
