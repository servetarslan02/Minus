import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useEffectEvent, useState } from "react";
import VsCodeOutputBox from "./VsCodeOutputBox.jsx";
import {
  Clock,
  Trash2,
  Plus,
  ListOrdered,
  GitBranch,
  Download,
  RefreshCw,
  Layers,
} from "lucide-react";
import { api } from "../../api.js";
import { Panel, Badge, Button, FieldLabel } from "../ui.jsx";

export default function V4AutomationTab({ toast, refreshTick, onStatusChange }) {
  const [tasks, setTasks] = useState([]);
  const [taskForm, setTaskForm] = useState({
    name: "",
    schedule: "0 9 * * *",
    action_kind: "prompt",
    prompt: "",
  });

  const [toolTasks, setToolTasks] = useState([]);
  const [queue, setQueue] = useState([]);
  const [qText, setQText] = useState("");

  const [gitPath, setGitPath] = useState("");
  const [gitOut, setGitOut] = useState("");

  const [mcpRaw, setMcpRaw] = useState("");
  const [mcpOut, setMcpOut] = useState("");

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
    refreshAll();
  }, [refreshTick]);

  const createTask = async () => {
    if (!taskForm.name.trim()) return toast?.("Görev adı gerekli.", "err");
    const sched = taskForm.schedule.trim() || "0 * * * *";
    if (sched.split(/\s+/).filter(Boolean).length !== 5) {
      return toast?.("Zamanlama ifadesi 5 bölümden oluşmalı (ör. 0 9 * * *).", "err");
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
        setTaskForm({ name: "", schedule: "0 9 * * *", action_kind: "prompt", prompt: "" });
        toast?.("Zamanlanmış görev oluşturuldu (yerel saat).");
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
        setGitOut(out || "(Temiz — değişiklik veya çıktı yok)");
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
      setMcpOut(JSON.stringify(r, null, 2));
      if (r.ok) {
        setMcpRaw("");
        toast?.(`${(r.imported || []).length} MCP sunucusu içe aktarıldı.`);
      } else {
        toast?.(r.error || "İçe aktarma başarısız.", "err");
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, mcp: false }));
    }
  };

  return (
    <div className="space-y-4">
      {/* Row 1: Scheduled Tasks + Prompt Queue */}
      <div className="grid grid-cols-1 @3xl:grid-cols-12 gap-4">
        <Panel className="@3xl:col-span-7 p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
                <Clock className="w-4 h-4 text-[var(--accent-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate tabular">
                Zamanlanmış Görevler ({tasks.length})
              </h3>
            </div>
            <Button
              size="xs"
              variant="ghost"
              onClick={loadAll}
              className="!h-8 !w-8 !p-0 !rounded-xl shrink-0"
              title="Yenile"
            >
              <RefreshCw className="w-3.5 h-3.5" />
            </Button>
          </div>

          <div className="grid grid-cols-1 @md:grid-cols-12 gap-2.5">
            <input
              value={taskForm.name}
              onChange={(e) => setTaskForm({ ...taskForm, name: e.target.value })}
              placeholder="Görev adı (ör. Sabah özeti)"
              className="@md:col-span-5 ui-input !h-9 !rounded-xl text-xs"
            />
            <input
              value={taskForm.schedule}
              onChange={(e) => setTaskForm({ ...taskForm, schedule: e.target.value })}
              placeholder="Zamanlama (0 9 * * *)"
              className="@md:col-span-4 ui-input !h-9 !rounded-xl font-mono text-xs"
            />
            <select
              value={taskForm.action_kind}
              onChange={(e) => setTaskForm({ ...taskForm, action_kind: e.target.value })}
              className="@md:col-span-3 ui-input !h-9 !rounded-xl text-xs"
            >
              <option value="prompt">Komut Çalıştır</option>
              <option value="rag_sync">Bilgi Deposu Eşitle</option>
              <option value="health">Sağlık Kontrolü</option>
            </select>
          </div>
          <div className="flex gap-2">
            <input
              value={taskForm.prompt}
              onChange={(e) => setTaskForm({ ...taskForm, prompt: e.target.value })}
              placeholder={
                taskForm.action_kind === "rag_sync"
                  ? "Senkronize edilecek klasör yolu (boş: data/notlar)"
                  : taskForm.action_kind === "health"
                    ? "Opsiyonel sağlık kontrolü notu…"
                    : "Görev komutu / prompt içeriği (yerel saat)…"
              }
              className="flex-1 min-w-0 ui-input !h-9 !rounded-xl text-xs"
            />
            <Button
              size="sm"
              variant="primary"
              disabled={busy.task}
              onClick={createTask}
              className="!h-9 !rounded-xl shrink-0"
            >
              <Plus className="w-3.5 h-3.5" />
              Ekle
            </Button>
          </div>

          <div className="space-y-1.5 max-h-40 overflow-y-auto">
            {tasks.length === 0 ? (
              <div className="p-4 text-center text-[11px] text-[var(--text-muted)] rounded-xl border border-dashed border-[var(--border)]">
                Henüz zamanlanmış görev yok.
              </div>
            ) : (
              tasks.map((t) => {
                let preview = "";
                try {
                  const pj = JSON.parse(t.payload_json || "{}");
                  preview = pj.root || pj.prompt || "";
                } catch {
                  preview = "";
                }
                return (
                  <div
                    key={t.id}
                    className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]"
                  >
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="text-[11.5px] font-semibold truncate">{t.name}</span>
                        <Badge tone={t.enabled ? "success" : "neutral"}>
                          {t.enabled ? "Aktif" : "Pasif"}
                        </Badge>
                        <Badge tone="neutral">{t.schedule}</Badge>
                        <Badge tone="info">{t.action_kind}</Badge>
                        {t.last_status && t.last_status !== "idle" && (
                          <Badge tone={t.last_status === "ok" ? "success" : "danger"}>
                            son: {t.last_status}
                          </Badge>
                        )}
                      </div>
                      {preview && (
                        <div className="text-[10.5px] font-mono text-[var(--text-muted)] truncate mt-0.5">
                          {t.action_kind === "rag_sync" ? `root: ${preview}` : preview}
                        </div>
                      )}
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <Button
                        size="xs"
                        variant={t.enabled ? "secondary" : "ghost"}
                        onClick={() => toggleTask(t)}
                        className="!h-8 !rounded-xl"
                      >
                        {t.enabled ? "Duraklat" : "Aktifleştir"}
                      </Button>
                      <Button
                        size="xs"
                        variant="danger"
                        onClick={() => deleteTask(t.id)}
                        className="!h-8 !w-8 !p-0 !rounded-xl"
                        title="Görevi sil"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </Button>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </Panel>

        <Panel className="@3xl:col-span-5 p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--info-soft)] border border-[var(--info-border)] flex items-center justify-center shrink-0">
                <ListOrdered className="w-4 h-4 text-[var(--info-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Prompt Kuyruğu & Arka Plan İşleri
              </h3>
            </div>
            <Badge tone="neutral" className="tabular shrink-0">{queue.length} kuyrukta</Badge>
          </div>
          <div className="flex gap-2">
            <input
              value={qText}
              onChange={(e) => setQText(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !busy.queue) enqueuePrompt(); }}
              placeholder="Sıradaki mesajı kuyruğa ekle…"
              className="flex-1 min-w-0 ui-input !h-9 !rounded-xl text-xs"
            />
            <Button
              size="sm"
              variant="primary"
              disabled={busy.queue}
              onClick={enqueuePrompt}
              className="!h-9 !rounded-xl shrink-0"
            >
              Ekle
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy.queue || queue.length === 0}
              onClick={popQueueItem}
              className="!h-9 !rounded-xl shrink-0"
              title="Sıradaki mesajı kuyruktan al"
            >
              Al
            </Button>
          </div>
          <div className="space-y-1.5 max-h-28 overflow-y-auto">
            {queue.length === 0 ? (
              <div className="text-[11px] text-[var(--text-muted)] text-center py-2">
                Kuyruk boş.
              </div>
            ) : (
              queue.map((it) => (
                <div
                  key={it.id}
                  className="px-3 py-2 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[11px] flex items-center justify-between gap-2"
                >
                  <span className="truncate">{it.content}</span>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <span className="font-mono text-[10px] tabular text-[var(--text-muted)]">#{it.id}</span>
                    <button
                      type="button"
                      onClick={() => deleteQueueItem(it.id)}
                      className="p-1 rounded-lg text-[var(--text-muted)] hover:text-[var(--danger-text)] cursor-pointer"
                      title="Kuyruktan sil"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
          <div className="pt-2.5 border-t border-[var(--border-subtle)]">
            <div className="flex items-center gap-1.5 text-[10.5px] font-semibold text-[var(--text-secondary)] mb-1.5 tabular">
              <Layers className="w-3.5 h-3.5" />
              Arka Plan Araç Görevleri ({toolTasks.length})
            </div>
            {toolTasks.length === 0 ? (
              <div className="text-[10.5px] text-[var(--text-muted)]">Aktif arka plan aracı yok.</div>
            ) : (
              <div className="space-y-1.5 max-h-20 overflow-y-auto">
                {toolTasks.map((tt, i) => (
                  <div key={tt.id || i} className="text-[10.5px] font-mono text-[var(--text-secondary)] flex items-center justify-between gap-2">
                    <span className="truncate">{tt.tool_name || tt.name || tt.id}</span>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <Badge tone={tt.status === "completed" ? "success" : tt.status === "failed" ? "danger" : "info"}>
                        {tt.status}
                      </Badge>
                      {tt.status === "running" && (
                        <Button size="xs" variant="danger" onClick={() => cancelToolTask(tt.id)} className="!h-7 !rounded-lg">
                          İptal
                        </Button>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </Panel>
      </div>

      {/* Row 2: Read-Only Git + MCP Quick Import */}
      <div className="grid grid-cols-1 @3xl:grid-cols-2 gap-4">
        <Panel className="p-4 space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--success-soft)] border border-[var(--success-border)] flex items-center justify-center shrink-0">
                <GitBranch className="w-4 h-4 text-[var(--success-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Proje Git Durumu (Salt-Okunur)
              </h3>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              {["status", "diff", "log", "branch"].map((op) => (
                <Button
                  key={op}
                  size="xs"
                  variant="secondary"
                  disabled={busy.git}
                  onClick={() => runGit(op)}
                  className="!h-8 !rounded-xl font-mono"
                >
                  {op}
                </Button>
              ))}
            </div>
          </div>
          <input
            value={gitPath}
            onChange={(e) => setGitPath(e.target.value)}
            placeholder="Repo yolu (boş bırakılırsa Minus proje kökü)"
            className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
          />
          <VsCodeOutputBox
            text={gitOut || "status / diff / log / branch butonlarından birine tıkla."}
            language="terminal"
            label="Git Çıktısı"
            minHeightClass="min-h-[116px]"
            maxHeightClass="max-h-44"
          />
        </Panel>

        <Panel className="p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
                <Download className="w-4 h-4 text-[var(--accent-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Hızlı MCP İçe Aktarma
              </h3>
            </div>
            <Button
              size="xs"
              variant="primary"
              disabled={busy.mcp}
              onClick={importMcp}
              className="!h-8 !rounded-xl shrink-0"
            >
              <Download className="w-3.5 h-3.5" />
              İçe Aktar
            </Button>
          </div>
          <div className="space-y-1.5">
            <FieldLabel>Claude Desktop / Cursor JSON (mcpServers) veya claude mcp add</FieldLabel>
            <textarea
              rows={4}
              value={mcpRaw}
              onChange={(e) => setMcpRaw(e.target.value)}
              placeholder={"claude mcp add github npx -y @modelcontextprotocol/server-github"}
              className="w-full ui-input !rounded-xl font-mono text-[11px] resize-y"
            />
          </div>
          {mcpOut && (
            <VsCodeOutputBox
              text={mcpOut}
              language="terminal"
              label="MCP İçe Aktarma"
              maxHeightClass="max-h-28"
            />
          )}
        </Panel>
      </div>
    </div>
  );
}
