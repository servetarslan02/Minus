import React, { useEffect, useState } from "react";
import { History, Trash2 } from "lucide-react";
import { apiOk } from "../../../api.js";
import { kindLabel, lastError, nextRun, runLength, runText, when } from "../../../utils/features/scheduledTasks.js";
import { cronText } from "../../../utils/features/cron.js";
import { Button } from "../../common/ui.jsx";
import { ToggleSwitch } from "../common/SettingControls.jsx";
import { IconButton, Nothing, Row, Tag } from "../common/StudioPrimitives.jsx";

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

  if (error) return <p className="st-note is-bad">{error}</p>;
  if (!runs) return <Nothing>Geçmiş okunuyor…</Nothing>;
  if (!runs.length) return <Nothing>Bu görev henüz çalışıp bitmedi.</Nothing>;
  return (
    <div className="flex flex-col gap-1.5">
      {(all ? runs : runs.slice(0, FIRST_SHOWN)).map((run, i) => (
        <details key={`${run.started_at_ms}-${i}`} open={i === 0} className="st-note">
          <summary className="cursor-pointer tabular"><Tag tone={run.ok ? "on" : "bad"}>{run.ok ? "Başarılı" : "Hata"}</Tag>{`  ${when(run.started_at_ms)}, ${runLength(run)} sürdü`}</summary>
          <p className="mt-2 max-h-64 overflow-y-auto whitespace-pre-wrap break-words">{runText(task.action_kind, run)}</p>
        </details>
      ))}
      {!all && runs.length > FIRST_SHOWN && <Button size="sm" variant="ghost" onClick={() => setAll(true)}>Öncekileri göster ({runs.length - FIRST_SHOWN})</Button>}
      {task.action_kind === "prompt" && <p className="text-[12.5px] text-[var(--text-muted)]">Konuşmanın tamamı, görevin adını taşıyan sohbette durur.</p>}
    </div>
  );
}

/** Zamanlanmış görev satırı: sıradaki zaman, şimdi çalıştır ve çalışma geçmişi. */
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
    <div>
      <Row
        title={task.name}
        desc={detail && <span className="line-clamp-2" title={detail}>{detail}</span>}
        meta={[kindLabel(task.action_kind), cronText(task.schedule), nextRun(task), !task.running && task.last_run_ms > 0 && `Son: ${when(task.last_run_ms)}`].filter(Boolean).join(",  ")}
        right={
          <>
            {task.running ? <Tag tone="warn">Çalışıyor</Tag> : <Button size="sm" variant="secondary" disabled={starting} onClick={runNow}>Şimdi çalıştır</Button>}
            <ToggleSwitch label={`${task.name}: açık`} labelOn="" labelOff="" checked={task.enabled} onChange={() => onToggle(task)} />
            <IconButton icon={History} label="Çalışma geçmişi" aria-expanded={open} onClick={() => setOpen(!open)} />
            <IconButton danger icon={Trash2} label="Görevi sil" onClick={() => onDelete(task.id)} />
          </>
        }
      />
      {failed && <p className="-mt-2 mb-3 text-[13px] text-[var(--danger-text)] break-words">{failed}</p>}
      {open && <div className="pb-4"><RunHistory task={task} /></div>}
    </div>
  );
}
