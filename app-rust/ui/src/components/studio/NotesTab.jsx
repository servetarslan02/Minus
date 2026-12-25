import React, { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import {
  Check,
  CheckCircle2,
  CheckSquare,
  Circle,
  Copy,
  FileText,
  NotebookPen,
  Plus,
  Save,
} from "lucide-react";
import { Badge, Button, SegmentedControl } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { EmptyState, SearchInput } from "./StudioPrimitives.jsx";

export default function NotesTab({
  notes,
  noteName,
  setNoteName,
  noteContent,
  setNoteContent,
  openNote,
  saveNote,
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

  const filteredNotes = useMemo(() => {
    const q = noteQ.trim().toLowerCase();
    return notes.filter((n) => {
      const name = typeof n === "string" ? n : n.name || "";
      return !q || name.toLowerCase().includes(q);
    });
  }, [notes, noteQ]);

  const rawTodos = useMemo(
    () => [
      ...(Array.isArray(todosData?.todos) ? todosData.todos : []),
      ...(Array.isArray(todosData?.web_todos) ? todosData.web_todos : []),
    ],
    [todosData]
  );

  const isTodoDone = (item) =>
    item?.durum === "tamamlandi" ||
    item?.durum === "done" ||
    item?.status === "done" ||
    Boolean(item?.done);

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
    <div className="h-full min-h-0 grid grid-cols-1 lg:grid-cols-12 gap-3.5 items-stretch">
      {/* Left Pane: Framed Markdown Notebook (Master-Detail) */}
      <div className="lg:col-span-7 h-full min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden flex flex-col">
        <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <NotebookPen className="w-3.5 h-3.5 text-[var(--accent-text)]" />
            <span className="text-xs font-semibold text-[var(--text-primary)]">
              Markdown Defteri
            </span>
            <Badge tone="neutral">{notes.length}</Badge>
          </div>
          <div className="flex items-center gap-1.5">
            <Button
              size="xs"
              variant="secondary"
              onClick={copyNote}
              disabled={!noteContent}
            >
              {copiedNote ? (
                <Check className="w-3 h-3 text-[var(--success-text)]" />
              ) : (
                <Copy className="w-3 h-3" />
              )}
              {copiedNote ? "Kopyalandı" : "Kopyala"}
            </Button>
            <Button
              size="xs"
              variant="secondary"
              onClick={() => {
                setNoteName("yeni-not.md");
                setNoteContent("");
              }}
            >
              <Plus className="w-3 h-3" />
              Yeni Not
            </Button>
          </div>
        </div>

        <div className="flex-1 grid grid-cols-1 md:grid-cols-12 min-h-0">
          {/* Note List Sidebar */}
          <div className="md:col-span-4 border-b md:border-b-0 md:border-r border-[var(--border-subtle)] bg-[var(--bg-canvas)]/25 flex flex-col min-h-0">
            <div className="p-2.5 border-b border-[var(--border-subtle)]">
              <SearchInput value={noteQ} onChange={setNoteQ} placeholder="Not ara…" />
            </div>
            <div className="flex-1 min-h-0 overflow-y-auto p-1.5 space-y-1">
              {filteredNotes.length === 0 ? (
                <div className="px-3 py-6 text-center text-[11px] text-[var(--text-muted)]">
                  Not bulunamadı
                </div>
              ) : (
                filteredNotes.map((n) => {
                  const name = typeof n === "string" ? n : n.name;
                  const active = noteName === name;
                  return (
                    <button
                      key={name}
                      type="button"
                      onClick={() => openNote(name)}
                      className={`relative w-full text-left flex items-center gap-2 px-2.5 py-2 rounded-xl text-[11.5px] font-mono transition cursor-pointer ${
                        active
                          ? "bg-[var(--accent-soft)] text-[var(--accent-text)] font-medium"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      {active && (
                        <span className="absolute left-0 top-2 bottom-2 w-0.5 rounded-r bg-[var(--accent)]" />
                      )}
                      <FileText className="w-3.5 h-3.5 shrink-0 opacity-75" />
                      <span className="truncate">{name}</span>
                    </button>
                  );
                })
              )}
            </div>
          </div>

          {/* Markdown Editor */}
          <div className="md:col-span-8 flex flex-col min-h-0">
            <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] flex items-center gap-2 bg-[var(--bg-surface)]">
              <input
                value={noteName}
                onChange={(e) => setNoteName(e.target.value)}
                placeholder="dosya-adi.md"
                className="flex-1 min-w-0 ui-input font-mono text-xs"
              />
              <Button
                size="sm"
                variant="primary"
                disabled={isBusy("saveNote") || !noteName?.trim()}
                onClick={saveNote}
              >
                <Save className="w-3.5 h-3.5" />
                Kaydet
              </Button>
            </div>

            <textarea
              value={noteContent}
              onChange={(e) => setNoteContent(e.target.value)}
              placeholder="# Başlık&#10;&#10;Markdown not içeriğini buraya yaz…"
              className="flex-1 min-h-0 w-full font-mono text-[12.5px] leading-relaxed bg-[var(--bg-code)]/55 px-4 py-3.5 outline-none resize-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
            />

            <div className="px-4 py-2 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between text-[10.5px] font-mono text-[var(--text-muted)] shrink-0">
              <span>{noteName || "Adsız not"}</span>
              <span>
                {lineCount} satır · {wordCount} kelime
              </span>
            </div>
          </div>
        </div>
      </div>

      {/* Right Pane: Framed Task Board */}
      <div className="lg:col-span-5 h-full min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden flex flex-col">
        <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <CheckSquare className="w-3.5 h-3.5 text-[var(--success-text)]" />
            <span className="text-xs font-semibold text-[var(--text-primary)]">Görev Panosu</span>
          </div>
          <div className="flex items-center gap-1.5">
            <Badge tone={progressPct === 100 && rawTodos.length > 0 ? "success" : "neutral"}>
              %{progressPct}
            </Badge>
            <span className="text-[11px] font-mono text-[var(--text-muted)]">
              {doneCount}/{rawTodos.length}
            </span>
          </div>
        </div>

        {/* Animated Progress Strip */}
        <div className="h-1.5 bg-[var(--bg-hover)] overflow-hidden">
          <motion.div
            initial={false}
            animate={{ width: `${progressPct}%` }}
            transition={{ duration: 0.35, ease: EASE_OUT_EXPO }}
            className="h-full bg-[var(--success)]"
          />
        </div>

        {/* Filter + Quick Add */}
        <div className="p-3.5 border-b border-[var(--border-subtle)] space-y-2.5 bg-[var(--bg-canvas)]/20">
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

          <div className="flex gap-2">
            <input
              value={newTodoText}
              onChange={(e) => setNewTodoText(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("addTodo") && newTodoText?.trim()) addTodo(); }}
              placeholder="Yeni görev ekle ve Enter'a bas…"
              className="flex-1 ui-input text-xs"
            />
            <Button
              size="sm"
              variant="primary"
              disabled={isBusy("addTodo") || !newTodoText?.trim()}
              onClick={addTodo}
            >
              <Plus className="w-3.5 h-3.5" />
            </Button>
          </div>
        </div>

        {/* Task List */}
        <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-1.5">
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
              const title = item?.aciklama || item?.title || item?.text || JSON.stringify(item);
              return (
                <button
                  key={item?.id ?? idx}
                  type="button"
                  onClick={() => toggleTodo(item)}
                  className={`w-full text-left flex items-start gap-2.5 p-3 rounded-xl border transition cursor-pointer ${
                    done
                      ? "bg-[var(--bg-canvas)]/35 border-[var(--border-subtle)] opacity-75 hover:opacity-100"
                      : "bg-[var(--bg-code)]/55 border-[var(--border)] hover:bg-[var(--bg-elevated)] hover:border-[var(--border-strong)]"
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
