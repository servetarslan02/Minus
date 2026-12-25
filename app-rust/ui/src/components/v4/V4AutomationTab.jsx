import React, { useEffect, useState } from "react";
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
    try {
      const [sR, tR, qR] = await Promise.all([
        api("/api/scheduled-tasks").catch(() => ({ tasks: [] })),
        api("/api/tool-tasks").catch(() => ({ tasks: [] })),
        api("/api/queue/default").catch(() => ({ items: [] })),
      ]);
      setTasks(sR.tasks || []);
      setToolTasks(tR.tasks || []);
      setQueue(qR.items || []);
    } catch {
      /* noop */
    }
  };

  useEffect(() => {
    loadAll();
  }, [refreshTick]);

  const createTask = async () => {
    if (!taskForm.name.trim()) return toast?.("Görev adı gerekli.", "err");
    setBusy((b) => ({ ...b, task: true }));
    try {
      const r = await api("/api/scheduled-tasks", {
        method: "POST",
        body: JSON.stringify({
          name: taskForm.name.trim(),
          schedule: taskForm.schedule.trim() || "0 * * * *",
          action_kind: taskForm.action_kind,
          payload: { prompt: taskForm.prompt.trim() },
        }),
      });
      if (r.ok) {
        setTaskForm({ name: "", schedule: "0 9 * * *", action_kind: "prompt", prompt: "" });
        toast?.("Zamanlanmış görev oluşturuldu.");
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
    try {
      await api(`/api/scheduled-tasks/${encodeURIComponent(id)}`, { method: "DELETE" });
      toast?.("Görev silindi.");
      loadAll();
      onStatusChange?.();
    } catch (e) {
      toast?.(e.message, "err");
    }
  };

  const cancelToolTask = async (id) => {
    try {
      const r = await api(`/api/tool-tasks/${encodeURIComponent(id)}/cancel`, { method: "POST" });
      toast?.(r.cancelled ? "Araç görevi iptal edildi." : "Görev zaten bitmiş.");
      loadAll();
    } catch (e) {
      toast?.(e.message, "err");
    }
  };

  const toggleTask = async (task) => {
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
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Panel className="lg:col-span-7 p-4 space-y-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Clock className="w-4 h-4 text-[var(--accent-text)]" />
              <h3 className="text-xs font-semibold">Zamanlanmış Görevler ({tasks.length})</h3>
            </div>
            <Button size="xs" variant="ghost" onClick={loadAll}>
              <RefreshCw className="w-3 h-3" />
            </Button>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-12 gap-2">
            <input
              value={taskForm.name}
              onChange={(e) => setTaskForm({ ...taskForm, name: e.target.value })}
              placeholder="Görev adı (ör. Sabah özeti)"
              className="sm:col-span-5 ui-input text-xs"
            />
            <input
              value={taskForm.schedule}
              onChange={(e) => setTaskForm({ ...taskForm, schedule: e.target.value })}
              placeholder="Cron (0 9 * * *)"
              className="sm:col-span-4 ui-input font-mono text-xs"
            />
            <select
              value={taskForm.action_kind}
              onChange={(e) => setTaskForm({ ...taskForm, action_kind: e.target.value })}
              className="sm:col-span-3 ui-input text-xs"
            >
              <option value="prompt">Prompt</option>
              <option value="rag_sync">RAG Sync</option>
              <option value="health">Sağlık</option>
            </select>
          </div>
          <div className="flex gap-2">
            <input
              value={taskForm.prompt}
              onChange={(e) => setTaskForm({ ...taskForm, prompt: e.target.value })}
              placeholder="Görev komutu / prompt içeriği…"
              className="flex-1 ui-input text-xs"
            />
            <Button size="sm" variant="primary" disabled={busy.task} onClick={createTask}>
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
              tasks.map((t) => (
                <div
                  key={t.id}
                  className="flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)]"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className="text-[11.5px] font-semibold truncate">{t.name}</span>
                      <Badge tone={t.enabled ? "success" : "neutral"}>
                        {t.enabled ? "Aktif" : "Pasif"}
                      </Badge>
                      <Badge tone="neutral">{t.schedule}</Badge>
                      <Badge tone="info">{t.action_kind}</Badge>
                    </div>
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    <Button
                      size="xs"
                      variant={t.enabled ? "secondary" : "ghost"}
                      onClick={() => toggleTask(t)}
                    >
                      {t.enabled ? "Duraklat" : "Aktifleştir"}
                    </Button>
                    <Button size="xs" variant="danger" onClick={() => deleteTask(t.id)}>
                      <Trash2 className="w-3 h-3" />
                    </Button>
                  </div>
                </div>
              ))
            )}
          </div>
        </Panel>

        <Panel className="lg:col-span-5 p-4 space-y-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <ListOrdered className="w-4 h-4 text-[var(--info-text)]" />
              <h3 className="text-xs font-semibold">Prompt Kuyruğu & Arka Plan İşleri</h3>
            </div>
            <Badge tone="neutral">{queue.length} kuyrukta</Badge>
          </div>
          <div className="flex gap-2">
            <input
              value={qText}
              onChange={(e) => setQText(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !busy.queue) enqueuePrompt(); }}
              placeholder="Sıradaki mesajı kuyruğa ekle…"
              className="flex-1 ui-input text-xs"
            />
            <Button size="sm" variant="primary" disabled={busy.queue} onClick={enqueuePrompt}>
              Ekle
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
                  className="px-2.5 py-1.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[11px] flex items-center justify-between gap-2"
                >
                  <span className="truncate">{it.content}</span>
                  <span className="font-mono text-[9.5px] text-[var(--text-muted)]">#{it.id}</span>
                </div>
              ))
            )}
          </div>
          <div className="pt-2 border-t border-[var(--border-subtle)]">
            <div className="flex items-center gap-1.5 text-[10.5px] font-semibold text-[var(--text-secondary)] mb-1.5">
              <Layers className="w-3 h-3" />
              Arka Plan Araç Görevleri ({toolTasks.length})
            </div>
            {toolTasks.length === 0 ? (
              <div className="text-[10.5px] text-[var(--text-muted)]">Aktif arka plan aracı yok.</div>
            ) : (
              <div className="space-y-1 max-h-20 overflow-y-auto">
                {toolTasks.map((tt, i) => (
                  <div key={tt.id || i} className="text-[10.5px] font-mono text-[var(--text-secondary)] flex items-center justify-between gap-2">
                    <span className="truncate">{tt.tool_name || tt.name || tt.id}</span>
                    <div className="flex items-center gap-1 shrink-0">
                      <Badge tone={tt.status === "completed" ? "success" : tt.status === "failed" ? "danger" : "info"}>
                        {tt.status}
                      </Badge>
                      {tt.status === "running" && (
                        <Button size="xs" variant="danger" onClick={() => cancelToolTask(tt.id)}>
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
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <Panel className="p-4 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <GitBranch className="w-4 h-4 text-[var(--success-text)]" />
              <h3 className="text-xs font-semibold">Proje Git Paneli (Salt-Okunur)</h3>
            </div>
            <div className="flex items-center gap-1">
              {["status", "diff", "log", "branch"].map((op) => (
                <Button key={op} size="xs" variant="secondary" disabled={busy.git} onClick={() => runGit(op)}>
                  {op}
                </Button>
              ))}
            </div>
          </div>
          <input
            value={gitPath}
            onChange={(e) => setGitPath(e.target.value)}
            placeholder="Repo yolu (boş bırakılırsa Minus proje kökü)"
            className="w-full ui-input font-mono text-xs"
          />
          <pre className="p-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] font-mono text-[10.5px] min-h-[110px] max-h-40 overflow-y-auto whitespace-pre-wrap">
            {gitOut || "status / diff / log / branch butonlarından birine tıkla."}
          </pre>
        </Panel>

        <Panel className="p-4 space-y-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Download className="w-4 h-4 text-[var(--accent-text)]" />
              <h3 className="text-xs font-semibold">Çoklu-IDE MCP Hızlı İçe Aktarma</h3>
            </div>
            <Button size="xs" variant="primary" disabled={busy.mcp} onClick={importMcp}>
              <Download className="w-3 h-3" />
              İçe Aktar
            </Button>
          </div>
          <FieldLabel>Claude Desktop / Cursor JSON (mcpServers) veya claude mcp add</FieldLabel>
          <textarea
            rows={4}
            value={mcpRaw}
            onChange={(e) => setMcpRaw(e.target.value)}
            placeholder={'claude mcp add github npx -y @modelcontextprotocol/server-github'}
            className="w-full ui-input font-mono text-[11px] resize-y"
          />
          {mcpOut && (
            <pre className="p-2 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)] font-mono text-[10px] max-h-24 overflow-y-auto whitespace-pre-wrap">
              {mcpOut}
            </pre>
          )}
        </Panel>
      </div>
    </div>
  );
}
