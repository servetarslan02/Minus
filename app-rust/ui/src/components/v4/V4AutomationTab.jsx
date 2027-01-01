import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useEffectEvent, useState } from "react";
import { api } from "../../api.js";
import ScheduledTaskRow from "./ScheduledTaskRow.jsx";
import { Button } from "../ui.jsx";
import { Empty, Field, Many, Module, More, Output, Row } from "../settings/kit.jsx";
import { WEEKDAYS, cronOf, cronText } from "../../utils/cron.js";

const GIT_OPS = [["status", "Durum"], ["diff", "Farklar"], ["log", "Geçmiş"], ["branch", "Dallar"]];
const KINDS = {
  prompt: { label: "Modele yaptır", field: "Modele ne söylensin", hint: "Dünkü notlarımı özetle" },
  rag_sync: { label: "Belgeleri güncelle", field: "Klasör", hint: "Boşsa notlar klasörü" },
  health: { label: "Sağlık kontrolü", field: "Not", hint: "İsteğe bağlı" },
};
const NEW_TASK = { name: "", every: "day", time: "09:00", day: "1", cron: "", at: "", action_kind: "prompt", prompt: "" };

/** `part`: "schedule" sayfanın kendisi, "git" ve "import" başka sayfalara yerleşen bölümler. */
export default function V4AutomationTab({ part = "schedule", toast, onStatusChange }) {
  const [tasks, setTasks] = useState([]);
  const [taskForm, setTaskForm] = useState(NEW_TASK);

  const [toolTasks, setToolTasks] = useState([]);

  const [gitPath, setGitPath] = useState("");
  const [gitOut, setGitOut] = useState("");

  const [mcpRaw, setMcpRaw] = useState("");

  const [busy, setBusy] = useState({});

  const loadAll = async () => {
    const results = await Promise.allSettled([
      api("/api/scheduled-tasks"),
      api("/api/tool-tasks"),
    ]);
    if (results[0].status === "fulfilled") setTasks(results[0].value?.tasks || []);
    if (results[1].status === "fulfilled") setToolTasks(results[1].value?.tasks || []);
    const failed = results.find((r) => r.status === "rejected");
    if (failed) {
      toast?.(`Otomasyon verileri yüklenemedi: ${failed.reason?.message || "Ağ hatası"}`, "err");
    }
  };

  const refreshAll = useEffectEvent(loadAll);
  useEffect(() => {
    if (part === "schedule") refreshAll();
  }, [part]);

  // Çalışan görev bitince satırı ve geçmişi kendiliğinden tazelenir.
  const anyRunning = part === "schedule" && tasks.some((t) => t.running);
  useEffect(() => {
    if (!anyRunning) return;
    const timer = setInterval(() => {
      if (!document.hidden) api("/api/scheduled-tasks").then((r) => r.ok && setTasks(r.tasks)).catch(() => {});
    }, 3000);
    return () => clearInterval(timer);
  }, [anyRunning]);

  const createTask = async () => {
    if (!taskForm.name.trim()) return toast?.("Görev adı gerekli.", "err");
    const sched = cronOf(taskForm);
    if (taskForm.every === "once" && !sched) return toast?.("Gün ve saat seç.", "err");
    if (taskForm.every === "cron" && sched.split(" ").filter(Boolean).length !== 5) {
      return toast?.("Cron ifadesi beş bölümden oluşmalı, örneğin 0 9 * * *", "err");
    }
    const rawVal = taskForm.prompt.trim();
    const payload =
      taskForm.action_kind === "rag_sync"
        ? rawVal
          ? { root: rawVal }
          : {}
        : rawVal
          ? { prompt: rawVal }
          : {};
    setBusy((b) => ({ ...b, task: true }));
    try {
      const r = await api("/api/scheduled-tasks", {
        method: "POST",
        body: JSON.stringify({
          name: taskForm.name.trim(),
          schedule: sched,
          action_kind: taskForm.action_kind,
          payload,
        }),
      });
      if (r.ok) {
        setTaskForm(NEW_TASK);
        toast?.(`Görev eklendi: ${cronText(sched)}.`);
        loadAll();
        onStatusChange?.();
      } else {
        toast?.(r.error || "Oluşturulamadı.", "err");
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, task: false }));
    }
  };

  const deleteTask = async (id) => {
    const key = `del_task_${id}`;
    if (busy[key]) return;
    const ok = await confirmAction({
      title: "Görevi Sil",
      description: "Bu zamanlanmış görevi silmek istediğinize emin misiniz?",
      confirmText: "Sil",
      tone: "danger",
    });
    if (!ok) return;
    setBusy((b) => ({ ...b, [key]: true }));
    try {
      await api(`/api/scheduled-tasks/${encodeURIComponent(id)}`, { method: "DELETE" });
      toast?.("Görev silindi.");
      loadAll();
      onStatusChange?.();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, [key]: false }));
    }
  };

  const cancelToolTask = async (id) => {
    const key = `cancel_tool_${id}`;
    if (busy[key]) return;
    setBusy((b) => ({ ...b, [key]: true }));
    try {
      const r = await api(`/api/tool-tasks/${encodeURIComponent(id)}/cancel`, { method: "POST" });
      toast?.(r.cancelled ? "Araç görevi iptal edildi." : "Görev zaten bitmiş.");
      loadAll();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, [key]: false }));
    }
  };

  const toggleTask = async (task) => {
    const key = `toggle_task_${task.id}`;
    if (busy[key]) return;
    setBusy((b) => ({ ...b, [key]: true }));
    try {
      const next = !task.enabled;
      const r = await api(`/api/scheduled-tasks/${encodeURIComponent(task.id)}/toggle`, {
        method: "POST",
        body: JSON.stringify({ enabled: next }),
      });
      if (r.ok) {
        toast?.(next ? "Görev aktifleştirildi." : "Görev duraklatıldı.");
        loadAll();
      } else {
        toast?.(r.error || "Değiştirilemedi.", "err");
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, [key]: false }));
    }
  };

  const runGit = async (op) => {
    setBusy((b) => ({ ...b, git: true }));
    try {
      const body = { op };
      if (gitPath.trim()) body.path = gitPath.trim();
      const r = await api("/api/project/git", {
        method: "POST",
        body: JSON.stringify(body),
      });
      if (r.ok) {
        const out = (r.stdout || r.output || "").trim();
        setGitOut(out || "Değişiklik yok.");
      } else {
        setGitOut(r.stderr || r.error || JSON.stringify(r, null, 2));
      }
    } catch (e) {
      setGitOut(`Hata: ${e.message}`);
    } finally {
      setBusy((b) => ({ ...b, git: false }));
    }
  };

  const importMcp = async () => {
    if (!mcpRaw.trim()) return toast?.("MCP JSON veya CLI komutu yapıştır.", "err");
    setBusy((b) => ({ ...b, mcp: true }));
    try {
      const r = await api("/api/mcp/import", {
        method: "POST",
        body: JSON.stringify({ config: mcpRaw }),
      });
      if (r.ok) {
        setMcpRaw("");
        toast?.(`${(r.imported || []).length} MCP sunucusu içe aktarıldı.`);
        onStatusChange?.();
      } else {
        toast?.(r.error || "İçe aktarma başarısız.", "err");
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, mcp: false }));
    }
  };

  if (part === "git") {
    return (
      <Module id="project" sub="Yalnız okur, bir şey değiştirmez">
        <div data-setting="git" className="flex flex-col gap-3 pt-3">
          <input value={gitPath} aria-label="Proje klasörü" onChange={(e) => setGitPath(e.target.value)} placeholder="Proje klasörü, boşsa Minus'un kendisi" className="ui-input font-mono !text-[12.5px]" />
          <div className="set-actions">{GIT_OPS.map(([op, label]) => <Button key={op} disabled={busy.git} onClick={() => runGit(op)}>{label}</Button>)}</div>
          {gitOut && <Output text={gitOut} className="max-h-64" />}
        </div>
      </Module>
    );
  }
  if (part === "import") {
    return (
      <Module id="mcp-from" sub="Claude Desktop ya da Cursor ayarı, veya claude mcp add komutu">
        <div className="set-form" data-setting="mcp-import">
          <Field label="Ayar ya da komut">
            <textarea rows={4} spellCheck={false} value={mcpRaw} onChange={(e) => setMcpRaw(e.target.value)} placeholder="claude mcp add github npx -y @modelcontextprotocol/server-github" className="ui-input font-mono !text-[12.5px]" />
          </Field>
          <div className="flex justify-end">
            <Button variant="primary" disabled={busy.mcp || !mcpRaw.trim()} onClick={importMcp}>İçe aktar</Button>
          </div>
        </div>
      </Module>
    );
  }
  const setPlan = (patch) => setTaskForm((f) => ({ ...f, ...patch }));
  return (
    <div className="set-cols">
      <div className="set-col">
      <Module id="tasks" sub={tasks.length ? `${tasks.length} görevin ${tasks.filter((t) => t.enabled).length} tanesi açık` : "Henüz görev yok"} actions={<Button variant="ghost" onClick={loadAll}>Yenile</Button>}>
        <div data-setting="schedule-list">
        {tasks.length === 0 && <Empty title="İlk görevini Görev ekle kartından kur" />}
        <Many items={tasks} noun="görev" text={(t) => t.name} render={(t) => (
          <ScheduledTaskRow key={t.id} task={t} busy={busy[`toggle_task_${t.id}`]} onToggle={toggleTask} onDelete={deleteTask} onChanged={loadAll} toast={toast} />
        )} />
        </div>
      </Module>
      </div>
      <div className="set-col">
      <Module id="task-new" sub="Minus açıkken belirlediğin saatte çalışır">
        <form className="set-form" data-setting="schedule" onSubmit={(e) => { e.preventDefault(); createTask(); }}>
          <Field label="Adı" span={3}>
            <input value={taskForm.name} onChange={(e) => setPlan({ name: e.target.value })} placeholder="Sabah özeti" className="ui-input" />
          </Field>
          <Field label="Ne yapsın" span={3}>
            <select value={taskForm.action_kind} onChange={(e) => setPlan({ action_kind: e.target.value })} className="ui-input">
              {Object.entries(KINDS).map(([v, k]) => <option key={v} value={v}>{k.label}</option>)}
            </select>
          </Field>
          <Field label="Ne sıklıkla" span={taskForm.every === "week" ? 2 : 3}>
            <select value={taskForm.every} onChange={(e) => setPlan({ every: e.target.value })} className="ui-input">
              <option value="once">Bir kez</option>
              <option value="day">Her gün</option>
              <option value="workday">Hafta içi</option>
              <option value="week">Haftada bir</option>
              <option value="hour">Her saat</option>
              <option value="cron">Cron ile</option>
            </select>
          </Field>
          {taskForm.every === "week" && (
            <Field label="Gün" span={2}>
              <select value={taskForm.day} onChange={(e) => setPlan({ day: e.target.value })} className="ui-input">
                {WEEKDAYS.map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}
              </select>
            </Field>
          )}
          {taskForm.every === "once" && (
            <Field label="Gün ve saat" span={3}>
              <input type="datetime-local" value={taskForm.at} onChange={(e) => setPlan({ at: e.target.value })} className="ui-input" />
            </Field>
          )}
          {taskForm.every === "cron" ? (
            <Field label="Cron" span={3}>
              <input value={taskForm.cron} onChange={(e) => setPlan({ cron: e.target.value })} placeholder="0 9 * * *" className="ui-input font-mono" />
            </Field>
          ) : (
            !["hour", "once"].includes(taskForm.every) && (
              <Field label="Saat" span={taskForm.every === "week" ? 2 : 3}>
                <input type="time" value={taskForm.time} onChange={(e) => setPlan({ time: e.target.value })} className="ui-input" />
              </Field>
            )
          )}
          <Field label={KINDS[taskForm.action_kind].field}>
            <input value={taskForm.prompt} onChange={(e) => setPlan({ prompt: e.target.value })} placeholder={KINDS[taskForm.action_kind].hint} className="ui-input" />
          </Field>
          <div className="flex justify-end">
            <Button type="submit" variant="primary" disabled={busy.task || !taskForm.name.trim()}>Görevi ekle</Button>
          </div>
        </form>
      </Module>
      <Module id="running" sub={toolTasks.some((t) => t.status === "running") ? `${toolTasks.filter((t) => t.status === "running").length} araç çalışıyor` : "Şu an çalışan yok"}>
        <div data-setting="background">
          {toolTasks.length === 0 && <p className="set-note">Uzun süren araçlar burada görünür, istersen durdurursun.</p>}
          <More items={toolTasks} first={8} noun="araç" render={(tt, i) => (
            <Row key={tt.id || i} title={tt.tool_name || tt.name || tt.id} desc={{ running: "Çalışıyor", completed: "Bitti", failed: "Başarısız", cancelled: "Durduruldu" }[tt.status] || tt.status}>
              {tt.status === "running" && <Button variant="danger" onClick={() => cancelToolTask(tt.id)}>Durdur</Button>}
            </Row>
          )} />
        </div>
      </Module>
      </div>
    </div>
  );
}
