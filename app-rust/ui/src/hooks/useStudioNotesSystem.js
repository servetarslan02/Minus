import { useRef, useState } from "react";
import { api } from "../api.js";
import { freeName } from "../utils/chatHelpers.js";
import { isTodoDone } from "../utils/todos.js";

export function useStudioNotesSystem({ setBusy, toast }) {
  const noteReqRef = useRef(0);
  const logReqRef = useRef(0);
  // NOTES & TODOS
  const [notes, setNotes] = useState([]);
  const [noteName, setNoteName] = useState("");
  const [noteContent, setNoteContent] = useState("");
  // Diskteki hâl; sekme kapanıp açılsa da kaydedilmemiş değişiklik buradan anlaşılır.
  const [savedNote, setSavedNote] = useState({ name: "", content: "" });
  const [noteVersions, setNoteVersions] = useState([]);
  const [todosData, setTodosData] = useState({ todos: [], web_todos: [] });
  const [newTodoText, setNewTodoText] = useState("");

  // SYSTEM / LOGS / HOOKS
  const [psCmd, setPsCmd] = useState("");
  const [psOut, setPsOut] = useState("");
  const [logs, setLogs] = useState([]);
  const [logName, setLogName] = useState("");
  const [logQ, setLogQ] = useState("");
  const [logContent, setLogContent] = useState("");
  const loadNotes = async (announce = false) => {
    setBusy("notes", true);
    try {
      const d = await api("/api/notes");
      setNotes(d.notes || []);
      if (announce) toast(`${(d.notes || []).length} not bulundu.`);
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
      setSavedNote({ name: d.name, content: d.content || "" });
      setNoteVersions(d.versions || []);
    } catch (e) {
      if (noteReqRef.current === reqId) toast(e.message, "err");
    }
  };

  // Eski hâl yazı alanına gelir; kaydedilene kadar diskteki not değişmez.
  const openNoteVersion = async (version) => {
    const reqId = ++noteReqRef.current;
    try {
      const d = await api(`/api/notes/${encodeURIComponent(savedNote.name)}?version=${version}`);
      if (noteReqRef.current !== reqId) return;
      setNoteContent(d.content || "");
      toast("Eski hâli açıldı. Geri almak için kaydet.");
    } catch (e) {
      if (noteReqRef.current === reqId) toast(e.message, "err");
    }
  };

  const saveNote = async () => {
    if (!noteName.trim()) return toast("Not adı gerekli.", "err");
    setBusy("saveNote", true);
    try {
      // Sunucu adın sonuna uzantıyı ekler; listedeki not kaydedilenle aynı adı taşımalı.
      const { name } = await api("/api/notes", {
        method: "POST",
        body: JSON.stringify({ name: noteName, content: noteContent }),
      });
      setNoteName(name);
      setSavedNote({ name, content: noteContent });
      toast(`'${name.replace(/\.(md|txt)$/i, "")}' kaydedildi.`);
      await loadNotes();
      const d = await api(`/api/notes/${encodeURIComponent(name)}`);
      setNoteVersions(d.versions || []);
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveNote", false);
    }
  };

  const newNote = () => {
    const name = freeName("yeni-not.md", notes.map((n) => (typeof n === "string" ? n : n.name || "")));
    setNoteName(name);
    setNoteContent("");
    setSavedNote({ name, content: "" });
    setNoteVersions([]);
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
        setSavedNote({ name: "", content: "" });
        setNoteVersions([]);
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
    const nextStatus = isTodoDone(item) ? "bekliyor" : "bitti";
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

  const deleteTodo = async (item) => {
    try {
      await api("/api/todos/delete", { method: "POST", body: JSON.stringify({ id: String(item.id) }) });
      await loadTodos();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const clearDoneTodos = async () => {
    try {
      const r = await api("/api/todos/clear", { method: "POST", body: JSON.stringify({ only_completed: true }) });
      toast(`${r.removed ?? 0} biten iş temizlendi.`);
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
      if (announce) toast(`${(d.logs || []).length} kayıt dosyası bulundu.`);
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

  const runPs = async () => {
    if (!psCmd.trim()) return;
    setBusy("ps", true);
    setPsOut("Çalıştırılıyor…");
    try {
      const r = await api("/api/shell", { method: "POST", timeoutMs: 0, body: JSON.stringify({ command: psCmd }) });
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

  return {
    notes, noteName, setNoteName, noteContent, setNoteContent,
    todosData, newTodoText, setNewTodoText,
    psCmd, setPsCmd, psOut, setPsOut,
    logs, logName, logQ, setLogQ, logContent,
    savedNote, newNote, loadNotes, openNote, noteVersions, openNoteVersion, saveNote, deleteNote, loadTodos, addTodo, toggleTodo, deleteTodo, clearDoneTodos,
    loadLogs, openLog, runPs,
  };
}
