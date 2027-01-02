import React, { useEffect, useMemo, useState } from "react";
import { AtSign, Plus, Sparkles, Trash2 } from "lucide-react";
import { Button, useLightTheme } from "../../common/ui.jsx";
import MarkdownBlock from "../../markdown/MarkdownBlock.jsx";
import { foldTr } from "../../../utils/chat/chatHelpers.js";
import { copyText } from "../../../utils/files/clipboard.js";
import { splitFrontmatter } from "../../../utils/chat/frontmatter.js";
import { PillGroup } from "../common/SettingControls.jsx";
import { useSaveKey } from "./RulesPage.jsx";
import { BulkBar, Checkbox, EmptyState, Field, IconButton, Nothing, PageActions, SearchInput, Tag } from "../common/StudioPrimitives.jsx";

export default function SkillsPage({
  skills, selectedSkill, setSelectedSkill, skillContent, setSkillContent, selectedSkills, setSelectedSkills,
  creatingSkill, setCreatingSkill, newSkillForm, setNewSkillForm, createSkill, saveSkill, deleteSkill, bulkDeleteSkills,
  confirmAction, isBusy, toast,
}) {
  const [skillQ, setSkillQ] = useState("");
  const [mode, setMode] = useState("read");
  const light = useLightTheme();

  const isDirty = Boolean(selectedSkill && !creatingSkill && skillContent !== (selectedSkill.content || ""));
  useSaveKey(() => selectedSkill && !creatingSkill && !isBusy("saveSkill") && saveSkill?.());

  // Sayfa boş açılmasın: ilk beceri kendiliğinden gösterilir.
  useEffect(() => {
    if (selectedSkill || creatingSkill || !skills.length) return;
    setSelectedSkill(skills[0]);
    setSkillContent(skills[0].content || "");
  }, [skills, selectedSkill, creatingSkill, setSelectedSkill, setSkillContent]);

  const filteredSkills = useMemo(() => {
    const q = foldTr(skillQ.trim());
    return skills.filter((s) => foldTr(`${s.name || ""} ${s.description || ""}`).includes(q));
  }, [skills, skillQ]);

  const confirmDiscardIfDirty = async () => {
    if (!isDirty) return true;
    return confirmAction({
      title: "Kaydedilmemiş değişiklik",
      description: `"${selectedSkill?.name}" becerisindeki kaydedilmemiş düzenlemeler silinecek. Devam edilsin mi?`,
      confirmText: "Kaydetmeden geç",
      tone: "danger",
      icon: "skill",
    });
  };
  const open = async (s) => {
    if (selectedSkill?.name === s.name && !creatingSkill) return;
    if (!(await confirmDiscardIfDirty())) return;
    setCreatingSkill(false);
    setSelectedSkill(s);
    setSkillContent(s.content || "");
    setMode("read");
  };
  const startNew = async () => {
    if (!(await confirmDiscardIfDirty())) return;
    setCreatingSkill(true);
    setSelectedSkill(null);
  };
  const { body } = splitFrontmatter(skillContent);

  return (
    <>
      <PageActions>{!creatingSkill && <Button size="md" variant="primary" onClick={startNew}><Plus className="w-4 h-4" /> Yeni beceri</Button>}</PageActions>
      <div className="st-split">
        <aside>
          <SearchInput value={skillQ} onChange={setSkillQ} placeholder="Beceri ara" />
          {selectedSkills.length > 0 && (
            <BulkBar
              count={selectedSkills.length}
              total={filteredSkills.length}
              busy={isBusy("bulkSkills")}
              onSelectAll={() => setSelectedSkills(filteredSkills.map((s) => s.name))}
              onClear={() => setSelectedSkills([])}
              onDelete={bulkDeleteSkills}
            />
          )}
          <div className="st-scroll">
            {!filteredSkills.length && <Nothing>{skills.length ? "Eşleşen beceri yok." : "Henüz beceri yok."}</Nothing>}
            {filteredSkills.map((s) => {
              const checked = selectedSkills.includes(s.name);
              return (
                <div key={s.name} className={`st-side group ${selectedSkills.length ? "is-picking" : ""}`} data-active={(selectedSkill?.name === s.name && !creatingSkill) || undefined}>
                  <button type="button" onClick={() => open(s)}>
                    <strong>{s.name}</strong>
                    {s.description && <small title={s.description}>{s.description}</small>}
                  </button>
                  <Checkbox label={`${s.name}: seç`} checked={checked} onChange={(val) => setSelectedSkills((prev) => (val ? [...prev, s.name] : prev.filter((x) => x !== s.name)))} />
                </div>
              );
            })}
          </div>
        </aside>

        <main>
          {creatingSkill ? (
            <>
              <h3 className="text-[19px] font-[620] tracking-[-0.012em]">Yeni beceri</h3>
              <div className="st-form">
                <Field label="Ad" hint="Sohbette @ad yazarak çağırırsın."><input autoFocus className="ui-input" value={newSkillForm.name} onChange={(e) => setNewSkillForm({ ...newSkillForm, name: e.target.value })} placeholder="unity-yardim" /></Field>
                <Field label="Ne zaman kullanılsın?" hint="Asistan bu cümleye bakıp kendisi karar verir."><input className="ui-input" value={newSkillForm.description} onChange={(e) => setNewSkillForm({ ...newSkillForm, description: e.target.value })} placeholder="Unity projesinde hata ayıklarken" /></Field>
              </div>
              <Field label="Yönerge" className="flex-1"><textarea className="ui-input flex-1 min-h-[220px] resize-none" value={newSkillForm.body} onChange={(e) => setNewSkillForm({ ...newSkillForm, body: e.target.value })} placeholder="İşin nasıl yapılacağını adım adım anlat…" /></Field>
              <div className="st-acts justify-end">
                <Button size="md" variant="ghost" onClick={() => setCreatingSkill(false)}>Vazgeç</Button>
                <Button size="md" variant="primary" disabled={isBusy("saveSkill")} onClick={createSkill}>Beceriyi oluştur</Button>
              </div>
            </>
          ) : selectedSkill ? (
            <>
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="min-w-0 flex-1 basis-64">
                  <h3 className="text-[19px] font-[620] tracking-[-0.012em] break-words">{selectedSkill.name}</h3>
                  {isDirty && <Tag tone="warn">Kaydedilmedi</Tag>}
                </div>
                <div className="st-acts">
                  <PillGroup label="Görünüm" value={mode} onChange={setMode} options={[{ value: "read", label: "Oku" }, { value: "edit", label: "Düzenle" }]} />
                  <IconButton icon={AtSign} label="Sohbette çağırma adını kopyala" onClick={async () => (await copyText(`@${selectedSkill.name}`)) && toast?.(`@${selectedSkill.name} kopyalandı.`)} />
                  <IconButton danger icon={Trash2} label="Beceriyi sil" onClick={() => deleteSkill(selectedSkill.name)} />
                  {(isDirty || mode === "edit") && <Button size="md" variant="primary" disabled={isBusy("saveSkill") || !isDirty} title="Ctrl+S" onClick={saveSkill}>Kaydet</Button>}
                </div>
              </div>
              {mode === "edit" ? (
                <textarea className="ui-input flex-1 min-h-[260px] resize-none font-mono !text-[13px]" value={skillContent} onChange={(e) => setSkillContent(e.target.value)} spellCheck={false} aria-label={`${selectedSkill.name} yönergesi`} />
              ) : (
                <div className="flex-1 min-h-0 overflow-y-auto pr-2">
                  {selectedSkill.description && <p className="text-[14px] text-[var(--text-secondary)] mb-5 max-w-[72ch]">{selectedSkill.description}</p>}
                  <div className="max-w-[76ch]"><MarkdownBlock content={body} theme={light ? "light" : "dark"} /></div>
                </div>
              )}
            </>
          ) : (
            <EmptyState icon={Sparkles} title="Asistana yeni bir iş öğret" desc="Bir işin nasıl yapılacağını bir kez yaz; asistan gerektiğinde açıp uygular." action={<Button size="md" variant="primary" onClick={startNew}>İlk beceriyi yaz</Button>} />
          )}
        </main>
      </div>
    </>
  );
}
