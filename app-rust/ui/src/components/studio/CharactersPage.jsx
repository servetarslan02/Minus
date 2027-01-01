import React, { useState } from "react";
import { Copy, Pencil, Plus, Trash2 } from "lucide-react";
import { Button } from "../ui.jsx";
import { Field, IconButton, PageActions, Section } from "./StudioPrimitives.jsx";
import StartCharacterChat from "../v4/StartCharacterChat.jsx";
import { useStoredList } from "../../hooks/useStoredList.js";
import { copyText } from "../../utils/clipboard.js";
import Face from "../CharacterFace.jsx";
import { STARTERS, nameTaken } from "../../utils/characters.js";

const EMPTY = { name: "", system_prompt: "", first_message: "", tags: "" };

function Editor({ start, list, saving, onSave, onClose, toast }) {
  const [form, setForm] = useState({ ...EMPTY, ...start });
  const set = (patch) => setForm((f) => ({ ...f, ...patch }));
  const submit = () => {
    if (!form.name.trim()) return toast?.("Karaktere bir ad ver.", "err");
    if (!form.system_prompt.trim()) return toast?.("Karakterin nasıl davranacağını yaz.", "err");
    if (nameTaken(list, form.name, start.id)) return toast?.("Bu adda bir karakter var. Başka bir ad seç.", "err");
    const { name, system_prompt, first_message, tags } = form;
    onSave({ name: name.trim(), system_prompt, first_message, tags });
  };
  return (
    <Section>
      <div className="flex items-center gap-4 mb-5">
        <Face name={form.name} />
        <h3 className="!text-[17px]">{form.name.trim() || "Yeni karakter"}</h3>
      </div>
      <div className="st-form">
        <Field label="Ad"><input autoFocus className="ui-input" value={form.name} onChange={(e) => set({ name: e.target.value })} placeholder="Kod ustası" /></Field>
        <Field label="Etiketler"><input className="ui-input" value={form.tags} onChange={(e) => set({ tags: e.target.value })} placeholder="kod, türkçe" /></Field>
        <Field label="Nasıl biri, nasıl davranır?" className="is-full"><textarea className="ui-input min-h-[170px] resize-y" value={form.system_prompt} onChange={(e) => set({ system_prompt: e.target.value })} placeholder="Deneyimli bir yazılımcısın. Kısa konuşur, önce kodu okursun…" /></Field>
        <Field label="Sohbeti açış sözü" hint="Boş bırakırsan ilk sözü sen söylersin." className="is-full"><input className="ui-input" value={form.first_message} onChange={(e) => set({ first_message: e.target.value })} placeholder="Merhaba! Ne üstünde çalışıyoruz?" /></Field>
      </div>
      <div className="st-acts justify-end mt-5">
        <Button size="md" variant="ghost" onClick={onClose}>Vazgeç</Button>
        <Button size="md" variant="primary" disabled={saving} onClick={submit}>{saving ? "Kaydediliyor…" : "Karakteri kaydet"}</Button>
      </div>
    </Section>
  );
}

export default function CharactersPage({ place, tick, toast }) {
  const store = useStoredList({ url: "/api/characters", field: "characters", tick, toast, failed: "Karakterler okunamadı" });
  const list = store.list || [];
  const [editing, setEditing] = useState(place.item === "character-new" ? EMPTY : null);

  if (editing) {
    return (
      <Editor
        key={editing.id || editing.name}
        start={editing}
        list={list}
        saving={store.busy === "save"}
        toast={toast}
        onClose={() => setEditing(null)}
        onSave={async (item) => (await store.save(item, `${item.name} kaydedildi.`, editing.id)) && setEditing(null)}
      />
    );
  }
  const offers = STARTERS.filter((s) => !nameTaken(list, s.name));
  return (
    <>
      <PageActions>
        <Button size="md" variant="primary" data-setting="character-new" onClick={() => setEditing(EMPTY)}><Plus className="w-4 h-4" /> Yeni karakter</Button>
      </PageActions>
      {list.length > 0 && (
        <div className="st-cast">
          {list.map((c) => (
            <article key={c.id} className="st-char">
              <div className="flex items-center gap-3 min-w-0">
                <Face name={c.name} />
                <div className="min-w-0">
                  <h4>{c.name}</h4>
                  {c.tags && <small className="text-[12.5px] text-[var(--text-muted)]">{c.tags}</small>}
                </div>
              </div>
              <p>{c.system_prompt}</p>
              <footer>
                <StartCharacterChat character={c} toast={toast} />
                <span className="flex-1" />
                <IconButton icon={Pencil} label={`${c.name}: düzenle`} onClick={() => setEditing(c)} />
                <IconButton icon={Copy} label={`${c.name}: talimatını kopyala`} onClick={async () => (await copyText(c.system_prompt)) && toast?.("Karakterin talimatı kopyalandı.")} />
                <IconButton danger icon={Trash2} label={`${c.name}: sil`} disabled={store.busy === `del-${c.id}`} onClick={() => store.remove(c.id, { title: "Karakteri sil", description: `${c.name} silinecek. Onunla yaptığın sohbetler durur.` }, "Karakter silindi.")} />
              </footer>
            </article>
          ))}
        </div>
      )}
      {store.list && offers.length > 0 && (
        <Section title={list.length ? "Hazır karakterler" : "Bir hazır karakterle başla"} desc="Seçtiğin karakter düzenleme ekranında açılır; istediğini değiştirip kaydet.">
          <div className="st-list st-pick">
            {offers.map((s) => (
              <button key={s.name} type="button" className="flex items-center gap-3.5 py-3 text-left cursor-pointer min-w-0" onClick={() => setEditing(s)}>
                <Face name={s.name} />
                <span className="min-w-0 flex-1">
                  <strong className="block text-[14px] font-[550]">{s.name}</strong>
                  <span className="block text-[13px] text-[var(--text-secondary)] line-clamp-2">{s.system_prompt}</span>
                </span>
                <Plus className="w-4 h-4 text-[var(--text-muted)] shrink-0" aria-hidden="true" />
              </button>
            ))}
          </div>
        </Section>
      )}
    </>
  );
}
