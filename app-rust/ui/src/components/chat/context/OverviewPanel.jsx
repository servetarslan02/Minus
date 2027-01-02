import { sessionUrl } from "../../../utils/app/sessionUrl.js";
import React, { useCallback, useEffect, useMemo, useState } from "react";
import { AlertCircle, Box, Check, CheckCircle2, ChevronRight, Circle, FileDiff, FileText, Film, FolderOpen, Image as ImageIcon, ListChecks, Loader2, Lock, Music, Package, Play, Square, Table, Terminal, Trash2 } from "lucide-react";
import { api } from "../../../api.js";
import { newestFirst } from "../../../utils/files/fileChanges.js";
import { basenameOf, detectMediaKind, isOutput } from "../../../utils/files/media.js";
import { backgroundTasks } from "../../../utils/chat/toolActivity.js";
import { openInPanel, revealFile } from "../../media/files.js";
import FileChangeMark from "../../status/FileChangeMark.jsx";
import { PanelButton, PanelMenu } from "../../drawers/SidePanel.jsx";
import { Button } from "../../common/ui.jsx";
import { LiveElapsed } from "../messages/ChatWidgets.jsx";
import { Counts } from "../messages/ToolActivity.jsx";

const PLAN_SHOWN = 5;
const FILES_SHOWN = 4;
const OUTPUTS_SHOWN = 4;
const JOBS_SHOWN = 3;
const RESUMABLE = new Set(["running", "interrupted", "error"]);
const todoState = (t) => String(t?.durum || "bekliyor").toLowerCase();

/** Açılıp kapanan bölüm. Boş bölüm de yerinde durur; düzen iş ilerledikçe kaymaz. */
function Section({ icon: Icon, title, count = 0, aside, action, testId, children }) {
  const [open, setOpen] = useState(true);
  const shown = open && count > 0;
  return (
    <section className="overview-section" data-empty={!count || undefined} data-testid={testId}>
      <h3>
        <button type="button" disabled={!count} aria-expanded={shown} onClick={() => setOpen((v) => !v)}>
          <Icon className="w-4 h-4 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
          <span>{title}</span>
          {count > 0 && <span className="overview-count">{aside || count}</span>}
          {count > 0 && <ChevronRight className="overview-chevron" aria-hidden="true" />}
        </button>
        {count > 0 && action}
      </h3>
      {shown && children}
    </section>
  );
}

const OUTPUT_ICONS = { image: ImageIcon, "3d": Box, audio: Music, video: Film, table: Table, office: FileText, pdf: FileText, text: FileText };

function PlanRow({ item, todos, activeId }) {
  const state = todoState(item);
  const done = state === "bitti";
  const failed = state === "hatali" || state === "failed";
  const waiting = done || failed ? [] : (item.depends_on || []).filter((id) => !todos.some((t) => t.id === id && todoState(t) === "bitti"));
  const running = !done && !failed && !waiting.length && item.id === activeId;
  const Icon = done ? CheckCircle2 : failed ? AlertCircle : waiting.length ? Lock : running ? Loader2 : Circle;
  const hint = failed && item.error ? `Hata: ${item.error}` : waiting.length ? `Önce bitmesi gereken: ${waiting.join(", ")}` : undefined;
  return (
    <li data-todo-status={failed ? "failed" : waiting.length ? "locked" : state} title={hint || item.aciklama} className={`overview-row ${waiting.length ? "opacity-60" : ""}`}>
      <Icon className={`w-4 h-4 shrink-0 ${done ? "text-[var(--live)]" : failed ? "text-[var(--danger)]" : running ? "text-[var(--live)] animate-spin" : "text-[var(--text-muted)]"}`} aria-hidden="true" />
      <span className={`flex-1 min-w-0 truncate ${done ? "text-[var(--text-muted)] line-through" : failed ? "text-[var(--danger-text)]" : running ? "text-[var(--text-primary)]" : ""}`}>{item.aciklama}</span>
    </li>
  );
}

/** Uzun listenin `size` satırı, `from` ile başlar; gerisi istenince açılır. */
function ShortList({ items, size, from = 0, unit, testId, row }) {
  const [all, setAll] = useState(false);
  return (
    <ul data-testid={testId}>
      {(all ? items : items.slice(from, from + size)).map(row)}
      {items.length > size && <li><button type="button" className="overview-more" onClick={() => setAll((v) => !v)}>{all ? "Daha az göster" : `${items.length - size} ${unit} daha`}</button></li>}
    </ul>
  );
}

/** Sohbetin özeti: plan, değişiklikler, ortaya çıkan dosyalar ve arka plan işleri. */
export default function OverviewPanel({
  hidden = false, sessionId, messages = [], todos = [], streaming = false, fileSummary = { files: [], signature: "", totalMutations: 0 },
  latestCheckpoint = null, onResume, onOpenReview, onClearTodos, onAcceptAllChanges, toast,
}) {
  const [serverTasks, setServerTasks] = useState(null);
  const loadTasks = useCallback(() => api("/api/tool-tasks").then(setServerTasks, () => {}), []);
  const jobs = useMemo(() => backgroundTasks(serverTasks, messages), [serverTasks, messages]);
  const jobRunning = jobs.some((j) => j.running);
  useEffect(() => {
    if (hidden) return undefined;
    loadTasks();
    const timer = setInterval(() => !document.hidden && loadTasks(), streaming || jobRunning ? 3000 : 10000);
    return () => clearInterval(timer);
  }, [hidden, streaming, jobRunning, sessionId, loadTasks]);

  const files = useMemo(() => newestFirst(fileSummary.files), [fileSummary.files]);

  const [folder, setFolder] = useState(null);
  useEffect(() => {
    setFolder(null);
  }, [sessionId]);
  useEffect(() => {
    if (hidden || !sessionId) return undefined;
    let alive = true;
    api(sessionUrl(sessionId, "/sandbox")).then((r) => alive && setFolder(r), () => {});
    return () => {
      alive = false;
    };
  }, [hidden, sessionId, streaming, messages.length, fileSummary.signature]);
  const outputs = useMemo(() => (folder?.files || []).filter((f) => isOutput(f.path)), [folder]);
  const say = (what) => (e) => toast?.(`${what}: ${e.message}`, "err");

  if (hidden) return null;
  const doneTodos = todos.filter((t) => todoState(t) === "bitti").length;
  const activeTodo = todos.find((t) => todoState(t) === "devam") || (streaming ? todos.find((t) => !["bitti", "hatali", "failed"].includes(todoState(t))) : null);
  // Kısa görünüm sıradaki adımı gösterir: bir önceki adım, şimdiki ve sonrakiler.
  const nextAt = todos.findIndex((t) => (activeTodo ? t === activeTodo : todoState(t) !== "bitti"));
  const planFrom = Math.max(0, Math.min((nextAt < 0 ? todos.length : nextAt) - 1, todos.length - PLAN_SHOWN));
  const total = files.reduce((n, f) => ({ added: n.added + f.added, removed: n.removed + f.removed }), { added: 0, removed: 0 });
  const resumable = !streaming && onResume && RESUMABLE.has(latestCheckpoint?.status);
  const menu = [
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
        {menu.length > 0 && <PanelMenu label="Genel bakış seçenekleri" items={menu} />}
      </header>
      <div className="overview-body">
        {resumable && (
          <div className="px-3.5 pb-2.5">
            <Button variant="primary" data-testid="overview-resume-btn" onClick={() => onResume()} className="w-full justify-center">
              <Play className="w-3.5 h-3.5 fill-current" /> Kaldığın yerden devam et
            </Button>
          </div>
        )}

        <Section icon={ListChecks} title="Plan" count={todos.length} aside={`${doneTodos}/${todos.length}`} testId="overview-plan">
          <div className="overview-progress" role="progressbar" aria-label="Plan" aria-valuemin={0} aria-valuemax={todos.length} aria-valuenow={doneTodos}><span style={{ width: `${(doneTodos / todos.length) * 100}%` }} /></div>
          <ShortList items={todos} size={PLAN_SHOWN} from={planFrom} unit="adım" testId="overview-plan-list" row={(item) => <PlanRow key={item.id} item={item} todos={todos} activeId={activeTodo?.id} />} />
        </Section>

        <Section
          icon={FileDiff} title="Değişiklikler" count={files.length} testId="overview-changes" aside={<Counts {...total} className="text-[12.5px]" />}
          action={<button type="button" className="overview-action" data-testid="overview-review-btn" onClick={() => onOpenReview?.(null)}>İncele</button>}
        >
          <ShortList items={files} size={FILES_SHOWN} unit="dosya" testId="overview-review-files" row={(f) => (
            <li key={f.key}>
              <button type="button" title={f.from ? `${f.from} → ${f.path}` : f.path} onClick={() => onOpenReview?.(f.path)} className="overview-row w-full text-left">
                <FileChangeMark file={f} />
                <span className={`truncate flex-1 text-[var(--text-primary)] ${f.kind === "deleted" ? "line-through opacity-60" : ""}`}>{f.name}</span>
                <Counts added={f.added} removed={f.removed} className="text-[12.5px]" />
              </button>
            </li>
          )} />
        </Section>

        <Section
          icon={Package} title="Çıktılar" count={outputs.length} testId="overview-outputs"
          action={<PanelButton icon={FolderOpen} label="Klasörü aç" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => revealFile(folder.path).catch(say("Klasör açılamadı"))} />}
        >
          <ShortList items={outputs} size={OUTPUTS_SHOWN} unit="dosya" testId="overview-output-list" row={(f) => {
            const { kind, ext } = detectMediaKind(f.path);
            const Icon = OUTPUT_ICONS[kind] || FileText;
            return (
              <li key={f.path}>
                <button type="button" title={f.path} onClick={() => openInPanel(f.path).catch(say("Dosya açılamadı"))} className="overview-row w-full text-left">
                  <Icon className="w-4 h-4 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
                  <span className="truncate flex-1 text-[var(--text-primary)]">{basenameOf(f.path).slice(0, -(ext.length + 1))}</span>
                  <span className="shrink-0 text-[12.5px] text-[var(--text-muted)]">{ext}</span>
                </button>
              </li>
            );
          }} />
        </Section>

        <Section icon={Terminal} title="Arka plan işleri" count={jobs.length} testId="overview-jobs">
          <ShortList items={jobs} size={Math.max(JOBS_SHOWN, jobs.filter((j) => j.running).length)} unit="iş" testId="overview-bg-list" row={(job) => (
            <li key={job.id} data-testid={`overview-bg-item-${job.id}`} title={job.command} className="overview-row">
              {job.running ? <Loader2 className="w-4 h-4 shrink-0 animate-spin text-[var(--live)]" aria-hidden="true" /> : job.failed ? <AlertCircle className="w-4 h-4 shrink-0 text-[var(--danger)]" aria-hidden="true" /> : <CheckCircle2 className="w-4 h-4 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />}
              <span className="flex-1 min-w-0 truncate">{job.label}</span>
              <span className="text-[12.5px] tabular text-[var(--text-muted)] shrink-0">
                {job.running ? <LiveElapsed startTs={job.startedAt} /> : job.failed ? <span className="text-[var(--danger-text)]">hata</span> : job.stopped ? "durduruldu" : "bitti"}
              </span>
              {job.running && job.cancellable && <PanelButton icon={Square} label="İşi durdur" danger data-testid={`overview-bg-stop-${job.id}`} className="!w-6 !h-6 -mr-1" iconClassName="!w-3 !h-3 fill-current" onClick={() => stopJob(job)} />}
            </li>
          )} />
        </Section>
      </div>
    </aside>
  );
}
