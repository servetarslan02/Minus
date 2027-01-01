import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlertCircle, Check, CheckCircle2, ChevronRight, Circle, Loader2, Lock, Play, RefreshCw, Square, Trash2 } from "lucide-react";
import { api } from "../../api.js";
import { formatDuration, summarizeToolGroup } from "../../utils/chatHelpers.js";
import { newestFirst, shortDir } from "../../utils/fileChanges.js";
import { backgroundTasks, currentWork, describeTool, readableOutput, toolCall } from "../../utils/toolActivity.js";
import FileChangeMark from "../FileChangeMark.jsx";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import { Button } from "../ui.jsx";
import { LiveElapsed } from "./ChatWidgets.jsx";
import { Counts } from "./ToolActivity.jsx";

const FILES_SHOWN = 8;
const RESUMABLE = new Set(["running", "cancelled", "interrupted", "error"]);
const todoState = (t) => String(t?.durum || "bekliyor").toLowerCase();

function Section({ title, count, open, onToggle, testId, children }) {
  return (
    <section className="overview-section">
      <h3>
        {onToggle ? (
          <button type="button" data-testid={testId} aria-expanded={open} onClick={onToggle}>
            <span>{title}</span>
            {count !== undefined && <span className="tabular text-[var(--text-muted)] font-normal">{count}</span>}
            <ChevronRight className={`w-3.5 h-3.5 ml-auto text-[var(--text-muted)] transition-transform ${open ? "rotate-90" : ""}`} aria-hidden="true" />
          </button>
        ) : (
          <span>{title}</span>
        )}
      </h3>
      {(open || !onToggle) && children}
    </section>
  );
}

function PlanRow({ item, todos, activeId }) {
  const state = todoState(item);
  const done = state === "bitti";
  const failed = state === "hatali" || state === "failed";
  const waiting = done || failed ? [] : (item.depends_on || []).filter((id) => !todos.some((t) => t.id === id && todoState(t) === "bitti"));
  const running = !done && !failed && !waiting.length && item.id === activeId;
  const Icon = done ? CheckCircle2 : failed ? AlertCircle : waiting.length ? Lock : running ? Loader2 : Circle;
  const hint = failed && item.error ? `Hata: ${item.error}` : waiting.length ? `Önce bitmesi gereken: ${waiting.join(", ")}` : undefined;
  return (
    <li data-todo-status={failed ? "failed" : waiting.length ? "locked" : state} title={hint} className={`overview-row items-start ${waiting.length ? "opacity-60" : ""}`}>
      <Icon className={`w-3.5 h-3.5 mt-[3px] shrink-0 ${done ? "text-[var(--live)]" : failed ? "text-[var(--danger)]" : running ? "text-[var(--live)] animate-spin" : "text-[var(--text-muted)]"}`} aria-hidden="true" />
      <span className={`flex-1 min-w-0 break-words ${done ? "text-[var(--text-muted)] line-through" : failed ? "text-[var(--danger-text)]" : running ? "text-[var(--text-primary)]" : ""}`}>{item.aciklama}</span>
    </li>
  );
}

export default function OverviewPanel({
  hidden = false, sessionId, messages = [], todos = [], streaming = false, fileSummary = { files: [], signature: "", totalMutations: 0 },
  goalSummary = "", goalConstraints = [], latestCheckpoint = null, onResumeCheckpoint, onOpenReview, onClearTodos, onAcceptAllChanges, toast,
}) {
  const [planOpen, setPlanOpen] = useState(todos.length > 0);
  const [goalOpen, setGoalOpen] = useState(false);
  const [allFiles, setAllFiles] = useState(false);
  const [serverTasks, setServerTasks] = useState(null);

  const loadTasks = useCallback(() => api("/api/tool-tasks").then(setServerTasks, () => {}), []);
  const jobs = useMemo(() => backgroundTasks(serverTasks, messages), [serverTasks, messages]);
  const jobRunning = jobs.some((j) => j.running);
  useEffect(() => {
    if (hidden) return undefined;
    loadTasks();
    const timer = setInterval(loadTasks, streaming || jobRunning ? 3000 : 10000);
    return () => clearInterval(timer);
  }, [hidden, streaming, jobRunning, sessionId, loadTasks]);

  // İlk plan geldiğinde açılır; kullanıcı kapattıysa yeniden açılmaz.
  const planSize = useRef(todos.length);
  useEffect(() => {
    if (!planSize.current && todos.length) setPlanOpen(true);
    planSize.current = todos.length;
  }, [todos.length]);

  const files = useMemo(() => newestFirst(fileSummary.files), [fileSummary.files]);
  const work = useMemo(() => currentWork(messages, streaming), [messages, streaming]);
  const lastTurn = useMemo(() => {
    const last = messages.findLast?.((m) => m.role === "assistant");
    if (!last || streaming) return null;
    const tools = (last.blocks || []).filter((b) => b.type === "tool");
    return tools.length ? { ...summarizeToolGroup(tools.map((block) => ({ block }))), ms: last.meta?.durMs, failed: tools.filter((b) => b.isError) } : null;
  }, [messages, streaming]);

  if (hidden) return null;
  const doneTodos = todos.filter((t) => todoState(t) === "bitti").length;
  const activeTodo = todos.find((t) => todoState(t) === "devam") || (streaming ? todos.find((t) => !["bitti", "hatali", "failed"].includes(todoState(t))) : null);
  const total = files.reduce((n, f) => ({ added: n.added + f.added, removed: n.removed + f.removed }), { added: 0, removed: 0 });
  const resumable = !streaming && onResumeCheckpoint && RESUMABLE.has(String(latestCheckpoint?.status || "").toLowerCase());
  const menu = [
    { id: "refresh", label: "Görevleri yenile", icon: RefreshCw, onSelect: loadTasks },
    files.length > 0 && onAcceptAllChanges && { id: "accept", label: "Değişiklikleri onayla", icon: Check, disabled: streaming, onSelect: () => onAcceptAllChanges(fileSummary.totalMutations, fileSummary.signature) },
    todos.length > 0 && onClearTodos && { id: "clear", label: "Planı temizle", icon: Trash2, danger: true, onSelect: onClearTodos },
  ].filter(Boolean);

  const stopJob = async (job) => {
    try {
      await api(`/api/tool-tasks/${encodeURIComponent(job.id)}/cancel`, { method: "POST" });
      toast?.("Arka plan işi durduruldu.");
    } catch (e) {
      toast?.(`İş durdurulamadı: ${e.message}`, "err");
    }
    loadTasks();
  };

  return (
    <aside data-testid="overview-panel" aria-label="Genel bakış" className="overview">
      <header className="overview-head">
        <h2>Genel bakış</h2>
        <PanelMenu label="Genel bakış seçenekleri" items={menu} />
      </header>
      <div className="flex-1 min-h-0 overflow-y-auto">
        {work && (
          <div className="overview-now" data-testid="overview-now">
            <div className="min-w-0 flex-1">
              <div className="text-[var(--text-primary)]">{work.verb}</div>
              {work.target && <div className="truncate text-[12px] text-[var(--text-muted)]" title={work.title}>{work.target}</div>}
            </div>
            <span className="tabular text-[12px] text-[var(--live-text)] shrink-0"><LiveElapsed startTs={work.startedAt} /></span>
          </div>
        )}

        {resumable && (
          <div className="px-3 pb-3">
            <Button variant="primary" data-testid="overview-resume-btn" onClick={() => onResumeCheckpoint()} className="w-full justify-center">
              <Play className="w-3.5 h-3.5 fill-current" /> Kaldığın yerden devam et
            </Button>
          </div>
        )}

        <section className="overview-section">
          <h3>
            <button type="button" data-testid="overview-review-btn" onClick={() => onOpenReview?.(null)} title="Farkları aç">
              <span>Değişiklikler</span>
              {files.length > 0 && <span className="tabular text-[var(--text-muted)] font-normal">{files.length}</span>}
              <Counts {...total} className="ml-auto text-[12px] font-normal" />
              <ChevronRight className={`w-3.5 h-3.5 text-[var(--text-muted)] ${total.added || total.removed ? "" : "ml-auto"}`} aria-hidden="true" />
            </button>
          </h3>
          {files.length === 0 ? (
            <p className="overview-empty">Onay bekleyen değişiklik yok.</p>
          ) : (
            <ul data-testid="overview-review-files">
              {(allFiles ? files : files.slice(0, FILES_SHOWN)).map((f) => (
                <li key={f.key}>
                  <button type="button" title={f.from ? `${f.from} → ${f.path}` : f.path} onClick={() => onOpenReview?.(f.path)} className="overview-row w-full text-left">
                    <FileChangeMark file={f} />
                    <span className={`truncate max-w-[75%] shrink-0 text-[var(--text-primary)] ${f.kind === "deleted" ? "line-through opacity-60" : ""}`}>{f.name}</span>
                    <span className="truncate flex-1 text-[12px] text-[var(--text-muted)]">{shortDir(f.path).split("/").pop()}</span>
                    <Counts added={f.added} removed={f.removed} className="text-[12px]" />
                  </button>
                </li>
              ))}
              {files.length > FILES_SHOWN && (
                <li><button type="button" className="overview-more" onClick={() => setAllFiles((v) => !v)}>{allFiles ? "Daha az göster" : `${files.length - FILES_SHOWN} dosya daha`}</button></li>
              )}
            </ul>
          )}
        </section>

        <Section title="Plan" count={todos.length ? `${doneTodos}/${todos.length}` : undefined} open={planOpen} onToggle={() => setPlanOpen((v) => !v)} testId="overview-plan-toggle">
          {todos.length > 0 && <div className="overview-progress" role="progressbar" aria-valuemin={0} aria-valuemax={todos.length} aria-valuenow={doneTodos}><span style={{ width: `${(doneTodos / todos.length) * 100}%` }} /></div>}
          {todos.length === 0 ? <p className="overview-empty">Minus çok adımlı bir işe başlayınca adımlar burada görünür.</p> : (
            <ul data-testid="overview-plan-list">{todos.map((item) => <PlanRow key={item.id} item={item} todos={todos} activeId={activeTodo?.id} />)}</ul>
          )}
        </Section>

        {jobs.length > 0 && (
          <Section title="Arka plan işleri">
            <ul data-testid="overview-bg-list">
              {jobs.map((job) => (
                <li key={job.id} data-testid={`overview-bg-item-${job.id}`} title={job.command} className="overview-row">
                  <span className="overview-bar" data-state={job.running ? "live" : job.failed ? "failed" : "done"} aria-hidden="true" />
                  <span className="flex-1 min-w-0 truncate">{job.label}</span>
                  <span className="text-[12px] tabular text-[var(--text-muted)] shrink-0">
                    {job.running ? <LiveElapsed startTs={job.startedAt} /> : job.failed ? <span className="text-[var(--danger-text)]">{job.exitCode != null ? `hata, çıkış ${job.exitCode}` : "hata"}</span> : job.stopped ? "durduruldu" : "bitti"}
                  </span>
                  {job.running && job.cancellable && <PanelButton icon={Square} label="İşi durdur" danger data-testid={`overview-bg-stop-${job.id}`} className="!w-6 !h-6" iconClassName="!w-3 !h-3 fill-current" onClick={() => stopJob(job)} />}
                </li>
              ))}
            </ul>
          </Section>
        )}

        {lastTurn && (
          <Section title="Son yanıt">
            <p className="overview-empty">{[lastTurn.breakdown, lastTurn.ms > 0 && formatDuration(lastTurn.ms)].filter(Boolean).join(", ")}</p>
            {lastTurn.failed.length > 0 && (
              <ul>
                {lastTurn.failed.slice(-4).map((b, i) => {
                  const info = describeTool(b);
                  return (
                    <li key={b.id || i} className="overview-row" title={readableOutput(b.stderr || b.result, toolCall(b).args.path).slice(0, 600)}>
                      <span className="overview-bar" data-state="failed" aria-hidden="true" />
                      <span className="truncate flex-1">{info.target || info.verb}</span>
                      <span className="text-[12px] text-[var(--danger-text)] shrink-0">hata</span>
                    </li>
                  );
                })}
              </ul>
            )}
          </Section>
        )}

        {goalSummary.trim() && (
          <Section title="Hedef" count={goalConstraints.length ? `${goalConstraints.length} koşul` : undefined} open={goalOpen} onToggle={() => setGoalOpen((v) => !v)} testId="overview-goal-lock">
            <div className="px-3 pb-2 text-[12.5px] leading-[18px] text-[var(--text-secondary)]">
              <p className="break-words">{goalSummary}</p>
              {goalConstraints.length > 0 && <ul className="mt-1.5 pl-4 list-disc space-y-0.5">{goalConstraints.map((c, i) => <li key={i}>{c}</li>)}</ul>}
            </div>
          </Section>
        )}
      </div>
    </aside>
  );
}
