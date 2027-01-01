import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useEffectEvent, useState } from "react";
import { Trash2 } from "lucide-react";
import { api } from "../../api.js";
import { Button } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { Empty, Field, Many, Module, More, Output, Row, Switch } from "../settings/kit.jsx";
import { WEEKDAYS, cronOf, cronText } from "../../utils/cron.js";

const GIT_OPS = [["status", "Durum"], ["diff", "Farklar"], ["log", "Geçmiş"], ["branch", "Dallar"]];
const KINDS = {
  prompt: { label: "Modele yaptır", field: "Modele ne söylensin", hint: "Dünkü notlarımı özetle" },
  rag_sync: { label: "Belgeleri güncelle", field: "Klasör", hint: "Boşsa notlar klasörü" },
  health: { label: "Sağlık kontrolü", field: "Not", hint: "İsteğe bağlı" },
};
const NEW_TASK = { name: "", every: "day", time: "09:00", day: "1", cron: "", action_kind: "prompt", prompt: "" };

/** `part`: "schedule" sayfanın kendisi, "git" ve "import" başka sayfalara yerleşen bölümler. */
export default function V4AutomationTab({ part = "schedule", toast, onStatusChange }) {
  const [tasks, setTasks] = useState([]);
  const [taskForm, setTaskForm] = useState(NEW_TASK);

  const [toolTasks, setToolTasks] = useState([]);
  const [queue, setQueue] = useState([]);
  const [qText, setQText] = useState("");

  const [gitPath, setGitPath] = useState("");
  const [gitOut, setGitOut] = useState("");

  const [mcpRaw, setMcpRaw] = useState("");

  const [busy, setBusy] = useState({});

  const loadAll = async () => {
    const results = await Promise.allSettled([
      api("/api/scheduled-tasks"),
      api("/api/tool-tasks"),
      api("/api/queue/default"),
    ]);
    if (results[0].status === "fulfilled") setTasks(results[0].value?.tasks || []);
    if (results[1].status === "fulfilled") setToolTasks(results[1].value?.tasks || []);
    if (results[2].status === "fulfilled") setQueue(results[2].value?.items || []);
    const failed = results.find((r) => r.status === "rejected");
    if (failed) {
      toast?.(`Otomasyon verileri yüklenemedi: ${failed.reason?.message || "Ağ hatası"}`, "err");
    }
  };

  const refreshAll = useEffectEvent(loadAll);
  useEffect(() => {
    if (part === "schedule") refreshAll();
  }, [part]);

  const createTask = async () => {
    if (!taskForm.name.trim()) return toast?.("Görev adı gerekli.", "err");
    const sched = cronOf(taskForm);
    if (sched.split(/\s+/).filter(Boolean).length !== 5) {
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

  const enqueuePrompt = async () => {
    if (!qText.trim()) return;
    setBusy((b) => ({ ...b, queue: true }));
    try {
      await api("/api/queue/default", {
        method: "POST",
        body: JSON.stringify({ content: qText.trim() }),
      });
      setQText("");
      toast?.("Mesaj kuyruğa eklendi.");
      loadAll();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, queue: false }));
    }
  };

  const popQueueItem = async () => {
    setBusy((b) => ({ ...b, queue: true }));
    try {
      const r = await api("/api/queue/default/pop", { method: "POST" });
      if (r.item) {
        toast?.(`Kuyruktan alındı (#${r.item.id}): ${r.item.content}`);
      } else {
        toast?.("Kuyruk zaten boş.");
      }
      loadAll();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, queue: false }));
    }
  };

  const deleteQueueItem = async (id) => {
    const key = `del_q_${id}`;
    if (busy[key]) return;
    const ok = await confirmAction({
      title: "Kuyruk Öğesini Sil",
      description: "Bu kuyruk öğesini silmek istediğinize emin misiniz?",
      confirmText: "Sil",
      tone: "danger",
    });
    if (!ok) return;
    setBusy((b) => ({ ...b, [key]: true }));
    try {
      await api(`/api/queue/default/${encodeURIComponent(id)}`, { method: "DELETE" });
      toast?.("Kuyruk öğesi silindi.");
      loadAll();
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
          <input value={gitPath} aria-label="Proje klasörü" onChange={(e) => setGitPath(e.target.value)} placeholder="Proje klasörü, boşsa Minus'un kendisi" className="ui-input !h-[34px] font-mono !text-[12.5px]" />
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
        {tasks.length === 0 && <Empty title="Henüz görev yok" desc="Görev ekle kartından ilkini kurabilirsin." />}
        <Many items={tasks} noun="görev" text={(t) => t.name} render={(t) => {
          let detail = "";
          try {
            const p = JSON.parse(t.payload_json || "{}");
            detail = p.root || p.prompt || "";
          } catch {}
          const failed = t.last_status && !["idle", "ok"].includes(t.last_status);
          return (
            <Row key={t.id} title={t.name} desc={[cronText(t.schedule), KINDS[t.action_kind]?.label || t.action_kind, detail].filter(Boolean).join(". ")}>
              {t.last_status && t.last_status !== "idle" && <span className="set-tag" data-tone={failed ? "bad" : "good"}>{failed ? "Son çalışma başarısız" : "Son çalışma başarılı"}</span>}
              <PanelButton icon={Trash2} label={`${t.name} görevini sil`} danger onClick={() => deleteTask(t.id)} />
              <Switch label={`${t.name} açık`} checked={t.enabled} disabled={busy[`toggle_task_${t.id}`]} onChange={() => toggleTask(t)} />
            </Row>
          );
        }} />
        </div>
      </Module>
      <Module id="running" sub={toolTasks.some((t) => t.status === "running") ? `${toolTasks.filter((t) => t.status === "running").length} araç çalışıyor` : "Şu an çalışan yok"}>
        <div data-setting="background">
          {toolTasks.length === 0 && <p className="set-note py-3">Şu an çalışan yok.</p>}
          <More items={toolTasks} first={8} noun="araç" render={(tt, i) => (
            <Row key={tt.id || i} title={tt.tool_name || tt.name || tt.id} desc={{ running: "Çalışıyor", completed: "Bitti", failed: "Başarısız", cancelled: "Durduruldu" }[tt.status] || tt.status}>
              {tt.status === "running" && <Button variant="danger" onClick={() => cancelToolTask(tt.id)}>Durdur</Button>}
            </Row>
          )} />
        </div>
      </Module>
      </div>
      <div className="set-col">
      <Module id="task-new" sub="Minus açıkken belirlediğin saatte çalışır">
        <form className="set-form" data-setting="schedule" onSubmit={(e) => { e.preventDefault(); createTask(); }}>
          <Field label="Adı" span={4}>
            <input value={taskForm.name} onChange={(e) => setPlan({ name: e.target.value })} placeholder="Sabah özeti" className="ui-input" />
          </Field>
          <Field label="Ne yapsın" span={3}>
            <select value={taskForm.action_kind} onChange={(e) => setPlan({ action_kind: e.target.value })} className="ui-input">
              {Object.entries(KINDS).map(([v, k]) => <option key={v} value={v}>{k.label}</option>)}
            </select>
          </Field>
          <Field label="Ne sıklıkla" span={taskForm.every === "week" ? 2 : 3}>
            <select value={taskForm.every} onChange={(e) => setPlan({ every: e.target.value })} className="ui-input">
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
          {taskForm.every === "cron" ? (
            <Field label="Cron" span={2}>
              <input value={taskForm.cron} onChange={(e) => setPlan({ cron: e.target.value })} placeholder="0 9 * * *" className="ui-input font-mono" />
            </Field>
          ) : (
            taskForm.every !== "hour" && (
              <Field label="Saat" span={taskForm.every === "week" ? 2 : 2}>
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
      <Module id="messages" sub={queue.length ? `${queue.length} mesaj sırada` : "Sırada mesaj yok"} actions={queue.length > 0 && <Button disabled={busy.queue} onClick={popQueueItem}>Sıradakini al</Button>}>
        <form data-setting="queue" className="flex gap-2 border-b border-[var(--border-subtle)] py-3" onSubmit={(e) => { e.preventDefault(); if (!busy.queue) enqueuePrompt(); }}>
          <input value={qText} aria-label="Kuyruğa mesaj ekle" onChange={(e) => setQText(e.target.value)} placeholder="Sıraya mesaj ekle" className="ui-input !h-[34px] min-w-0 flex-1" />
          <Button type="submit" className="!h-[34px]" disabled={busy.queue || !qText.trim()}>Ekle</Button>
        </form>
        <More items={queue} first={8} noun="mesaj" render={(it) => (
          <div key={it.id} className="set-item py-1.5">
            <span className="min-w-0 flex-1 break-words leading-5">{it.content}</span>
            <PanelButton icon={Trash2} label="Kuyruktan sil" danger onClick={() => deleteQueueItem(it.id)} />
          </div>
        )} />
      </Module>
      </div>
    </div>
  );
}
