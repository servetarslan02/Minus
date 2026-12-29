import { useRef, useState } from "react";
import { api } from "../api.js";

export function useStudioNotesSystem({ setBusy, toast }) {
  const noteReqRef = useRef(0);
  const logReqRef = useRef(0);
  const hookReqRef = useRef(0);
  // NOTES & TODOS
  const [notes, setNotes] = useState([]);
  const [noteName, setNoteName] = useState("");
  const [noteContent, setNoteContent] = useState("");
  const [todosData, setTodosData] = useState({ todos: [], web_todos: [] });
  const [newTodoText, setNewTodoText] = useState("");

  // SYSTEM / LOGS / HOOKS
  const [psCmd, setPsCmd] = useState(
    "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 8 Name, @{N='MB';E={[math]::Round($_.WorkingSet64/1MB,1)}}"
  );
  const [psOut, setPsOut] = useState("");
  const [logs, setLogs] = useState([]);
  const [logName, setLogName] = useState("");
  const [logQ, setLogQ] = useState("");
  const [logContent, setLogContent] = useState("");
  const [hooks, setHooks] = useState([]);
  const [hookName, setHookName] = useState("");
  const [hookContent, setHookContent] = useState("");
  const loadNotes = async (announce = false) => {
    setBusy("notes", true);
    try {
      const d = await api("/api/notes");
      setNotes(d.notes || []);
      if (announce) toast(`${(d.notes || []).length} not tarandı.`);
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("notes", false);
    }
  };

  const openNote = async (name) => {
    const reqId = ++noteReqRef.current;
    try {
      const d = await api(`/api/notes/${encodeURIComponent(name)}`);
      if (noteReqRef.current !== reqId) return;
      setNoteName(d.name);
      setNoteContent(d.content || "");
    } catch (e) {
      if (noteReqRef.current === reqId) toast(e.message, "err");
    }
  };

  const saveNote = async () => {
    if (!noteName.trim()) return toast("Not adı gerekli.", "err");
    setBusy("saveNote", true);
    try {
      await api("/api/notes", {
        method: "POST",
        body: JSON.stringify({ name: noteName, content: noteContent }),
      });
      toast(`'${noteName}' kaydedildi.`);
      await loadNotes();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveNote", false);
    }
  };

  const deleteNote = async (name) => {
    const target = String(name || "").trim();
    if (!target) return;
    setBusy("deleteNote", true);
    try {
      await api(`/api/notes/${encodeURIComponent(target)}`, { method: "DELETE" });
      if (noteName === target) {
        setNoteName("");
        setNoteContent("");
      }
      toast(`'${target}' silindi.`);
      await loadNotes();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("deleteNote", false);
    }
  };

  const loadTodos = async () => {
    try {
      const d = await api("/api/todos");
      setTodosData(d || { todos: [], web_todos: [] });
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const addTodo = async () => {
    const text = newTodoText.trim();
    if (!text) return;
    setBusy("addTodo", true);
    try {
      await api("/api/todos", { method: "POST", body: JSON.stringify({ aciklama: text }) });
      setNewTodoText("");
      toast("Görev eklendi.");
      await loadTodos();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("addTodo", false);
    }
  };

  const toggleTodo = async (item) => {
    const id = item?.id;
    if (!id) return;
    const st = String(item.durum ?? item.status ?? "").trim().toLowerCase();
    const isDone =
      st === "bitti" ||
      st === "tamamlandi" ||
      st === "tamamlandı" ||
      st === "completed" ||
      st === "done" ||
      Boolean(item.done);
    const nextStatus = isDone ? "bekliyor" : "bitti";
    try {
      await api("/api/todos/update", {
        method: "POST",
        body: JSON.stringify({ id: String(id), durum: nextStatus }),
      });
      await loadTodos();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const loadLogs = async (announce = false) => {
    setBusy("logs", true);
    try {
      const d = await api("/api/logs");
      setLogs(d.logs || []);
      if (announce) toast(`${(d.logs || []).length} log dosyası tarandı.`);
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("logs", false);
    }
  };

  const openLog = async (name) => {
    const reqId = ++logReqRef.current;
    setLogName(name);
    setBusy("openLog", true);
    try {
      const d = await api(
        `/api/logs/${encodeURIComponent(name)}?lines=250&q=${encodeURIComponent(logQ)}`
      );
      if (logReqRef.current !== reqId) return;
      setLogContent(d.content || "(boş)");
    } catch (e) {
      if (logReqRef.current === reqId) setLogContent(`HATA: ${e.message}`);
    } finally {
      if (logReqRef.current === reqId) setBusy("openLog", false);
    }
  };

  const loadHooks = async (announce = false) => {
    setBusy("hooks", true);
    try {
      const d = await api("/api/hooks");
      setHooks(d.hooks || []);
      if (announce) toast(`${(d.hooks || []).length} hook tarandı.`);
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("hooks", false);
    }
  };

  const openHook = async (name) => {
    const reqId = ++hookReqRef.current;
    setHookName(name);
    try {
      const d = await api(`/api/hooks/${encodeURIComponent(name)}`);
      if (hookReqRef.current !== reqId) return;
      setHookContent(d.content || "");
    } catch (e) {
      if (hookReqRef.current === reqId) setHookContent(`HATA: ${e.message}`);
    }
  };

  const runPs = async () => {
    if (!psCmd.trim()) return;
    setBusy("ps", true);
    setPsOut("Çalıştırılıyor…");
    try {
      const r = await api("/api/shell", { method: "POST", body: JSON.stringify({ command: psCmd }) });
      setPsOut(
        `[exit ${r.returncode ?? "?"} · ${r.duration_ms ?? 0} ms]\n${r.stdout || ""}${
          r.stderr ? "\n" + r.stderr : ""
        }`
      );
    } catch (e) {
      setPsOut(`HATA: ${e.message}`);
    } finally {
      setBusy("ps", false);
    }
  };

  const runQuickAction = async (kind) => {
    setBusy(`qa_${kind}`, true);
    try {
      if (kind === "health") {
        const r = await api("/api/agent/control", {
          method: "POST",
          body: JSON.stringify({ action: "health_check" }),
        });
        setPsOut(r.output || JSON.stringify(r, null, 2));
        toast("Sağlık kontrolü tamamlandı.");
      } else if (kind === "rotate") {
        const r = await api("/api/maintenance/rotate-logs", {
          method: "POST",
          body: JSON.stringify({}),
        });
        setPsOut(JSON.stringify(r, null, 2));
        toast("Log rotasyonu çalıştırıldı.");
        loadLogs();
      } else if (kind === "clean-images") {
        const r = await api("/api/sessions/clean-images", {
          method: "POST",
          body: JSON.stringify({}),
        });
        setPsOut(JSON.stringify(r, null, 2));
        toast("Eski görseller temizlendi.");
      } else if (kind === "clean-screen") {
        const r = await api("/api/hooks/clean-screen", {
          method: "POST",
          body: JSON.stringify({}),
        });
        setPsOut(JSON.stringify(r, null, 2));
        toast("Ekran temizlik hook'u çalıştırıldı.");
      }
    } catch (e) {
      setPsOut(`HATA: ${e.message}`);
      toast(e.message, "err");
    } finally {
      setBusy(`qa_${kind}`, false);
    }
  };

  return {
    notes, noteName, setNoteName, noteContent, setNoteContent,
    todosData, newTodoText, setNewTodoText,
    psCmd, setPsCmd, psOut, setPsOut,
    logs, logName, logQ, setLogQ, logContent,
    hooks, hookName, hookContent,
    loadNotes, openNote, saveNote, deleteNote, loadTodos, addTodo, toggleTodo,
    loadLogs, openLog, loadHooks, openHook, runPs, runQuickAction,
  };
}
