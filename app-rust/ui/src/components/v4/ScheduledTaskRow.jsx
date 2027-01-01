import React, { useEffect, useState } from "react";
import { Trash2 } from "lucide-react";
import { apiOk } from "../../api.js";
import { kindLabel, lastError, nextRun, runLength, runText, when } from "../../utils/scheduledTasks.js";
import { cronText } from "../../utils/cron.js";
import { Button } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { Row, Switch } from "../settings/kit.jsx";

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
export default function ScheduledTaskRow({ task, busy, onToggle, onDelete, onChanged, toast }) {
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

  const info = [cronText(task.schedule), kindLabel(task.action_kind), nextRun(task), !task.running && task.last_run_ms > 0 && `Son: ${when(task.last_run_ms)}`, detail];
  return (
    <>
      <Row title={task.name} desc={info.filter(Boolean).join(". ")}>
        {failed && <span className="set-tag" data-tone="bad" title={failed}>Son çalışma başarısız</span>}
        <Button disabled={starting || task.running} onClick={runNow}>{task.running ? "Çalışıyor" : "Şimdi çalıştır"}</Button>
        <Button variant="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>Geçmiş</Button>
        <PanelButton icon={Trash2} label={`${task.name} görevini sil`} danger onClick={() => onDelete(task.id)} />
        <Switch label={`${task.name} açık`} checked={task.enabled} disabled={busy} onChange={() => onToggle(task)} />
      </Row>
      {failed && <p className="set-note break-words pb-2">{failed}</p>}
      {open && <div className="pb-3"><RunHistory task={task} /></div>}
    </>
  );
}
