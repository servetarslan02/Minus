import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import {
  Check,
  CheckCircle2,
  CheckSquare,
  Circle,
  Copy,
  FileText,
  History,
  NotebookPen,
  Plus,
  Save,
  Trash2,
} from "lucide-react";
import { foldTr } from "../../utils/chatHelpers.js";
import { Badge, Button, SegmentedControl } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { PanelMenu } from "../SidePanel.jsx";
import { EmptyState, SearchInput } from "./StudioPrimitives.jsx";

export default function NotesTab({
  notes,
  noteName,
  setNoteName,
  noteContent,
  setNoteContent,
  openNote,
  noteVersions = [],
  openNoteVersion,
  saveNote,
  savedNote,
  newNote,
  deleteNote,
  todosData,
  newTodoText,
  setNewTodoText,
  addTodo,
  toggleTodo,
  isBusy,
}) {
  const [noteQ, setNoteQ] = useState("");
  const [todoFilter, setTodoFilter] = useState("all");
  const [copiedNote, setCopiedNote] = useState(false);
  const copyTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  const isDirty = Boolean(
    (noteName?.trim() || noteContent?.trim()) &&
      (noteName !== savedNote.name || noteContent !== savedNote.content)
  );

  useEffect(() => {
    const onKey = (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        if (!noteName?.trim() || isBusy("saveNote")) return;
        e.preventDefault();
        saveNote?.();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [noteName, noteContent, isBusy, saveNote]);

  const filteredNotes = useMemo(() => {
    const q = foldTr(noteQ.trim());
    return notes.filter((n) => {
      const name = typeof n === "string" ? n : n.name || "";
      return !q || foldTr(name).includes(q);
    });
  }, [notes, noteQ]);

  const rawTodos = useMemo(
    () => [
      ...(Array.isArray(todosData?.todos) ? todosData.todos : []),
      ...(Array.isArray(todosData?.web_todos) ? todosData.web_todos : []),
    ],
    [todosData]
  );

  const isTodoDone = (item) => {
    const st = String(item?.durum ?? item?.status ?? "").trim().toLowerCase();
    return (
      st === "bitti" ||
      st === "tamamlandi" ||
      st === "tamamlandı" ||
      st === "completed" ||
      st === "done" ||
      Boolean(item?.done)
    );
  };

  const doneCount = useMemo(() => rawTodos.filter(isTodoDone).length, [rawTodos]);
  const openCount = rawTodos.length - doneCount;
  const progressPct = rawTodos.length > 0 ? Math.round((doneCount / rawTodos.length) * 100) : 0;

  const visibleTodos = useMemo(
    () =>
      rawTodos.filter((item) => {
        const done = isTodoDone(item);
        if (todoFilter === "open") return !done;
        if (todoFilter === "done") return done;
        return true;
      }),
    [rawTodos, todoFilter]
  );

  const wordCount = (noteContent || "").trim() ? noteContent.trim().split(/\s+/).length : 0;
  const lineCount = noteContent ? noteContent.split("\n").length : 0;

  const copyNote = () => {
    try {
      navigator.clipboard?.writeText(noteContent || "")?.catch?.(() => {});
      setCopiedNote(true);
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = setTimeout(() => setCopiedNote(false), 1400);
    } catch {}
  };

  return (
    <div className="h-full min-h-0 grid grid-cols-1 @3xl:grid-cols-12 gap-4 items-stretch">
      {/* Left Pane: Framed Markdown Notebook (Master-Detail) */}
      <div className="@3xl:col-span-7 h-full min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden flex flex-col">
        <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <NotebookPen className="w-4 h-4 text-[var(--accent-text)] shrink-0" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
              Markdown Defteri
            </span>
            <Badge tone="neutral" className="tabular">{notes.length}</Badge>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <Button
              size="sm"
              variant="secondary"
              className="!h-8 !rounded-xl"
              onClick={copyNote}
              disabled={!noteContent}
            >
              {copiedNote ? (
                <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
              ) : (
                <Copy className="w-3.5 h-3.5" />
              )}
              {copiedNote ? "Kopyalandı" : "Kopyala"}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              className="!h-8 !rounded-xl"
              onClick={async () => {
                if (isDirty) {
                  const ok = await confirmAction({
                    title: "Yeni Not",
                    description: "Kaydedilmemiş değişiklikler kaybolacak. Yeni not açılsın mı?",
                    confirmText: "Devam Et",
                    tone: "danger",
                  });
                  if (!ok) return;
                }
                newNote();
              }}
            >
              <Plus className="w-3.5 h-3.5" />
              Yeni Not
            </Button>
          </div>
        </div>

        <div className="flex-1 grid grid-cols-1 @xl:grid-cols-12 min-h-0">
          {/* Note List Sidebar */}
          <div className="@xl:col-span-5 border-b @xl:border-b-0 @xl:border-r border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/40 flex flex-col min-h-0">
            <div className="h-[48px] px-3 border-b border-[var(--border-subtle)] flex items-center shrink-0">
              <SearchInput value={noteQ} onChange={setNoteQ} placeholder="Not ara…" className="w-full" />
            </div>
            <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-1">
              {filteredNotes.length === 0 ? (
                <div className="px-3 py-6 text-center text-[11px] text-[var(--text-muted)]">
                  Not bulunamadı
                </div>
              ) : (
                filteredNotes.map((n) => {
                  const name = typeof n === "string" ? n : n.name;
                  const active = noteName === name;
                  return (
                    <div
                      key={name}
                      className={`group relative w-full flex items-center gap-1 rounded-xl transition ${
                        active
                          ? "bg-[var(--accent-soft)] text-[var(--accent-text)] font-medium"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      {active && (
                        <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-[var(--accent)]" />
                      )}
                      <button
                        type="button"
                        onClick={async () => {
                          if (isDirty) {
                            const ok = await confirmAction({
                              title: "Not Değiştir",
                              description:
                                name === noteName
                                  ? "Kaydedilmemiş değişiklikler kaybolacak. Not diskten yeniden açılsın mı?"
                                  : "Kaydedilmemiş değişiklikler kaybolacak. Başka nota geçilsin mi?",
                              confirmText: "Geçiş Yap",
                              tone: "danger",
                            });
                            if (!ok) return;
                          }
                          openNote(name);
                        }}
                        className="flex-1 min-w-0 text-left flex items-center gap-2 px-2.5 py-2 text-[11.5px] font-mono cursor-pointer"
                      >
                        <FileText className="w-3.5 h-3.5 shrink-0 opacity-75" />
                        <span className="truncate">{name}</span>
                      </button>
                      {deleteNote && (
                        <button
                          type="button"
                          title="Notu sil"
                          disabled={isBusy("deleteNote")}
                          onClick={(e) => {
                            e.stopPropagation();
                            deleteNote(name);
                          }}
                          className="w-6 h-6 mr-1 rounded-lg flex items-center justify-center opacity-0 group-hover:opacity-100 text-[var(--text-muted)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-soft)] transition cursor-pointer shrink-0"
                        >
                          <Trash2 className="w-3 h-3" />
                        </button>
                      )}
                    </div>
                  );
                })
              )}
            </div>
          </div>

          {/* Markdown Editor */}
          <div className="@xl:col-span-7 flex flex-col min-h-0">
            <div className="h-[48px] px-3.5 border-b border-[var(--border-subtle)] flex items-center gap-2 bg-[var(--bg-surface)] shrink-0">
              <input
                value={noteName}
                onChange={(e) => setNoteName(e.target.value)}
                placeholder="dosya-adi.md"
                className="flex-1 min-w-0 ui-input !h-8 !rounded-xl font-mono text-xs"
              />
              {noteVersions.length > 0 && noteName === savedNote.name && (
                <PanelMenu
                  label="Notun geçmişi"
                  icon={History}
                  items={noteVersions.slice(0, 15).map((v) => ({
                    id: v.saved_ms,
                    label: `${new Date(v.saved_ms).toLocaleString("tr-TR", { dateStyle: "medium", timeStyle: "short" })}, ${v.size.toLocaleString("tr-TR")} bayt`,
                    onSelect: async () => {
                      const ok = !isDirty || (await confirmAction({ title: "Eski Hâli Aç", description: "Kaydedilmemiş değişiklikler kaybolacak. Notun eski hâli açılsın mı?", confirmText: "Aç", tone: "danger" }));
                      if (ok) openNoteVersion(v.version);
                    },
                  }))}
                />
              )}
              <Button
                size="sm"
                variant="primary"
                className="!h-8 !rounded-xl shrink-0"
                disabled={isBusy("saveNote") || !noteName?.trim()}
                onClick={saveNote}
              >
                <Save className="w-3.5 h-3.5" />
                {isDirty ? "Kaydet *" : "Kaydet"}
              </Button>
            </div>

            <textarea
              value={noteContent}
              onChange={(e) => setNoteContent(e.target.value)}
              placeholder="# Başlık&#10;&#10;Markdown not içeriğini buraya yaz…"
              className="flex-1 min-h-0 w-full font-mono text-[12.5px] leading-relaxed bg-[var(--bg-code)]/65 px-4 py-3.5 outline-none resize-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
            />

            <div className="h-9 px-4 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between gap-2 text-[11px] font-mono text-[var(--text-muted)] shrink-0">
              <span className="truncate">{noteName || "Adsız not"}</span>
              <span className="flex items-center gap-2 shrink-0 tabular">
                <span>
                  {lineCount.toLocaleString("tr-TR")} satır · {wordCount.toLocaleString("tr-TR")} kelime
                </span>
                <span className="px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
                  Ctrl+S
                </span>
              </span>
            </div>
          </div>
        </div>
      </div>

      {/* Right Pane: Framed Task Board */}
      <div className="@3xl:col-span-5 h-full min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden flex flex-col">
        <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <CheckSquare className="w-4 h-4 text-[var(--success-text)] shrink-0" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">Görev Panosu</span>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <Badge tone={progressPct === 100 && rawTodos.length > 0 ? "success" : "neutral"} className="tabular">
              %{progressPct}
            </Badge>
            <span className="text-[11.5px] font-mono tabular text-[var(--text-muted)]">
              {doneCount}/{rawTodos.length}
            </span>
          </div>
        </div>

        {/* Animated Progress Strip */}
        <div className="h-1.5 bg-[var(--bg-hover)] overflow-hidden shrink-0">
          <motion.div
            initial={false}
            animate={{ width: `${progressPct}%` }}
            transition={{ duration: 0.35, ease: EASE_OUT_EXPO }}
            className="h-full bg-[var(--success)]"
          />
        </div>

        {/* Filter + Quick Add */}
        <div className="p-4 border-b border-[var(--border-subtle)] space-y-3 bg-[var(--bg-canvas)]/20 shrink-0">
          <div className="flex items-center justify-between gap-2">
            <SegmentedControl
              value={todoFilter}
              onChange={setTodoFilter}
              options={[
                { value: "all", label: `Tümü (${rawTodos.length})` },
                { value: "open", label: `Açık (${openCount})` },
                { value: "done", label: `Bitti (${doneCount})` },
              ]}
            />
          </div>

          <div className="flex items-center gap-2">
            <input
              value={newTodoText}
              onChange={(e) => setNewTodoText(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("addTodo") && newTodoText?.trim()) addTodo(); }}
              placeholder="Yeni görev ekle ve Enter'a bas…"
              className="flex-1 min-w-0 ui-input !h-9 !rounded-xl text-xs"
            />
            <Button
              size="sm"
              variant="primary"
              className="!h-9 !w-9 !p-0 !rounded-xl shrink-0"
              disabled={isBusy("addTodo") || !newTodoText?.trim()}
              onClick={addTodo}
              title="Görev ekle"
            >
              <Plus className="w-4 h-4" />
            </Button>
          </div>
        </div>

        {/* Task List */}
        <div className="flex-1 min-h-0 overflow-y-auto p-4 space-y-2">
          {visibleTodos.length === 0 ? (
            <EmptyState
              icon={CheckSquare}
              title={
                todoFilter === "open"
                  ? "Açık görev kalmadı"
                  : todoFilter === "done"
                  ? "Henüz tamamlanan görev yok"
                  : "Görev listesi boş"
              }
              desc="Yukarıdaki alandan hızlıca yeni bir görev ekleyebilirsin."
            />
          ) : (
            visibleTodos.map((item, idx) => {
              const done = isTodoDone(item);
              const title =
                item?.aciklama ||
                item?.title ||
                item?.text ||
                (typeof item === "string" ? item : "(Başlıksız görev)");
              const todoKey = item?.id != null ? String(item.id) : `${title}-${idx}`;
              return (
                <button
                  key={todoKey}
                  type="button"
                  onClick={() => toggleTodo(item)}
                  className={`w-full text-left flex items-start gap-2.5 p-3 rounded-xl border transition cursor-pointer ${
                    done
                      ? "bg-[var(--bg-canvas)]/45 border-[var(--border-subtle)] opacity-75 hover:opacity-100"
                      : "bg-[var(--bg-canvas)]/75 border-[var(--border)] hover:bg-[var(--bg-elevated)] hover:border-[var(--border-strong)]"
                  }`}
                >
                  {done ? (
                    <CheckCircle2 className="w-4 h-4 text-[var(--success-text)] shrink-0 mt-0.5" />
                  ) : (
                    <Circle className="w-4 h-4 text-[var(--text-muted)] shrink-0 mt-0.5" />
                  )}
                  <span
                    className={`text-xs leading-snug break-words flex-1 ${
                      done
                        ? "line-through text-[var(--text-muted)]"
                        : "text-[var(--text-primary)]"
                    }`}
                  >
                    {title}
                  </span>
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
