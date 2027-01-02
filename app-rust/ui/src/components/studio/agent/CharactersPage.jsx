import React, { useState } from "react";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { Button } from "../../common/ui.jsx";
import { Field, IconButton, PageActions, Section } from "../common/StudioPrimitives.jsx";
import StartCharacterChat from "../../v4/StartCharacterChat.jsx";
import { useStoredList } from "../../../hooks/app/useStoredList.js";
import Face from "../../common/CharacterFace.jsx";
import { FACES } from "../../common/characterArt.jsx";
import { STARTERS, faceOf, nameTaken } from "../../../utils/features/characters.js";

const EMPTY = { name: "", system_prompt: "", first_message: "", tags: "", face: "" };

function Editor({ start, list, saving, onSave, onClose, toast }) {
  const [form, setForm] = useState({ ...EMPTY, ...start, face: faceOf(start) });
  const set = (patch) => setForm((f) => ({ ...f, ...patch }));
  const submit = () => {
    if (!form.name.trim()) return toast?.("Karaktere bir ad ver.", "err");
    if (!form.system_prompt.trim()) return toast?.("Karakterin nasıl davranacağını yaz.", "err");
    if (nameTaken(list, form.name, start.id)) return toast?.("Bu adda bir karakter var. Başka bir ad seç.", "err");
    const { name, system_prompt, first_message, tags, face } = form;
    onSave({ name: name.trim(), system_prompt, first_message, tags, face });
  };
  return (
    <Section>
      <div className="flex items-center gap-5 mb-6">
        <Face character={form} size={84} />
        <div className="min-w-0">
          <h3 className="!text-[17px]">{form.name.trim() || "Yeni karakter"}</h3>
          <div className="st-faces" role="group" aria-label="Karakterin resmi">
            {FACES.map((f) => <button key={f} type="button" aria-label={`Resim: ${f}`} aria-pressed={form.face === f} onClick={() => set({ face: form.face === f ? "" : f })}><Face character={{ face: f }} size={34} /></button>)}
          </div>
        </div>
      </div>
      <div className="st-form">
        <Field label="Ad"><input autoFocus className="ui-input" value={form.name} onChange={(e) => set({ name: e.target.value })} placeholder="Kod ustası" /></Field>
        <Field label="Kısa tanıtım"><input className="ui-input" value={form.tags} onChange={(e) => set({ tags: e.target.value })} placeholder="Kod yazar, hatayı bulur" /></Field>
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
  const card = (c) => (
    <article key={c.id ?? c.name} className="st-char">
      <Face character={c} size={84} />
      <h4>{c.name}</h4>
      <p>{c.tags || c.system_prompt}</p>
      <footer>
        <StartCharacterChat character={c} toast={toast} />
        <IconButton icon={Pencil} label={`${c.name}: ${c.id ? "düzenle" : "değiştirip kaydet"}`} onClick={() => setEditing(c)} />
        {c.id && <IconButton danger icon={Trash2} label={`${c.name}: sil`} disabled={store.busy === `del-${c.id}`} onClick={() => store.remove(c.id, { title: "Karakteri sil", description: `${c.name} silinecek. Onunla yaptığın sohbetler durur.` }, "Karakter silindi.")} />}
      </footer>
    </article>
  );
  return (
    <>
      <PageActions>
        <Button size="md" variant="primary" data-setting="character-new" onClick={() => setEditing(EMPTY)}><Plus className="w-4 h-4" /> Yeni karakter</Button>
      </PageActions>
      {list.length > 0 && <div className="st-cast">{list.map(card)}</div>}
      {store.list && offers.length > 0 && (
        <Section title={list.length ? "Hazır karakterler" : "Bir karakterle başla"} desc="Sohbet açınca listene eklenir; adını, resmini ve davranışını istediğin gibi değiştirebilirsin.">
          <div className="st-cast">{offers.map(card)}</div>
        </Section>
      )}
    </>
  );
}
