import React, { useEffect, useEffectEvent, useState } from "react";
import { CalendarClock, Plus } from "lucide-react";
import { api } from "../../../api.js";
import { confirmAction } from "../../../utils/app/confirmDialog.js";
import { WEEKDAYS, cronOf, cronText } from "../../../utils/features/cron.js";
import { Button } from "../../common/ui.jsx";
import { PillGroup } from "../common/SettingControls.jsx";
import { EmptyState, Field, PageActions, Row, Section, Tag } from "../common/StudioPrimitives.jsx";
import ScheduledTaskRow from "./ScheduledTaskRow.jsx";

const EVERY = [["day", "Her gün"], ["workday", "Hafta içi"], ["week", "Haftada bir"], ["hour", "Her saat"], ["once", "Bir kez"], ["cron", "Cron ifadesi"]];
const KINDS = [{ value: "prompt", label: "Asistana iş ver" }, { value: "rag_sync", label: "Belgeleri güncelle" }, { value: "health", label: "Sağlık kontrolü" }];
const NEW_TASK = { name: "", every: "day", time: "09:00", day: "1", cron: "", at: "", action_kind: "prompt", prompt: "" };
const TOOL_STATE = { completed: ["on", "Bitti"], failed: ["bad", "Hata"], running: ["warn", "Çalışıyor"], cancelled: ["off", "Durduruldu"] };

function TaskForm({ form, set, busy, onCreate, onClose }) {
  const kind = form.action_kind;
  return (
    <Section title="Yeni görev">
      <div className="st-form">
        <Field label="Görevin adı" className="is-full"><input autoFocus className="ui-input" value={form.name} onChange={(e) => set({ name: e.target.value })} placeholder="Sabah özeti" /></Field>
        <div className="is-full"><PillGroup label="Yapılacak iş" value={kind} onChange={(v) => set({ action_kind: v })} options={KINDS} /></div>
        {kind === "prompt" && <Field label="Asistana ne söylensin?" className="is-full"><textarea className="ui-input min-h-[84px] resize-y" value={form.prompt} onChange={(e) => set({ prompt: e.target.value })} placeholder="Dünkü notlarımı özetle ve bugün yapılacakları çıkar" /></Field>}
        {kind === "rag_sync" && <Field label="Klasör" hint="Boş bırakırsan notlar klasörü güncellenir." className="is-full"><input className="ui-input" value={form.prompt} onChange={(e) => set({ prompt: e.target.value })} placeholder="C:\Belgeler" /></Field>}
        <Field label="Ne zaman?">
          <select className="ui-input" value={form.every} onChange={(e) => set({ every: e.target.value })}>{EVERY.map(([id, label]) => <option key={id} value={id}>{label}</option>)}</select>
        </Field>
        {form.every === "week" && <Field label="Gün"><select className="ui-input" value={form.day} onChange={(e) => set({ day: e.target.value })}>{WEEKDAYS.map((d) => <option key={d.value} value={d.value}>{d.label}</option>)}</select></Field>}
        {form.every === "once" ? (
          <Field label="Gün ve saat"><input type="datetime-local" className="ui-input" value={form.at} onChange={(e) => set({ at: e.target.value })} /></Field>
        ) : form.every === "cron" ? (
          <Field label="Cron ifadesi" hint="Dakika, saat, gün, ay, haftanın günü"><input className="ui-input font-mono" value={form.cron} onChange={(e) => set({ cron: e.target.value })} placeholder="0 9 * * *" /></Field>
        ) : (
          <Field label={form.every === "hour" ? "Saatin kaçıncı dakikasında" : "Saat"} hint={form.every === "hour" ? "Yalnız dakikası kullanılır." : undefined}><input type="time" className="ui-input" value={form.time} onChange={(e) => set({ time: e.target.value })} /></Field>
        )}
      </div>
      <div className="st-acts justify-end mt-5">
        <Button size="md" variant="ghost" onClick={onClose}>Vazgeç</Button>
        <Button size="md" variant="primary" disabled={busy} onClick={onCreate}>{busy ? "Ekleniyor…" : "Görevi ekle"}</Button>
      </div>
    </Section>
  );
}

export default function SchedulePage({ toast, tick }) {
  const [tasks, setTasks] = useState(null);
  const [toolTasks, setToolTasks] = useState([]);
  const [taskForm, setTaskForm] = useState(null);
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
    refreshAll();
  }, [tick]);

  // Çalışan görev bitince satırı ve geçmişi kendiliğinden tazelenir.
  const anyRunning = (tasks || []).some((t) => t.running);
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
        setTaskForm(null);
        toast?.(`Görev eklendi: ${cronText(sched)}.`);
        loadAll();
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
      title: "Görevi sil",
      description: "Görev ve çalışma geçmişi silinecek.",
      confirmText: "Sil",
      tone: "danger",
    });
    if (!ok) return;
    setBusy((b) => ({ ...b, [key]: true }));
    try {
      await api(`/api/scheduled-tasks/${encodeURIComponent(id)}`, { method: "DELETE" });
      toast?.("Görev silindi.");
      loadAll();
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
        toast?.(next ? "Görev sürdürülüyor." : "Görev duraklatıldı.");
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

  const startForm = () => setTaskForm(NEW_TASK);
  return (
    <>
      <PageActions>{!taskForm && <Button size="md" variant="primary" onClick={startForm}><Plus className="w-4 h-4" /> Yeni görev</Button>}</PageActions>
      {taskForm && <TaskForm form={taskForm} set={(patch) => setTaskForm((f) => ({ ...f, ...patch }))} busy={busy.task} onCreate={createTask} onClose={() => setTaskForm(null)} />}
      {tasks && !tasks.length && !taskForm && <EmptyState icon={CalendarClock} title="Zamanlanmış görev yok" desc="Asistan her sabah notlarını özetlesin ya da belgelerini güncellesin; sen başında olmasan da çalışır." action={<Button size="md" variant="primary" onClick={startForm}>İlk görevi kur</Button>} />}
      {tasks?.length > 0 && (
        <div className="st-list">
          {tasks.map((t) => <ScheduledTaskRow key={t.id} task={t} onToggle={toggleTask} onDelete={deleteTask} onChanged={loadAll} toast={toast} />)}
        </div>
      )}
      {toolTasks.length > 0 && (
        <Section title="Arka planda çalışan araçlar" count={toolTasks.length}>
          <div className="st-list">
            {toolTasks.map((tt, i) => {
              const [tone, label] = TOOL_STATE[tt.status] || ["off", tt.status];
              return <Row key={tt.id || i} title={tt.tool_name || tt.name || tt.id} right={<><Tag tone={tone}>{label}</Tag>{tt.status === "running" && <Button size="sm" variant="danger" disabled={busy[`cancel_tool_${tt.id}`]} onClick={() => cancelToolTask(tt.id)}>Durdur</Button>}</>} />;
            })}
          </div>
        </Section>
      )}
    </>
  );
}
