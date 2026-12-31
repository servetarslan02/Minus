import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Circle,
  FileDiff,
  Loader2,
  Lock,
  MoreVertical,
  Play,
  Square,
  Target,
  TerminalSquare,
  Trash2,
  Check,
  RefreshCw,
} from "lucide-react";
import { api } from "../../api.js";

const BG_TASK_TOOLS = new Set([
  "run_background_job",
  "spawn_subagent",
]);

/**
 * Sadece gerçekten arka planda başlatılan (run_background_job / spawn_subagent)
 * görevleri çıkarır; normal ön plan powershell komutlarını listeye doldurmaz.
 */
function extractSessionBgTasks(messages) {
  const ordered = [];
  const seenIdx = new Map();
  const list = Array.isArray(messages) ? messages : [];
  for (let i = 0; i < list.length; i++) {
    const m = list[i];
    if (m?.role !== "assistant") continue;
    for (let j = 0; j < (m.blocks || []).length; j++) {
      const b = m.blocks[j];
      if (b?.type !== "tool") continue;
      let name = String(b.name || "");
      let parsed = null;
      try {
        parsed = typeof b.args === "string" ? JSON.parse(b.args) : b.args;
      } catch {}
      if (name === "call_expert_tool" && parsed?.tool === "spawn_subagent") {
        name = "spawn_subagent";
        parsed = parsed.args || parsed;
      }
      if (!BG_TASK_TOOLS.has(name)) continue;

      const isRunning = b.done === false || b.partial === true;
      if (!isRunning) continue;

      const cmd = String(
        parsed?.command || parsed?.cmd || parsed?.prompt || parsed?.task || ""
      ).trim();
      const label =
        String(parsed?.label || parsed?.description || parsed?.title || "").trim() ||
        cmd.split(/\r?\n/)[0].slice(0, 72) ||
        (name === "run_background_job" ? "Arka plan komutu" : "Alt ajan görevi");
      const key = b.id || `${name}:${i}:${j}`;
      const entry = {
        id: key,
        label,
        command: cmd || label,
        status: "running",
        source: "session",
        seq: i * 1000 + j,
      };
      if (seenIdx.has(key)) {
        ordered[seenIdx.get(key)] = entry;
      } else {
        seenIdx.set(key, ordered.length);
        ordered.push(entry);
      }
    }
  }
  return ordered.sort((a, b) => b.seq - a.seq);
}

export default function OverviewPanel({
  hidden = false,
  theme = "dark",
  sessionId,
  messages = [],
  todos = [],
  streaming = false,
  fileSummary = { files: [], signature: "", totalMutations: 0 },
  revertedPaths = new Set(),
  goalSummary = "",
  goalConstraints = [],
  latestCheckpoint = null,
  onResumeCheckpoint,
  onOpenReview,
  onClearTodos,
  onAcceptAllChanges,
  toast,
}) {
  const isLight = theme === "light";
  const [planOpen, setPlanOpen] = useState(() => todos.length > 0);
  const [goalExpanded, setGoalExpanded] = useState(false);
  const [bgOpen, setBgOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [liveTasks, setLiveTasks] = useState([]);
  const menuRef = useRef(null);

  // Menü dışına tıklanınca kapat
  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (e) => {
      if (menuRef.current && !menuRef.current.contains(e.target)) {
        setMenuOpen(false);
      }
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  }, [menuOpen]);

  // Canlı arka plan görevlerini (/api/tool-tasks -> bg_jobs + aktif alt ajanlar) periyodik çek
  const fetchToolTasks = async () => {
    try {
      const res = await api("/api/tool-tasks");
      const rawBgJobs = Array.isArray(res?.bg_jobs) ? res.bg_jobs : [];
      const rawTasks = Array.isArray(res?.tasks)
        ? res.tasks
        : Array.isArray(res?.items)
          ? res.items
          : [];

      const out = [];
      const seen = new Set();

      // 1) Gerçek arka plan süreçleri (run_background_job / arka plana alınan komutlar)
      for (const j of rawBgJobs) {
        const st = String(j.status || "").toLowerCase();
        if (st !== "running" && st !== "queued") continue;
        const id = String(j.id || j.job_id || "").trim();
        if (!id || seen.has(id)) continue;
        seen.add(id);
        const cmd = String(j.command || "").trim();
        const firstLine = cmd.split(/\r?\n/)[0].slice(0, 72);
        out.push({
          id,
          label: firstLine || `Arka plan görevi (${id})`,
          command: cmd || id,
          status: st,
          startedAt: Number(j.started_at_ms || 0),
          source: "bg_job",
        });
      }

      // 2) Çalışan arka plan araç / alt ajan görevleri (spawn_subagent vb.)
      for (const t of rawTasks) {
        const st = String(t.status || "").toLowerCase();
        const tn = String(t.tool_name || t.tool || t.name || "");
        if ((st !== "running" && st !== "queued") || !BG_TASK_TOOLS.has(tn)) continue;
        const id = String(t.id || t.task_id || "").trim();
        if (!id || seen.has(id)) continue;
        seen.add(id);
        const rawName = String(
          t.title || t.command || t.tool_name || t.name || t.tool || id || "Görev"
        ).trim();
        const outFirst = String(t.output || "")
          .trim()
          .split(/\r?\n/)[0]
          .slice(0, 48);
        out.push({
          id,
          label: outFirst || rawName,
          command: outFirst ? `${rawName} — ${outFirst}` : rawName,
          status: st,
          startedAt: Number(t.started_at_ms || 0),
          source: "api",
        });
      }

      out.sort((a, b) => Number(b.startedAt || 0) - Number(a.startedAt || 0));
      setLiveTasks(out);
    } catch {
      // Sessizce geç (backend kapalıysa veya desteklemiyorsa)
    }
  };

  useEffect(() => {
    if (hidden) return;
    fetchToolTasks();
    const timer = setInterval(fetchToolTasks, streaming || bgOpen ? 3000 : 10000);
    return () => clearInterval(timer);
  }, [hidden, streaming, bgOpen, sessionId]);

  const bgTasks = useMemo(() => {
    const sessionTasks = extractSessionBgTasks(messages);
    const merged = [...liveTasks];
    const seenIds = new Set(merged.map((t) => t.id));
    for (const st of sessionTasks) {
      if (!seenIds.has(st.id)) {
        merged.push(st);
        seenIds.add(st.id);
      }
    }
    return merged;
  }, [liveTasks, messages]);

  // Aktif (geri alınmamış) dosya değişim istatistikleri
  const activeFiles = useMemo(
    () => (fileSummary?.files || []).filter((f) => !revertedPaths.has(f.path)),
    [fileSummary, revertedPaths]
  );

  const totalAdded = useMemo(
    () => activeFiles.reduce((acc, f) => acc + (Number(f.added) || 0), 0),
    [activeFiles]
  );
  const totalRemoved = useMemo(
    () => activeFiles.reduce((acc, f) => acc + (Number(f.removed) || 0), 0),
    [activeFiles]
  );

  // Plan istatistikleri
  const totalTodos = todos.length;
  const doneTodos = todos.filter((t) => String(t.durum || "").toLowerCase() === "bitti").length;
  const explicitRunning = todos.find((t) => String(t.durum || "").toLowerCase() === "devam");
  const implicitRunning =
    !explicitRunning && streaming
      ? todos.find((t) => String(t.durum || "").toLowerCase() !== "bitti")
      : null;
  const activeTodoId = (explicitRunning || implicitRunning)?.id || null;

  // Yeni plan ilk kez geldiğinde otomatik aç (kullanıcı manuel kapattıysa tekrar açmaya zorlama)
  const prevTotalTodosRef = useRef(totalTodos);
  useEffect(() => {
    if (prevTotalTodosRef.current === 0 && totalTodos > 0 && doneTodos < totalTodos) {
      setPlanOpen(true);
    }
    prevTotalTodosRef.current = totalTodos;
  }, [totalTodos, doneTodos]);

  const cancelTask = async (task) => {
    if (task.source !== "api" && task.source !== "bg_job") return;
    try {
      await api(`/api/tool-tasks/${encodeURIComponent(task.id)}/cancel`, { method: "POST" });
      setLiveTasks((prev) => prev.filter((t) => t.id !== task.id));
      toast?.("Arka plan görevi durduruldu.");
      fetchToolTasks();
    } catch (e) {
      toast?.(`Görev durdurulamadı: ${e.message}`, "err");
    }
  };

  if (hidden) return null;

  const cardBg = isLight
    ? "bg-[#f8f8f6]/95 border-[#18181b]/[0.11] text-[#18181b] shadow-[0_8px_28px_rgba(0,0,0,0.08)]"
    : "bg-[#141518]/96 border-white/[0.085] text-[#e6e8ee] shadow-[0_12px_36px_rgba(0,0,0,0.48)]";
  const dividerCls = isLight ? "border-[#18181b]/[0.08]" : "border-white/[0.07]";
  const mutedHeaderCls = isLight ? "text-[#636670]" : "text-[#8e939e]";
  const badgeCls = isLight
    ? "bg-[#18181b]/[0.07] text-[#454852]"
    : "bg-[#23252c] text-[#b4b9c4]";
  const activeItemBg = isLight
    ? "bg-[#18181b]/[0.06] hover:bg-[#18181b]/[0.09]"
    : "bg-[#22242a] hover:bg-[#282b33]";
  const rowHoverCls = isLight ? "hover:bg-[#18181b]/[0.045]" : "hover:bg-white/[0.045]";

  return (
    <aside
      data-testid="overview-panel"
      aria-label="Genel Bakış"
      className={`pointer-events-auto w-[268px] max-h-[calc(100vh-140px)] flex flex-col rounded-[14px] border select-none overflow-hidden transition-all duration-150 ${cardBg}`}
    >
      {/* Üst Başlık: Genel Bakış + ⋮ */}
      <div className="flex items-center justify-between px-3.5 pt-3 pb-2 shrink-0">
        <span className={`text-[12.5px] font-medium tracking-[-0.01em] ${mutedHeaderCls}`}>
          Genel Bakış
        </span>
        <div ref={menuRef} className="relative">
          <button
            type="button"
            onClick={() => setMenuOpen((v) => !v)}
            title="Genel Bakış seçenekleri"
            className={`w-6 h-6 rounded-lg inline-flex items-center justify-center transition cursor-pointer ${mutedHeaderCls} ${rowHoverCls}`}
          >
            <MoreVertical className="w-3.5 h-3.5" />
          </button>
          {menuOpen && (
            <div
              className={`absolute right-0 top-7 w-[196px] rounded-xl border py-1.5 z-50 ${
                isLight
                  ? "bg-white border-black/10 shadow-xl text-[#18181b]"
                  : "bg-[#1c1e24] border-white/[0.11] shadow-[0_14px_36px_rgba(0,0,0,0.65)] text-[#e6e8ee]"
              }`}
            >
              <button
                type="button"
                onClick={() => {
                  setMenuOpen(false);
                  fetchToolTasks();
                }}
                className={`w-full px-3 py-1.5 text-left text-[12px] inline-flex items-center gap-2 cursor-pointer transition ${rowHoverCls}`}
              >
                <RefreshCw className="w-3.5 h-3.5 opacity-75" />
                <span>Görevleri yenile</span>
              </button>
              {activeFiles.length > 0 && typeof onAcceptAllChanges === "function" && (
                <button
                  type="button"
                  onClick={() => {
                    setMenuOpen(false);
                    onAcceptAllChanges(fileSummary.totalMutations, fileSummary.signature);
                  }}
                  className={`w-full px-3 py-1.5 text-left text-[12px] inline-flex items-center gap-2 cursor-pointer transition ${rowHoverCls}`}
                >
                  <Check className="w-3.5 h-3.5 text-[#3fb950]" />
                  <span>Değişiklikleri onayla</span>
                </button>
              )}
              {totalTodos > 0 && typeof onClearTodos === "function" && (
                <button
                  type="button"
                  onClick={() => {
                    setMenuOpen(false);
                    onClearTodos();
                  }}
                  className={`w-full px-3 py-1.5 text-left text-[12px] inline-flex items-center gap-2 cursor-pointer transition text-[#f85149] ${rowHoverCls}`}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Planı temizle</span>
                </button>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Kaydırılabilir Gövde: İnceleme + Hedef + Plan + Arka plan görevleri birbirini ezmeden açılır */}
      <div className="flex-1 min-h-0 overflow-y-auto flex flex-col">
      {/* Ana Öğe: İnceleme */}
      <div className="px-2 pb-2.5 shrink-0">
        <button
          type="button"
          data-testid="overview-review-btn"
          onClick={() => onOpenReview?.(null)}
          className={`w-full flex items-center gap-2.5 px-2.5 py-2 rounded-[10px] text-left transition cursor-pointer ${
            activeFiles.length > 0 ? activeItemBg : rowHoverCls
          }`}
        >
          <FileDiff
            className={`w-[16px] h-[16px] shrink-0 ${
              isLight ? "text-[#1f2328]" : "text-[#dce0e8]"
            }`}
          />
          <span
            className={`text-[13.5px] font-medium tracking-[-0.01em] ${
              isLight ? "text-[#18181b]" : "text-[#f0f2f6]"
            }`}
          >
            İnceleme
          </span>
          {(totalAdded > 0 || totalRemoved > 0 || activeFiles.length > 0) && (
            <span className="inline-flex items-center gap-1.5 text-[12.5px] font-mono tabular font-medium">
              <span className="text-[#3fb950]">+{totalAdded}</span>
              <span className="text-[#f85149]">-{totalRemoved}</span>
            </span>
          )}
          {activeFiles.length > 0 && (
            <span className={`ml-auto text-[10.5px] font-mono tabular px-1.5 py-[1px] rounded-full shrink-0 ${badgeCls}`}>
              {activeFiles.length}
            </span>
          )}
          {streaming && activeFiles.length > 0 && (
            <span className="w-1.5 h-1.5 rounded-full bg-[#3b82f6] animate-pulse shrink-0" />
          )}
        </button>

        {activeFiles.length > 0 && (
          <div
            data-testid="overview-review-files"
            className="mt-1 px-0.5 max-h-[180px] overflow-y-auto space-y-0.5"
          >
            {activeFiles.map((f) => (
              <button
                key={f.path}
                type="button"
                title={f.path}
                onClick={() => onOpenReview?.(f.path)}
                className={`w-full flex items-center justify-between gap-2 px-2 py-1 rounded-lg text-left transition cursor-pointer ${rowHoverCls}`}
              >
                <span
                  className={`text-[11.5px] font-mono truncate min-w-0 flex-1 ${
                    isLight ? "text-[#27272a]" : "text-[#cfd4df]"
                  }`}
                >
                  {f.createdInSession && (
                    <span className="text-[#3fb950] mr-1" title="Yeni oluşturuldu">●</span>
                  )}
                  {f.name}
                </span>
                <span className="inline-flex items-center gap-1 text-[10.5px] font-mono tabular shrink-0">
                  {Number(f.added) > 0 && <span className="text-[#3fb950]">+{f.added}</span>}
                  {Number(f.removed) > 0 && <span className="text-[#f85149]">-{f.removed}</span>}
                </span>
              </button>
            ))}
          </div>
        )}
      </div>

      {/* Kilitli Hedef & Kısıt Özeti (Goal Persistence 2.0 — yalnızca hedef varsa) */}
      {Boolean(goalSummary && goalSummary.trim()) && (
        <div className={`border-t ${dividerCls} px-3.5 py-2 shrink-0`} data-testid="overview-goal-lock">
          <button
            type="button"
            onClick={() => setGoalExpanded((v) => !v)}
            title={goalSummary}
            className="w-full flex items-center gap-1.5 text-left cursor-pointer group"
          >
            <Target className="w-3.5 h-3.5 text-[#3b82f6] shrink-0" />
            <span
              className={`text-[12px] truncate flex-1 min-w-0 ${
                isLight ? "text-[#27272a]" : "text-[#d4d8e1]"
              }`}
            >
              {goalSummary}
            </span>
            {Array.isArray(goalConstraints) && goalConstraints.length > 0 && (
              <span className={`text-[10px] font-mono px-1.5 py-[1px] rounded-full shrink-0 ${badgeCls}`}>
                {goalConstraints.length} kısıt
              </span>
            )}
          </button>
          {goalExpanded && (
            <div className="mt-1.5 space-y-1 text-[11.5px] leading-snug">
              <div className={isLight ? "text-[#3f3f46]" : "text-[#b8becb]"}>{goalSummary}</div>
              {Array.isArray(goalConstraints) && goalConstraints.length > 0 && (
                <ul className={`space-y-0.5 pt-1 border-t ${isLight ? "border-black/[0.06]" : "border-white/[0.06]"}`}>
                  {goalConstraints.map((c, idx) => (
                    <li
                      key={`${idx}-${c.slice(0, 16)}`}
                      className={`text-[11px] flex items-start gap-1.5 ${
                        isLight ? "text-[#52525b]" : "text-[#9aa1b0]"
                      }`}
                    >
                      <span className="text-[#f0b44c] shrink-0">•</span>
                      <span>{c}</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </div>
      )}

      {/* Bölüm 2: Plan */}
      <div className={`border-t ${dividerCls} flex flex-col shrink-0`}>
        <button
          type="button"
          data-testid="overview-plan-toggle"
          aria-expanded={planOpen}
          onClick={() => setPlanOpen((v) => !v)}
          className={`w-full flex items-center gap-2 px-3.5 py-2.5 text-left transition cursor-pointer shrink-0 ${rowHoverCls}`}
        >
          <span className={`text-[13px] font-medium ${mutedHeaderCls}`}>Plan</span>
          <span
            className={`text-[11px] font-mono tabular px-2 py-[1px] rounded-full leading-tight ${badgeCls}`}
          >
            {totalTodos > 0 ? `${doneTodos}/${totalTodos}` : "0"}
          </span>
          {planOpen ? (
            <ChevronDown className={`w-3.5 h-3.5 ${mutedHeaderCls}`} />
          ) : (
            <ChevronRight className={`w-3.5 h-3.5 ${mutedHeaderCls}`} />
          )}
        </button>

        {planOpen && (
          <div data-testid="overview-plan-list" className="px-2 pb-2.5 max-h-[220px] overflow-y-auto space-y-0.5">
            {totalTodos === 0 ? (
              <div className={`px-2 py-1 text-[12px] ${mutedHeaderCls} opacity-75`}>
                Aktif plan adımı yok
              </div>
            ) : (
              todos.map((item) => {
                const st = String(item.durum || "bekliyor").toLowerCase();
                const isDone = st === "bitti";
                const isFailed = st === "hatali" || st === "failed";
                const doneSet = new Set(
                  todos
                    .filter((x) => String(x.durum || "").toLowerCase() === "bitti")
                    .map((x) => x.id)
                );
                const unmetDeps = Array.isArray(item.depends_on)
                  ? item.depends_on.filter((d) => !doneSet.has(d))
                  : [];
                const isLocked = !isDone && !isFailed && unmetDeps.length > 0;
                const isRunning = !isDone && !isFailed && !isLocked && item.id === activeTodoId;
                return (
                  <div
                    key={item.id}
                    data-todo-status={isFailed ? "failed" : isLocked ? "locked" : st}
                    title={
                      isFailed && item.error
                        ? `Hata: ${item.error}`
                        : isLocked
                          ? `Bekleniyor: ${unmetDeps.join(", ")}`
                          : undefined
                    }
                    className={`flex items-start gap-2 px-2 py-1.5 rounded-lg transition ${rowHoverCls} ${
                      isLocked ? "opacity-55" : ""
                    }`}
                  >
                    <span className="mt-[2px] shrink-0">
                      {isDone ? (
                        <CheckCircle2 className="w-3.5 h-3.5 text-[#3fb950]" />
                      ) : isFailed ? (
                        <AlertCircle className="w-3.5 h-3.5 text-[#f85149]" />
                      ) : isLocked ? (
                        <Lock className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                      ) : isRunning ? (
                        <Loader2 className="w-3.5 h-3.5 text-[#5b7cfa] animate-spin" />
                      ) : (
                        <Circle className={`w-3.5 h-3.5 ${mutedHeaderCls} opacity-60`} />
                      )}
                    </span>
                    <span
                      className={`text-[12.5px] leading-snug break-words flex-1 min-w-0 ${
                        isDone
                          ? `${mutedHeaderCls} line-through opacity-75`
                          : isFailed
                            ? "text-[#f85149]"
                            : isLight
                              ? "text-[#1f2328]"
                              : "text-[#dcdfe6]"
                      }`}
                    >
                      {item.aciklama}
                    </span>
                  </div>
                );
              })
            )}
          </div>
        )}
      </div>

      {/* Kesintili Checkpoint: Tek tıkla kaldığın yerden devam et */}
      {!streaming &&
        latestCheckpoint &&
        ["running", "cancelled", "interrupted", "error"].includes(
          String(latestCheckpoint.status || "").toLowerCase()
        ) &&
        typeof onResumeCheckpoint === "function" && (
          <div className={`border-t ${dividerCls} px-3 py-2 shrink-0`}>
            <button
              type="button"
              data-testid="overview-resume-btn"
              onClick={() => onResumeCheckpoint()}
              className="w-full flex items-center justify-center gap-1.5 px-2.5 py-1.5 rounded-[9px] bg-[#2563eb] hover:bg-[#1d4ed8] text-white text-[12px] font-medium transition cursor-pointer"
            >
              <Play className="w-3.5 h-3.5 fill-current shrink-0" />
              <span>Kaldığın yerden devam et</span>
            </button>
          </div>
        )}

      {/* Bölüm 3: Arka plan görevleri */}
      <div className={`border-t ${dividerCls} flex flex-col shrink-0`}>
        <button
          type="button"
          data-testid="overview-bg-toggle"
          aria-expanded={bgOpen}
          onClick={() => setBgOpen((v) => !v)}
          className={`w-full flex items-center gap-2 px-3.5 py-2.5 text-left transition cursor-pointer shrink-0 ${rowHoverCls}`}
        >
          <span className={`text-[13px] font-medium ${mutedHeaderCls}`}>
            Arka plan görevleri
          </span>
          <span
            className={`text-[11px] font-mono tabular px-2 py-[1px] rounded-full leading-tight ${badgeCls}`}
          >
            {bgTasks.length}
          </span>
          {bgOpen ? (
            <ChevronDown className={`w-3.5 h-3.5 ${mutedHeaderCls}`} />
          ) : (
            <ChevronRight className={`w-3.5 h-3.5 ${mutedHeaderCls}`} />
          )}
        </button>

        {bgOpen && (
          <div data-testid="overview-bg-list" className="px-2 pb-2.5 max-h-[220px] overflow-y-auto space-y-0.5">
            {bgTasks.length === 0 ? (
              <div className={`px-2 py-1 text-[12px] ${mutedHeaderCls} opacity-75`}>
                Arka plan görevi yok
              </div>
            ) : (
              bgTasks.map((task) => {
                const running = task.status === "running" || task.status === "queued";
                return (
                  <div
                    key={task.id}
                    data-testid={`overview-bg-item-${task.id}`}
                    title={task.command || task.label}
                    className={`group flex items-center gap-2 px-2 py-1.5 rounded-lg transition ${rowHoverCls}`}
                  >
                    <TerminalSquare
                      className={`w-3.5 h-3.5 shrink-0 ${
                        running ? "text-[#3fb950]" : mutedHeaderCls
                      }`}
                    />
                    <span
                      className={`flex-1 min-w-0 text-[12.5px] truncate ${
                        isLight ? "text-[#1f2328]" : "text-[#dcdfe6]"
                      }`}
                    >
                      {task.label}
                    </span>
                    {running && (
                      <span className="w-1.5 h-1.5 rounded-full bg-[#3fb950] animate-pulse shrink-0" />
                    )}
                    {running && (task.source === "bg_job" || task.source === "api") && (
                      <button
                        type="button"
                        data-testid={`overview-bg-stop-${task.id}`}
                        onClick={(e) => {
                          e.stopPropagation();
                          cancelTask(task);
                        }}
                        title="Görevi durdur"
                        aria-label="Görevi durdur"
                        className="w-6 h-6 rounded-md inline-flex items-center justify-center text-[#f85149] hover:bg-[#f85149]/15 transition cursor-pointer shrink-0"
                      >
                        <Square className="w-3 h-3 fill-current" />
                      </button>
                    )}
                  </div>
                );
              })
            )}
          </div>
        )}
      </div>
      </div>
    </aside>
  );
}
