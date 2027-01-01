import React from "react";
import {
  BookOpen, Bot, Brain, ChevronRight, FileText, FilePen, FilePlus2, Folder, Globe, Layers, ListTodo, Monitor, Search, Sparkles, SquareTerminal, Wrench,
} from "lucide-react";
import { copyText as writeClipboard } from "../../utils/clipboard.js";
import { AutoScrollPane, CopyBtn, LiveElapsed } from "./ChatWidgets.jsx";
import CodeView from "./CodeView.jsx";
import { backgroundJobText, formatDuration, liveJobOf, summarizeToolGroup } from "../../utils/chatHelpers.js";
import { classifyTerminalLine, detectGenericOutputKind, detectPrismLang, parseDirListLine, parseSearchLine } from "../../utils/codeTheme.js";
import { collectFileChanges, countRows, diffSection, lineDiff, toolDiffRows } from "../../utils/fileChanges.js";
import { describeRun, describeTool, readableOutput, resultNote, terminalLines, toolCall, toolRuns } from "../../utils/toolActivity.js";

const ICONS = {
  read: FileText, folder: Folder, search: Search, edit: FilePen, write: FilePlus2, shell: SquareTerminal, job: Layers, agent: Bot,
  web: Globe, desktop: Monitor, memory: Brain, plan: ListTodo, skill: BookOpen, tool: Wrench,
};
const SHELL_TOOLS = new Set(["powershell", "shell", "run_background_job", "view_background_job", "list_background_jobs", "stop_background_job"]);
const TEXT_LIMIT = 200;

const durationText = (ms) => (ms >= 1000 ? formatDuration(ms) : "");
const splitLines = (text) => String(text || "").replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n");

/** Açılır satır: kullanıcı dokunana kadar `auto` belirler, sonra kullanıcının seçimi geçerlidir. */
function useOpen(auto) {
  const [chosen, setChosen] = React.useState(null);
  const open = chosen ?? auto;
  return [open, () => setChosen(!open)];
}

export function Counts({ added, removed, className = "" }) {
  if (!added && !removed) return null;
  return (
    <span className={`inline-flex items-center gap-1.5 font-mono tabular shrink-0 ${className}`}>
      {added > 0 && <span className="text-[var(--diff-add-text)]">+{added.toLocaleString("tr-TR")}</span>}
      {removed > 0 && <span className="text-[var(--diff-del-text)]">−{removed.toLocaleString("tr-TR")}</span>}
    </span>
  );
}

export function ReasoningBlock({ text, live = false }) {
  const [open, toggle] = useOpen(live);
  const length = (text || "").length;
  return (
    <div className="glass-reasoning-card w-full min-w-0 rounded-[9px] overflow-hidden">
      <button
        type="button"
        onClick={toggle}
        aria-expanded={open}
        className="w-full text-left px-2 py-1 text-[12.5px] text-[var(--text-muted)] hover:text-[var(--text-secondary)] flex items-center gap-1.5 select-none cursor-pointer transition"
      >
        <Sparkles className={`w-3 h-3 shrink-0 opacity-70 ${live ? "animate-pulse text-[var(--accent-text)]" : ""}`} />
        <span className="font-normal">{live ? "Düşünüyor…" : "Düşünme süreci"}</span>
        {!live && length > 0 && <span className="text-[11px] font-mono opacity-65">· {length.toLocaleString("tr-TR")} krk</span>}
        <ChevronRight className={`w-3.5 h-3.5 text-[var(--text-muted)] shrink-0 ${open ? "rotate-90" : ""}`} />
      </button>
      {open && (
        <AutoScrollPane
          as="pre"
          contentKey={`${length}-${live ? 1 : 0}`}
          className="px-3 pb-2.5 pt-2 border-t border-[var(--border-subtle)] font-mono text-[11.5px] leading-relaxed text-[var(--text-secondary)]/85 whitespace-pre-wrap break-words max-h-[200px] overflow-y-auto"
        >
          {text}
          {live && <span className="inline-block w-1.5 h-3 bg-[var(--accent)] animate-pulse ml-0.5 align-middle rounded-sm" />}
        </AutoScrollPane>
      )}
    </div>
  );
}

/* ---------- Açılınca görünen içerik ---------- */

/** Model yazarken: aranan eski satırlar soluk durur, yeni hâli geldikçe silinen ve eklenen satırlar ortaya çıkar. */
export function liveEditRows(oldText, newText) {
  if (typeof newText !== "string") return splitLines(oldText).map((text) => ({ type: "wait", text }));
  const rows = lineDiff(oldText || "", newText);
  const open = rows.findLastIndex((r) => r.type === "ctx") + 1;
  const tail = rows.slice(open);
  return [...rows.slice(0, open), ...tail.filter((r) => r.type === "add"), ...tail.filter((r) => r.type === "del").map((r) => ({ ...r, type: "wait" }))];
}

export function editRows(block) {
  const { args } = toolCall(block);
  const { old_text: before, new_text: after } = args;
  if (!block.done) return typeof before === "string" || typeof after === "string" ? liveEditRows(before, after) : [];
  const diff = diffSection(block.result);
  const numbered = (rows) => rows.map((r) => ({ ...r, num: r.type === "del" ? r.oldLine : r.newLine }));
  // Kayıtta diff metni uzunsa kesiktir; tek yerdeki düzenlemede parametreler farkın tamamını verir.
  if (typeof before === "string" && typeof after === "string" && !args.replace_all) {
    const at = diff.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)/m);
    const rows = lineDiff(before, after, { oldStart: Number(at?.[1]) || 1, newStart: Number(at?.[2]) || 1 });
    return at ? numbered(rows) : rows;
  }
  return numbered(toolDiffRows(diff));
}

function readRows(block) {
  const { args } = toolCall(block);
  const lines = splitLines(block.result);
  if (/^\[Satır /.test(lines[0] || "")) lines.shift();
  const first = Number(args.start_line) || 1;
  return lines.map((text, i) => {
    const m = text.match(/^(\d+):\s?(.*)$/);
    return { num: m ? Number(m[1]) : first + i, text: m ? m[2] : text };
  });
}

function TextRows({ lines, render, live }) {
  const [all, setAll] = React.useState(false);
  const shown = all || lines.length <= TEXT_LIMIT ? lines : live ? lines.slice(-TEXT_LIMIT) : lines.slice(0, TEXT_LIMIT);
  return (
    <div className="code-view">
      {shown.map((line, i) => render(line, i))}
      {!live && lines.length > TEXT_LIMIT && (
        <button type="button" onClick={() => setAll((v) => !v)} className="code-more code-more-btn">
          {all ? "Daralt" : `${(lines.length - TEXT_LIMIT).toLocaleString("tr-TR")} satır daha göster`}
        </button>
      )}
    </div>
  );
}

const plainRow = (isLight) => (line, i) => (
  <div key={i} className={`code-row code-wrap px-3 ${classifyTerminalLine(line, isLight)}`}>{line || " "}</div>
);

const fileSize = (bytes) => (bytes >= 1048576 ? `${(bytes / 1048576).toFixed(1)} MB` : bytes >= 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${bytes} B`);

const folderRow = (line, i) => {
  const entry = parseDirListLine(line);
  const folder = entry ? entry.isFolder : /\/$/.test(line.trim());
  return (
    <div key={i} className="code-row px-3 gap-2 items-center">
      {entry && (folder ? <Folder className="w-3 h-3 shrink-0 text-[var(--info)]" /> : <FileText className="w-3 h-3 shrink-0 text-[var(--text-muted)]" />)}
      <span className={`whitespace-pre truncate ${folder ? "text-[var(--text-primary)]" : "text-[var(--text-secondary)]"}`}>{entry ? entry.name : line || " "}</span>
      {entry && !folder && <span className="ml-auto text-[var(--text-muted)] shrink-0">{fileSize(entry.sizeBytes)}</span>}
    </div>
  );
};

const searchRow = (line, i) => {
  const hit = parseSearchLine(line);
  if (!hit) return <div key={i} className="code-row code-wrap px-3 pt-1 text-[var(--info-text)]">{line || " "}</div>;
  return (
    <div key={i} className="code-row">
      <span className="code-num" style={{ width: "6ch" }}>{hit.lineNum}</span>
      <span className={`code-text code-wrap ${hit.isMatch ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]"}`}>
        {hit.file && <span className="text-[var(--info-text)]">{hit.file} </span>}
        {hit.content}
      </span>
    </div>
  );
};

function prettyJson(text) {
  try {
    return splitLines(JSON.stringify(JSON.parse(text), null, 2));
  } catch {
    return splitLines(text);
  }
}

/** Aracın sonucu: komutsa komut ve çıktısı, dosyaysa kod ya da fark, değilse okunur metin. Komut ve yol bir kez görünür. */
function ToolBody({ block, theme, label }) {
  const isLight = theme === "light";
  const { name, args } = toolCall(block);
  const live = !block.done;
  const lang = detectPrismLang(args.path || args.file_path || "");
  const Title = label ? <div className="activity-body-title">{label}</div> : null;

  if (name === "edit_file" && !block.isError) {
    const rows = editRows(block);
    if (rows.length) return <>{Title}<CodeView rows={rows} lang={lang} theme={theme} live={live} signs limit={live ? 80 : 160} /></>;
  }
  if (name === "write_file" && typeof args.content === "string") {
    const text = live ? args.content.replace(/\r\n/g, "\n").split("\n") : splitLines(args.content);
    return <>{Title}<CodeView rows={text.map((line, i) => ({ num: i + 1, text: line }))} lang={lang} theme={theme} live={live} limit={live ? 60 : 160} />{block.isError && <ErrorText text={readableOutput(block.result, args.path || args.file_path)} />}</>;
  }
  if (name === "read_file" && block.result && !block.isError) return <>{Title}<CodeView rows={readRows(block)} lang={lang} theme={theme} /></>;

  const command = SHELL_TOOLS.has(name) ? String(args.command || args.cmd || "").trim() : "";
  const split = Boolean(block.stdout || block.stderr);
  const raw = split ? [block.stdout, block.stderr].filter(Boolean).join("\n") : SHELL_TOOLS.has(name) ? backgroundJobText(name, block.result || "") : block.result || "";
  const kind = SHELL_TOOLS.has(name) ? "plain" : detectGenericOutputKind(name, raw);
  const lines = kind === "json" ? prettyJson(raw) : terminalLines(readableOutput(raw, args.path || args.file_path));

  // Açıkken satırda yazmayan parametreler (uzun metin, seçenekler) görünür; yol ve komut zaten yazıyor.
  const shownTarget = describeTool(block).target;
  const extras = command
    ? []
    : Object.entries(args).filter(([k, v]) => v != null && v !== "" && !/^(path|file_path|job_id|command|cmd|old_text|new_text)$/.test(k) && String(v).trim() !== shownTarget);
  return (
    <>
      {Title}
      {command && (
        <div className="activity-command">
          <span className="activity-prompt" aria-hidden="true">›</span>
          <div className="min-w-0 flex-1"><CodeView rows={splitLines(command).map((text) => ({ text }))} lang="powershell" theme={theme} wrap live={Boolean(block.partial)} /></div>
        </div>
      )}
      {extras.length > 0 && (
        <dl className="activity-args">
          {extras.slice(0, 8).map(([k, v]) => (
            <React.Fragment key={k}>
              <dt>{k}</dt>
              <dd>{typeof v === "string" ? v : JSON.stringify(v)}</dd>
            </React.Fragment>
          ))}
        </dl>
      )}
      {lines.length > 0 ? (
        <div className={command || extras.length ? "border-t border-[var(--border-subtle)]" : ""}>
          {kind === "json" ? (
            <CodeView rows={lines.map((text) => ({ text }))} lang="json" theme={theme} />
          ) : (
            <TextRows lines={lines} live={live} render={kind === "tree" ? folderRow : kind === "search" ? searchRow : plainRow(isLight)} />
          )}
        </div>
      ) : (
        block.done && <div className="activity-empty">{block.aborted ? "Sonuç gelmeden durduruldu." : "Çıktı yok."}</div>
      )}
    </>
  );
}

const ErrorText = ({ text }) => <div className="px-3 py-2 border-t border-[var(--border-subtle)] text-[var(--danger-text)] whitespace-pre-wrap break-words">{text}</div>;

/* ---------- Satırlar ---------- */

function runState(run, jobsById) {
  const first = run.blocks[0];
  const job = liveJobOf(first, jobsById);
  const jobRunning = job?.status === "running";
  const pending = run.blocks.find((b) => !b.done);
  const failed = run.blocks.filter((b) => b.isError).length + (job?.status === "failed" ? 1 : 0);
  const stopped = job?.status === "killed" || run.blocks.some((b) => b.aborted);
  const ms = job && !jobRunning && job.elapsed_ms > 0
    ? job.elapsed_ms
    : run.blocks.reduce((n, b) => n + (b.durationMs || (b.endedAt && b.startedAt ? b.endedAt - b.startedAt : 0)), 0);
  return { job, running: Boolean(pending) || jobRunning, pending, failed, stopped, ms, startedAt: job?.started_at_ms || pending?.startedAt };
}

const ToolRun = React.memo(function ToolRun({ run, live, jobsById, theme, onOpenFile, toast }) {
  const st = runState(run, jobsById);
  const many = run.blocks.length > 1;
  const first = run.blocks[0];
  const info = many ? describeRun(run) : describeTool(first, st.running);
  const Icon = ICONS[info.icon];
  const [open, toggle] = useOpen(Boolean(st.pending) && Boolean(st.pending.partial || st.pending.result || st.pending.stdout || SHELL_TOOLS.has(info.name)) || (live && !many && st.failed > 0));

  const isFile = info.icon === "edit" || info.icon === "write";
  const changes = isFile ? collectFileChanges([{ role: "assistant", blocks: run.blocks }]).files[0] : null;
  const livePending = isFile && st.pending ? countRows(editRows(st.pending)) : null;
  const exitCode = !many && SHELL_TOOLS.has(info.name) && first.isError && first.exitCode != null && first.exitCode !== 0 ? first.exitCode : null;
  const lastPoll = run.polls[run.polls.length - 1];
  const body = lastPoll?.done && !st.pending ? { ...first, result: lastPoll.result, stdout: "", stderr: "" } : first;
  const offloaded = run.blocks.find((b) => b.offloadedPath)?.offloadedPath;
  const commandShownBelow = open && !many && SHELL_TOOLS.has(info.name) && toolCall(first).args.command;
  const copyText = [toolCall(first).args.command, first.stdout || first.stderr ? [first.stdout, first.stderr].filter(Boolean).join("\n") : first.result].filter(Boolean).join("\n\n");

  return (
    <div className="activity-run" data-testid="tool-run" data-state={st.running ? "running" : st.failed ? "failed" : st.stopped ? "stopped" : "done"}>
      <button type="button" onClick={toggle} aria-expanded={open} className="activity-row" title={info.title || undefined}>
        <Icon className="w-3.5 h-3.5 shrink-0 activity-icon" aria-hidden="true" />
        <span className="activity-verb">{info.verb}</span>
        {info.target && !commandShownBelow && <span className={`activity-target ${info.icon === "shell" || info.icon === "job" ? "font-mono text-[12px]" : ""}`}>{info.target}</span>}
        <span className="activity-meta">
          {info.note && <span>{info.note}</span>}
          {changes?.kind === "created" && <span>yeni dosya</span>}
          {changes ? <Counts added={changes.added} removed={changes.removed} /> : livePending && <Counts {...livePending} />}
          {!many && resultNote(first) && <span>{resultNote(first)}</span>}
          {run.blocks.some((b) => b.cached) && <span title="Aynı çağrının saklanan sonucu kullanıldı">önbellekten</span>}
          {st.failed > 0 && <span className="text-[var(--danger-text)]">{many ? `${st.failed} hata` : exitCode != null ? `hata, çıkış ${exitCode}` : "hata"}</span>}
          {st.stopped && !st.failed && <span>durduruldu</span>}
          {st.running ? <span className="tabular text-[var(--live-text)]"><LiveElapsed startTs={st.startedAt} /></span> : durationText(st.ms) && <span className="tabular">{durationText(st.ms)}</span>}
          <ChevronRight className={`w-3.5 h-3.5 shrink-0 activity-chevron ${open ? "rotate-90" : ""}`} aria-hidden="true" />
        </span>
      </button>
      {open && (
        <div className="activity-reveal"><div className="activity-body">
          {!many && !st.pending && copyText && <span className="activity-copy"><CopyBtn text={copyText} /></span>}
          <AutoScrollPane
            contentKey={run.blocks.map((b) => `${b.args?.length || 0}-${b.stdout?.length || 0}-${b.result?.length || 0}-${b.done}`).join()}
            className="max-h-[340px] overflow-auto"
          >
            {many
              ? run.items.map(({ block: b, index }) =>
                  b.type === "reasoning" ? (
                    <div key={index} className="px-1.5 py-0.5 border-t border-[var(--border-subtle)] first:border-t-0"><ReasoningBlock text={b.text} /></div>
                  ) : (
                    <NestedCall key={index} block={b} theme={theme} only={run.family.startsWith("file:")} />
                  )
                )
              : <ToolBody block={body} theme={theme} />}
          </AutoScrollPane>
          {!st.pending && (
            <div className="activity-foot">
              {changes && onOpenFile && <button type="button" className="activity-action" onClick={() => onOpenFile(changes.path)}>Değişiklikte aç</button>}
              {offloaded && (
                <button
                  type="button"
                  className="activity-action"
                  title={offloaded}
                  onClick={async () => (await writeClipboard(offloaded)) && toast?.("Tam çıktı dosyasının yolu kopyalandı.")}
                >
                  Tam çıktının yolunu kopyala
                </button>
              )}
            </div>
          )}
        </div></div>
      )}
    </div>
  );
});

/** Birleşmiş satırın içindeki tek çağrı: düzenlemeler açık durur, okumalar başlık olarak sıralanır. */
function NestedCall({ block, theme, only }) {
  const info = describeTool(block);
  const [open, toggle] = useOpen(only || !block.done);
  const Icon = ICONS[info.icon];
  if (only) return <div className="border-t border-[var(--border-subtle)] first:border-t-0"><ToolBody block={block} theme={theme} /></div>;
  return (
    <div className="border-t border-[var(--border-subtle)] first:border-t-0">
      <button type="button" onClick={toggle} aria-expanded={open} className="activity-row px-3" title={info.title || undefined}>
        <Icon className="w-3.5 h-3.5 shrink-0 activity-icon" aria-hidden="true" />
        <span className="activity-target">{info.target || info.verb}</span>
        <span className="activity-meta">
          {resultNote(block) && <span>{resultNote(block)}</span>}
          {block.isError && <span className="text-[var(--danger-text)]">hata</span>}
          <ChevronRight className={`w-3.5 h-3.5 shrink-0 activity-chevron ${open ? "rotate-90" : ""}`} aria-hidden="true" />
        </span>
      </button>
      {open && <div className="border-t border-[var(--border-subtle)]"><ToolBody block={block} theme={theme} /></div>}
    </div>
  );
}

/** Tek araç ya da art arda araçların iş grubu. Sürerken satırlar açıktır, bitince tek satırda toplanır. */
export default function ToolActivity({ items, live, jobsById, theme, onOpenFile, toast }) {
  const runs = React.useMemo(() => toolRuns(items), [items]);
  const toolRunCount = runs.filter((r) => r.kind === "tools").length;
  const summary = summarizeToolGroup(items);
  const running = Boolean(summary.runningBlock);
  const [open, toggle] = useOpen(live);
  const rows = runs.map((run) =>
    run.kind === "thoughts" ? (
      run.items.map((it) => <ReasoningBlock key={it.index} text={it.block.text} />)
    ) : (
      <ToolRun key={run.key} run={run} live={live} jobsById={jobsById} theme={theme} onOpenFile={onOpenFile} toast={toast} />
    )
  );
  const current = live ? [...items].reverse().find((it) => it.block.type === "tool")?.block : null;
  const spoken = current && describeTool(current);
  const announce = spoken && spoken.icon !== "job" && <span className="sr-only" role="status">{spoken.verb}{/^(shell|agent)$/.test(spoken.icon) ? "" : ` ${spoken.target}`}</span>;
  if (toolRunCount < 2) return <div className="activity" data-live={running || undefined}>{announce}{rows}</div>;
  const changed = collectFileChanges([{ role: "assistant", blocks: items.map((it) => it.block) }]).files;
  return (
    <div className="activity" data-testid="tool-call-group" data-live={running || undefined}>
      {announce}
      <button type="button" onClick={toggle} aria-expanded={open} className="activity-row activity-head">
        <ChevronRight className={`w-3.5 h-3.5 shrink-0 activity-chevron ${open ? "rotate-90" : ""}`} aria-hidden="true" />
        <span className="activity-verb">{summary.total} işlem</span>
        <span className="activity-target">{summary.breakdown}</span>
        <span className="activity-meta">
          <Counts added={changed.reduce((n, f) => n + f.added, 0)} removed={changed.reduce((n, f) => n + f.removed, 0)} />
          {summary.errCount > 0 && <span className="text-[var(--danger-text)]">{summary.errCount} hata</span>}
          {!running && durationText(summary.totalDurMs) && <span className="tabular">{durationText(summary.totalDurMs)}</span>}
        </span>
      </button>
      {open && <div className="activity-reveal"><div className="activity-list">{rows}</div></div>}
    </div>
  );
}
