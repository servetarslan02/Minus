import React, { useCallback, useEffect, useMemo, useState } from "react";
import { AlertCircle, Check, CheckCircle2, ChevronRight, Circle, Globe, Loader2, Lock, Play, RefreshCw, Square, Trash2 } from "lucide-react";
import { api } from "../../api.js";
import { formatDuration } from "../../utils/chatHelpers.js";
import { newestFirst, shortDir } from "../../utils/fileChanges.js";
import { backgroundTasks, chatTotals, currentWork, describeTool, readableOutput, toolCall, visitedPages } from "../../utils/toolActivity.js";
import { openPage } from "../media/files.js";
import FileChangeMark from "../FileChangeMark.jsx";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import { Button } from "../ui.jsx";
import { LiveElapsed } from "./ChatWidgets.jsx";
import { Counts } from "./ToolActivity.jsx";

const FILES_SHOWN = 8;
const PAGES_SHOWN = 5;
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

/** Uzun listenin ilk `size` satırı; gerisi istenince açılır. */
function ShortList({ items, size, unit, testId, row }) {
  const [all, setAll] = useState(false);
  return (
    <ul data-testid={testId}>
      {(all ? items : items.slice(0, size)).map(row)}
      {items.length > size && <li><button type="button" className="overview-more" onClick={() => setAll((v) => !v)}>{all ? "Daha az göster" : `${items.length - size} ${unit} daha`}</button></li>}
    </ul>
  );
}

/** Sohbetin özeti. Yalnız dolu bölümler çizilir: önce süren iş, sonra plan, değişen dosyalar, işler, sayfalar ve toplamlar. */
export default function OverviewPanel({
  hidden = false, sessionId, messages = [], todos = [], streaming = false, fileSummary = { files: [], signature: "", totalMutations: 0 },
  goalSummary = "", goalConstraints = [], latestCheckpoint = null, onResumeCheckpoint, onOpenReview, onClearTodos, onAcceptAllChanges, character = null, toast,
}) {
  const [planOpen, setPlanOpen] = useState(true);
  const [goalOpen, setGoalOpen] = useState(false);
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

  const files = useMemo(() => newestFirst(fileSummary.files), [fileSummary.files]);
  const work = useMemo(() => currentWork(messages, streaming), [messages, streaming]);
  const pages = useMemo(() => visitedPages(messages), [messages]);
  const totals = useMemo(() => chatTotals(messages), [messages]);
  const failed = useMemo(() => {
    const last = streaming ? null : messages.findLast?.((m) => m.role === "assistant");
    return (last?.blocks || []).filter((b) => b.type === "tool" && b.isError).slice(-4);
  }, [messages, streaming]);

  if (hidden) return null;
  const doneTodos = todos.filter((t) => todoState(t) === "bitti").length;
  const activeTodo = todos.find((t) => todoState(t) === "devam") || (streaming ? todos.find((t) => !["bitti", "hatali", "failed"].includes(todoState(t))) : null);
  const total = files.reduce((n, f) => ({ added: n.added + f.added, removed: n.removed + f.removed }), { added: 0, removed: 0 });
  const resumable = !streaming && onResumeCheckpoint && RESUMABLE.has(String(latestCheckpoint?.status || "").toLowerCase());
  const menu = [
    { id: "refresh", label: "Yenile", icon: RefreshCw, onSelect: loadTasks },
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

        {todos.length > 0 && (
          <Section title="Plan" count={`${doneTodos}/${todos.length}`} open={planOpen} onToggle={() => setPlanOpen((v) => !v)} testId="overview-plan-toggle">
            <div className="overview-progress" role="progressbar" aria-label="Plan" aria-valuemin={0} aria-valuemax={todos.length} aria-valuenow={doneTodos}><span style={{ width: `${(doneTodos / todos.length) * 100}%` }} /></div>
            <ul data-testid="overview-plan-list">{todos.map((item) => <PlanRow key={item.id} item={item} todos={todos} activeId={activeTodo?.id} />)}</ul>
          </Section>
        )}

        {files.length > 0 && (
          <section className="overview-section">
            <h3>
              <button type="button" data-testid="overview-review-btn" onClick={() => onOpenReview?.(null)} title="Farkları aç">
                <span>Değişen dosyalar</span>
                <span className="tabular text-[var(--text-muted)] font-normal">{files.length}</span>
                <Counts {...total} className="ml-auto text-[12px] font-normal" />
                <ChevronRight className={`w-3.5 h-3.5 text-[var(--text-muted)] ${total.added || total.removed ? "" : "ml-auto"}`} aria-hidden="true" />
              </button>
            </h3>
            <ShortList items={files} size={FILES_SHOWN} unit="dosya" testId="overview-review-files" row={(f) => (
              <li key={f.key}>
                <button type="button" title={f.from ? `${f.from} → ${f.path}` : f.path} onClick={() => onOpenReview?.(f.path)} className="overview-row w-full text-left">
                  <FileChangeMark file={f} />
                  <span className={`truncate max-w-[75%] shrink-0 text-[var(--text-primary)] ${f.kind === "deleted" ? "line-through opacity-60" : ""}`}>{f.name}</span>
                  <span className="truncate flex-1 text-[12px] text-[var(--text-muted)]">{shortDir(f.path).split("/").pop()}</span>
                  <Counts added={f.added} removed={f.removed} className="text-[12px]" />
                </button>
              </li>
            )} />
          </section>
        )}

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

        {failed.length > 0 && (
          <Section title="Son yanıtta hata veren adımlar">
            <ul>
              {failed.map((b, i) => {
                const info = describeTool(b);
                return (
                  <li key={b.id || i} className="overview-row" title={readableOutput(b.stderr || b.result, toolCall(b).args.path).slice(0, 600)}>
                    <span className="overview-bar" data-state="failed" aria-hidden="true" />
                    <span className="truncate flex-1">{info.target || info.verb}</span>
                  </li>
                );
              })}
            </ul>
          </Section>
        )}

        {pages.length > 0 && (
          <Section title="Okunan sayfalar">
            <ShortList items={pages} size={PAGES_SHOWN} unit="sayfa" testId="overview-pages" row={(p) => (
              <li key={p.url}>
                <button type="button" title={p.url} onClick={() => openPage(p.url).catch((e) => toast?.(`Sayfa açılamadı: ${e.message}`, "err"))} className="overview-row w-full text-left">
                  <Globe className="w-3.5 h-3.5 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
                  <span className="truncate shrink-0 max-w-[65%] text-[var(--text-primary)]">{p.site}</span>
                  <span className="truncate flex-1 text-[12px] text-[var(--text-muted)]">{p.path}</span>
                </button>
              </li>
            )} />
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
        <Section title="Bu sohbet">
          <dl className="overview-facts">
            {character && <div><dt>Karakter</dt><dd className="truncate" title={character.name}>{character.name}</dd></div>}
            <div><dt>Soru</dt><dd>{totals.asked}</dd></div>
            <div><dt>Araç çağrısı</dt><dd>{totals.tools}</dd></div>
            {totals.workedMs > 0 && <div><dt>Çalışma süresi</dt><dd>{formatDuration(totals.workedMs)}</dd></div>}
          </dl>
        </Section>
      </div>
    </aside>
  );
}
