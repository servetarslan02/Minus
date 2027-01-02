import { useRef, useState } from 'react';
import { api } from '../../api.js';
import { freeName } from '../../utils/chat/chatHelpers.js';

// Notlar sayfası.
export function useStudioNotes({ setBusy, toast }) {
  const noteReqRef = useRef(0);
  const [notes, setNotes] = useState([]);
  const [noteName, setNoteName] = useState("");
  const [noteContent, setNoteContent] = useState("");
  // Diskteki hâl; sekme kapanıp açılsa da kaydedilmemiş değişiklik buradan anlaşılır.
  const [savedNote, setSavedNote] = useState({ name: "", content: "" });
  const [noteVersions, setNoteVersions] = useState([]);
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
  return {
    notes, noteName, setNoteName, noteContent, setNoteContent, savedNote, newNote, loadNotes, openNote,
    noteVersions, openNoteVersion, saveNote, deleteNote,
  };
}
