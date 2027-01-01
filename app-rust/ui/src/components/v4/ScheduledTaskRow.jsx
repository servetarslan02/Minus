import React, { useEffect, useState } from "react";
import { ChevronDown, Play, Trash2 } from "lucide-react";
import { apiOk } from "../../api.js";
import { kindLabel, lastError, nextRun, runLength, runText, when } from "../../utils/scheduledTasks.js";
import { Badge, Button } from "../ui.jsx";

const FIRST_SHOWN = 10;

function RunHistory({ task }) {
  const [runs, setRuns] = useState(null);
  const [error, setError] = useState("");
  const [all, setAll] = useState(false);

  // Görev her başladığında ve bittiğinde yeniden okunur.
  useEffect(() => {
    const request = new AbortController();
    apiOk(`/api/scheduled-tasks/${encodeURIComponent(task.id)}/runs`, { signal: request.signal })
      .then((r) => {
        setRuns(r.runs || []);
        setError("");
      })
      .catch((e) => !request.signal.aborted && setError(e.message));
    return () => request.abort();
  }, [task.id, task.running, task.last_run_ms]);

  if (error) return <div className="text-[11px] text-[var(--danger-text)] break-words">{error}</div>;
  if (!runs) return <div className="text-[11px] text-[var(--text-muted)]">Geçmiş okunuyor…</div>;
  if (!runs.length) return <div className="text-[11px] text-[var(--text-muted)]">Bu görev henüz çalışıp bitmedi.</div>;
  return (
    <div className="space-y-1.5">
      {(all ? runs : runs.slice(0, FIRST_SHOWN)).map((run, i) => (
        <details key={`${run.started_at_ms}-${i}`} open={i === 0} className="rounded-lg border border-[var(--border-subtle)] px-2.5 py-1.5">
          <summary className="cursor-pointer text-[11px] tabular text-[var(--text-secondary)]">
            <span style={{ color: run.ok ? "var(--success-text)" : "var(--danger-text)" }}>{run.ok ? "Başarılı" : "Hata"}</span>
            {` · ${when(run.started_at_ms)} · ${runLength(run)}`}
          </summary>
          <div className="mt-1.5 max-h-48 overflow-y-auto text-[11px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-words">
            {runText(task.action_kind, run)}
          </div>
        </details>
      ))}
      {!all && runs.length > FIRST_SHOWN && (
        <Button size="xs" variant="ghost" onClick={() => setAll(true)}>
          Öncekileri göster ({runs.length - FIRST_SHOWN})
        </Button>
      )}
      {task.action_kind === "prompt" && (
        <div className="text-[10.5px] text-[var(--text-muted)]">Konuşmanın tamamı, görevin adını taşıyan sohbette durur.</div>
      )}
    </div>
  );
}

/** Zamanlanmış görev satırı: sıradaki zaman, "Şimdi Çalıştır" ve çalışma geçmişi. */
export default function ScheduledTaskRow({ task, onToggle, onDelete, onChanged, toast }) {
  const [open, setOpen] = useState(false);
  const [starting, setStarting] = useState(false);
  const failed = lastError(task);
  let detail = "";
  try {
    const payload = JSON.parse(task.payload_json || "{}");
    detail = payload.root || payload.prompt || "";
  } catch {}

  const runNow = async () => {
    setStarting(true);
    try {
      await apiOk(`/api/scheduled-tasks/${encodeURIComponent(task.id)}/run`, { method: "POST" });
      toast?.(task.action_kind === "prompt" ? "Görev başladı. Süren sohbet varsa onu, model kapalıysa açılmasını bekler." : "Görev başladı.");
      setOpen(true);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setStarting(false);
      onChanged?.();
    }
  };

  return (
    <div className="px-3 py-2 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0 flex-1 basis-52">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-[11.5px] font-semibold break-words min-w-0">{task.name}</span>
            <Badge tone="neutral">{task.schedule}</Badge>
            <Badge tone="info">{kindLabel(task.action_kind)}</Badge>
          </div>
          <div className="text-[10.5px] tabular mt-0.5" style={{ color: task.running ? "var(--accent-text)" : "var(--text-muted)" }}>
            {nextRun(task)}
            {!task.running && task.last_run_ms > 0 && ` · Son: ${when(task.last_run_ms)}`}
          </div>
          {failed && <div className="text-[10.5px] text-[var(--danger-text)] break-words mt-0.5">{failed}</div>}
          {detail && <div className="text-[10.5px] text-[var(--text-muted)] truncate mt-0.5" title={detail}>{detail}</div>}
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <Button size="xs" variant="accentSoft" disabled={starting || task.running} onClick={runNow} className="!h-8 !rounded-xl">
            <Play className="w-3.5 h-3.5" /> {task.running ? "Çalışıyor…" : "Şimdi Çalıştır"}
          </Button>
          <Button size="xs" variant="secondary" aria-expanded={open} onClick={() => setOpen(!open)} className="!h-8 !rounded-xl">
            Geçmiş <ChevronDown className={`w-3.5 h-3.5 transition-transform ${open ? "rotate-180" : ""}`} />
          </Button>
          <Button size="xs" variant={task.enabled ? "secondary" : "ghost"} onClick={() => onToggle(task)} className="!h-8 !rounded-xl">
            {task.enabled ? "Duraklat" : "Aktifleştir"}
          </Button>
          <Button size="xs" variant="danger" onClick={() => onDelete(task.id)} className="!h-8 !w-8 !p-0 !rounded-xl" title="Görevi sil">
            <Trash2 className="w-3.5 h-3.5" />
          </Button>
        </div>
      </div>
      {open && (
        <div className="mt-2 pt-2 border-t border-[var(--border-subtle)]">
          <RunHistory task={task} />
        </div>
      )}
    </div>
  );
}
