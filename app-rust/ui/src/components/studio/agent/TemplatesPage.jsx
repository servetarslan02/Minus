import React, { useMemo, useState } from "react";
import { Copy, MessageSquareQuote, Pencil, Plus, Trash2 } from "lucide-react";
import { Button } from "../../common/ui.jsx";
import { EmptyState, Field, IconButton, PageActions, Row, Section } from "../common/StudioPrimitives.jsx";
import { useStoredList } from "../../../hooks/app/useStoredList.js";
import { copyText } from "../../../utils/files/clipboard.js";

const EMPTY = { title: "", category: "genel", content: "" };

export default function TemplatesPage({ tick, toast, onInsertText, onClose }) {
  const store = useStoredList({ url: "/api/library/templates", field: "templates", tick, toast, failed: "Şablonlar okunamadı" });
  const [form, setForm] = useState(null);
  const groups = useMemo(() => {
    const by = new Map();
    for (const t of store.list || []) by.set(t.category || "genel", [...(by.get(t.category || "genel") || []), t]);
    return [...by].sort((a, b) => a[0].localeCompare(b[0], "tr"));
  }, [store.list]);
  const set = (patch) => setForm((f) => ({ ...f, ...patch }));
  const save = async () => {
    if (!form.title.trim() || !form.content.trim()) return toast?.("Başlığı ve metni yaz.", "err");
    const { title, category, content } = form;
    if (await store.save({ title: title.trim(), category: category.trim() || "genel", content }, "Şablon kaydedildi.", form.id)) setForm(null);
  };
  const use = (t) => {
    onInsertText?.(t.content);
    onClose?.();
  };
  return (
    <>
      <PageActions>{!form && <Button size="md" variant="primary" onClick={() => setForm(EMPTY)}><Plus className="w-4 h-4" /> Yeni şablon</Button>}</PageActions>
      {form && (
        <Section title={form.id ? "Şablonu düzenle" : "Yeni şablon"}>
          <div className="st-form">
            <Field label="Başlık"><input autoFocus className="ui-input" value={form.title} onChange={(e) => set({ title: e.target.value })} placeholder="Haftalık özet" /></Field>
            <Field label="Grup"><input className="ui-input" value={form.category} onChange={(e) => set({ category: e.target.value })} placeholder="genel" /></Field>
            <Field label="Metin" className="is-full"><textarea className="ui-input min-h-[150px] resize-y" value={form.content} onChange={(e) => set({ content: e.target.value })} placeholder="Aşağıdaki notlardan haftanın özetini çıkar…" /></Field>
          </div>
          <div className="st-acts justify-end mt-4">
            <Button size="md" variant="ghost" onClick={() => setForm(null)}>Vazgeç</Button>
            <Button size="md" variant="primary" disabled={store.busy === "save"} onClick={save}>{store.busy === "save" ? "Kaydediliyor…" : "Şablonu kaydet"}</Button>
          </div>
        </Section>
      )}
      {store.list && !store.list.length && !form && (
        <EmptyState icon={MessageSquareQuote} title="Henüz şablon yok" desc="Sık sık baştan yazdığın bir istek varsa buraya kaydet; sonra tek tıkla mesaj kutusuna gelir." action={<Button size="md" variant="primary" onClick={() => setForm(EMPTY)}>İlk şablonu yaz</Button>} />
      )}
      {groups.map(([name, items]) => (
        <Section key={name} title={name.charAt(0).toLocaleUpperCase("tr") + name.slice(1)} count={items.length}>
          <div className="st-list">
            {items.map((t) => (
              <Row
                key={t.id}
                title={t.title}
                desc={<span className="line-clamp-2">{t.content}</span>}
                right={
                  <>
                    <Button size="sm" variant="secondary" onClick={() => use(t)}>Sohbete ekle</Button>
                    <IconButton icon={Copy} label={`${t.title}: kopyala`} onClick={async () => (await copyText(t.content)) && toast?.("Şablon kopyalandı.")} />
                    <IconButton icon={Pencil} label={`${t.title}: düzenle`} onClick={() => setForm({ id: t.id, title: t.title, category: t.category, content: t.content })} />
                    <IconButton danger icon={Trash2} label={`${t.title}: sil`} onClick={() => store.remove(t.id, { title: "Şablonu sil", description: `“${t.title}” silinecek.` }, "Şablon silindi.")} />
                  </>
                }
              />
            ))}
          </div>
        </Section>
      ))}
    </>
  );
}
