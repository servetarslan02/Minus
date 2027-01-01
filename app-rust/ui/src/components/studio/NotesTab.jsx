import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useMemo, useState } from "react";
import { History, Plus, Trash2 } from "lucide-react";
import { foldTr } from "../../utils/chatHelpers.js";
import { Button, Mark } from "../ui.jsx";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import { Choices, CopyButton, Editor, Empty, ListItem, Module, More, Page, Split } from "../settings/kit.jsx";
import { Checkbox, SearchInput } from "./StudioPrimitives.jsx";

/** `part`: "notes" not penceresi, "todos" yapılacaklar kartı. */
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
  part,
}) {
  const [noteQ, setNoteQ] = useState("");
  const [todoFilter, setTodoFilter] = useState("all");

  const isDirty = Boolean(
    (noteName?.trim() || noteContent?.trim()) &&
      (noteName !== savedNote.name || noteContent !== savedNote.content)
  );

  useEffect(() => {
    if (part !== "notes") return undefined;
    const onKey = (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        if (!noteName?.trim() || isBusy("saveNote")) return;
        e.preventDefault();
        saveNote?.();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [part, noteName, noteContent, isBusy, saveNote]);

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

  const confirmLeave = (title, description, confirmText) => !isDirty || confirmAction({ title, description, confirmText, tone: "danger" });
  if (part === "todos") return (
        <Module id="todos" sub={rawTodos.length ? `${openCount} açık, ${doneCount} bitti` : "Açık iş yok"} actions={<Choices label="Göster" value={todoFilter} onChange={setTodoFilter} options={[{ value: "all", label: "Tümü" }, { value: "open", label: "Açık" }, { value: "done", label: "Biten" }]} />}>
          <div data-setting="todos" className="flex gap-2 border-b border-[var(--border-subtle)] py-3">
            <input
              value={newTodoText}
              aria-label="Yeni iş"
              onChange={(e) => setNewTodoText(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("addTodo") && newTodoText?.trim()) addTodo(); }}
              placeholder="Yeni iş ekle"
              className="ui-input !h-[34px] min-w-0 flex-1"
            />
            <Button className="!h-[34px]" disabled={isBusy("addTodo") || !newTodoText?.trim()} onClick={addTodo}>Ekle</Button>
          </div>
          {visibleTodos.length === 0 && <Empty title={todoFilter === "done" ? "Biten iş yok" : "Açık iş yok"} />}
          <More items={visibleTodos} first={8} noun="iş" reset={todoFilter} render={(item, idx) => {
            const done = isTodoDone(item);
            const title = item?.aciklama || item?.title || item?.text || (typeof item === "string" ? item : "Adsız iş");
            return (
              <label key={item?.id != null ? String(item.id) : `${title}-${idx}`} className="flex cursor-pointer items-start gap-3 border-b border-[var(--border-subtle)] py-2.5">
                <span className="pt-0.5"><Checkbox checked={done} label={title} onChange={() => toggleTodo(item)} /></span>
                <span className={`min-w-0 break-words leading-5 ${done ? "text-[var(--text-muted)] line-through" : ""}`}>{title}</span>
              </label>
            );
          }} />
        </Module>
  );
  return (
    <Page desc="Asistan da notlarını buraya yazar.">
        <div className="contents" data-setting="notes">
          <Split
            listHead={
              <>
                <SearchInput value={noteQ} onChange={setNoteQ} placeholder="Not ara" className="flex-1" />
                <PanelButton
                  icon={Plus}
                  label="Yeni not"
                  onClick={async () => {
                    if (await confirmLeave("Yeni Not", "Kaydedilmemiş değişiklikler kaybolacak. Yeni not açılsın mı?", "Devam Et")) newNote();
                  }}
                />
              </>
            }
            list={
              filteredNotes.length === 0 ? (
                <Empty title={notes.length ? "Eşleşen not yok" : "Henüz not yok"} desc={notes.length ? "" : "Asistan da notlarını buraya yazar."} />
              ) : (
                <More items={filteredNotes} first={60} step={100} noun="not" reset={noteQ} render={(n) => {
                  const name = typeof n === "string" ? n : n.name;
                  return (
                    <ListItem
                      key={name}
                      active={noteName === name}
                      title={name}
                      onClick={async () => {
                        const again = name === noteName;
                        const ok = await confirmLeave("Not Değiştir", again ? "Kaydedilmemiş değişiklikler kaybolacak. Not diskten yeniden açılsın mı?" : "Kaydedilmemiş değişiklikler kaybolacak. Başka nota geçilsin mi?", "Geçiş Yap");
                        if (ok) openNote(name);
                      }}
                      tail={
                        <PanelButton
                          icon={Trash2}
                          label={`${name} notunu sil`}
                          danger
                          disabled={isBusy("deleteNote")}
                          onClick={async () => {
                            if (await confirmAction({ title: "Notu sil", description: `"${name}" diskten silinecek.`, confirmText: "Sil", tone: "danger" })) deleteNote(name);
                          }}
                        />
                      }
                    />
                  );
                }} />
              )
            }
          >
            {noteName || noteContent ? (
              <>
                <div className="set-split-bar">
                  <input value={noteName} aria-label="Not adı" onChange={(e) => setNoteName(e.target.value)} placeholder="not-adi.md" className="ui-input !h-8 min-w-0 flex-1" />
                  {noteVersions.length > 0 && noteName === savedNote.name && (
                    <PanelMenu
                      label="Notun geçmişi"
                      icon={History}
                      items={noteVersions.slice(0, 15).map((v) => ({
                        id: v.saved_ms,
                        label: `${new Date(v.saved_ms).toLocaleString("tr-TR", { dateStyle: "medium", timeStyle: "short" })}, ${v.size.toLocaleString("tr-TR")} bayt`,
                        onSelect: async () => {
                          if (await confirmLeave("Eski Hâli Aç", "Kaydedilmemiş değişiklikler kaybolacak. Notun eski hâli açılsın mı?", "Aç")) openNoteVersion(v.version);
                        },
                      }))}
                    />
                  )}
                  <CopyButton text={noteContent} label="Notu kopyala" disabled={!noteContent} />
                  <Button variant="primary" title="Kaydet (Ctrl+S)" disabled={isBusy("saveNote") || !noteName?.trim()} onClick={saveNote}>
                    {isDirty ? "Kaydet *" : "Kaydet"}
                  </Button>
                </div>
                <Editor value={noteContent} onChange={setNoteContent} label="Not" placeholder="Yazmaya başla" footer={<span className="flex items-center gap-2">{isDirty && <Mark state="wait" />}{isDirty ? "Kaydedilmedi" : `${wordCount.toLocaleString("tr-TR")} kelime`}</span>} />
              </>
            ) : (
              <Empty title="Bir not seç ya da yeni not aç" action={<Button onClick={newNote}>Yeni not</Button>} />
            )}
          </Split>
        </div>
    </Page>
  );
}
