import React, { useEffect, useEffectEvent, useMemo, useState } from "react";
import { Copy, History, NotebookPen, Plus, Trash2 } from "lucide-react";
import { confirmAction } from "../../../utils/app/confirmDialog.js";
import { copyText } from "../../../utils/files/clipboard.js";
import { foldTr } from "../../../utils/chat/chatHelpers.js";
import { Button, useLightTheme } from "../../common/ui.jsx";
import MarkdownBlock from "../../markdown/MarkdownBlock.jsx";
import { PanelMenu } from "../../drawers/SidePanel.jsx";
import { PillGroup } from "../common/SettingControls.jsx";
import { useSaveKey } from "../agent/RulesPage.jsx";
import { EmptyState, IconButton, Nothing, PageActions, SearchInput } from "../common/StudioPrimitives.jsx";

const nameOf = (n) => (typeof n === "string" ? n : n?.name || "");
const titleOf = (name) => name.replace(/\.(md|txt)$/i, "");
const day = (ms) => (ms ? new Date(ms).toLocaleDateString("tr-TR", { day: "numeric", month: "long", year: "numeric" }) : "");

export default function NotesPage({
  notes, noteName, setNoteName, noteContent, setNoteContent, openNote, noteVersions = [], openNoteVersion, saveNote, savedNote, newNote, deleteNote, isBusy, toast,
}) {
  const [query, setQuery] = useState("");
  const [mode, setMode] = useState("write");
  const light = useLightTheme();
  const isDirty = Boolean((noteName?.trim() || noteContent?.trim()) && (titleOf(noteName || "") !== titleOf(savedNote.name) || noteContent !== savedNote.content));
  const canSave = Boolean(noteName?.trim()) && !isBusy("saveNote");
  useSaveKey(() => canSave && saveNote?.());

  const openFirst = useEffectEvent(() => {
    if (!noteName && !noteContent && notes.length) openNote(nameOf(notes[0]));
  });
  useEffect(() => openFirst(), [notes]);

  const shown = useMemo(() => {
    const q = foldTr(query.trim());
    return notes.filter((n) => !q || foldTr(nameOf(n)).includes(q));
  }, [notes, query]);

  const mayLeave = async (description, confirmText) => !isDirty || confirmAction({ title: "Kaydedilmemiş değişiklik", description, confirmText, tone: "danger" });
  const open = async (name) => {
    const text = name === noteName ? "Yazdıkların kaybolacak ve not diskten yeniden açılacak." : "Bu nottaki değişiklikleri kaydetmedin. Başka nota geçersen kaybolacak.";
    if (await mayLeave(text, "Kaydetmeden geç")) openNote(name);
  };
  const create = async () => {
    if (!(await mayLeave("Bu nottaki değişiklikleri kaydetmedin. Yeni not açarsan kaybolacak.", "Kaydetmeden aç"))) return;
    newNote();
    setMode("write");
  };
  const openOld = async (version) => (await mayLeave("Yazdıkların kaybolacak ve notun eski hâli açılacak.", "Eski hâli aç")) && openNoteVersion(version);
  const remove = async () => {
    const ok = await confirmAction({ title: "Notu sil", description: `“${titleOf(savedNote.name)}” silinecek.`, confirmText: "Sil", tone: "danger" });
    if (ok) deleteNote(savedNote.name);
  };
  const words = noteContent?.trim() ? noteContent.trim().split(/\s+/).length : 0;
  const stored = notes.some((n) => nameOf(n) === savedNote.name);

  return (
    <>
      <PageActions><Button size="md" variant={noteName ? "secondary" : "primary"} onClick={create}><Plus className="w-4 h-4" /> Yeni not</Button></PageActions>
      <div className="st-split">
        <aside>
          <SearchInput value={query} onChange={setQuery} placeholder="Not ara" />
          <div className="st-scroll">
            {!shown.length && <Nothing>{notes.length ? "Eşleşen not yok." : "Henüz not yok."}</Nothing>}
            {shown.map((n) => {
              const name = nameOf(n);
              return (
                <div key={name} className="st-side" data-active={savedNote.name === name || undefined}>
                  <button type="button" onClick={() => open(name)}>
                    <strong>{titleOf(name)}</strong>
                    {n.modified_ms && <small>{day(n.modified_ms)}</small>}
                  </button>
                </div>
              );
            })}
          </div>
        </aside>
        <main>
          {noteName || noteContent || savedNote.name ? (
            <>
              <div className="flex flex-wrap items-center gap-3">
                <input className="flex-1 basis-56 min-w-0 bg-transparent outline-none text-[21px] font-[640] tracking-[-0.015em] placeholder:text-[var(--text-muted)]" value={titleOf(noteName || "")} onChange={(e) => setNoteName(e.target.value)} placeholder="Notun adı" aria-label="Notun adı" />
                <div className="st-acts">
                  <PillGroup label="Görünüm" value={mode} onChange={setMode} options={[{ value: "write", label: "Yaz" }, { value: "read", label: "Oku" }]} />
                  {noteVersions.length > 0 && titleOf(noteName) === titleOf(savedNote.name) && (
                    <PanelMenu
                      label="Notun geçmişi"
                      icon={History}
                      items={noteVersions.slice(0, 15).map((v) => ({
                        id: v.saved_ms,
                        label: new Date(v.saved_ms).toLocaleString("tr-TR", { dateStyle: "medium", timeStyle: "short" }),
                        onSelect: () => openOld(v.version),
                      }))}
                    />
                  )}
                  <IconButton icon={Copy} label="Notu kopyala" disabled={!noteContent} onClick={async () => (await copyText(noteContent)) && toast?.("Not kopyalandı.")} />
                  {stored && <IconButton danger icon={Trash2} label="Notu sil" disabled={isBusy("deleteNote")} onClick={remove} />}
                  <Button size="md" variant="primary" disabled={!canSave || (!isDirty && stored)} title="Ctrl+S" onClick={saveNote}>{isBusy("saveNote") ? "Kaydediliyor…" : "Kaydet"}</Button>
                </div>
              </div>
              {mode === "write" ? (
                <textarea className="st-sheet" value={noteContent} onChange={(e) => setNoteContent(e.target.value)} placeholder="Yazmaya başla. Başlık için satırın başına # koy." aria-label="Notun metni" />
              ) : (
                <div className="flex-1 min-h-0 overflow-y-auto pr-2"><div className="max-w-[76ch]">{noteContent?.trim() ? <MarkdownBlock content={noteContent} theme={light ? "light" : "dark"} /> : <Nothing>Not boş.</Nothing>}</div></div>
              )}
              <p className="text-[12.5px] text-[var(--text-muted)] tabular">{words.toLocaleString("tr-TR")} kelime{isDirty ? ", kaydedilmedi" : ""}</p>
            </>
          ) : (
            <EmptyState icon={NotebookPen} title="Defterin boş" desc="Yazdığın notları asistan da okuyabilir ve sohbette kullanabilir." action={<Button size="md" variant="primary" onClick={create}>İlk notu yaz</Button>} />
          )}
        </main>
      </div>
    </>
  );
}
