import React, { useEffect, useMemo, useRef, useState } from "react";
import { ChevronRight, Plus, Trash2 } from "lucide-react";
import { foldTr } from "../../utils/chatHelpers.js";
import { copyText } from "../../utils/clipboard.js";
import { Button, Mark } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { Editor, Empty, Field, ListItem, Module, More, Page, Split } from "../settings/kit.jsx";
import { BulkBar, Checkbox, SearchInput } from "./StudioPrimitives.jsx";

/** Beceriler kartı: aranabilir kısa liste. Bir beceriye dokununca düzenleme penceresi açılır. */
export function SkillsCard({ skills, loading, selectedSkill, skillContent, creatingSkill, setCreatingSkill, setSelectedSkill, setSkillContent, openSheet }) {
  const [q, setQ] = useState("");
  const words = foldTr(q.trim());
  const shown = useMemo(() => skills.filter((s) => foldTr(`${s.name} ${s.description || ""}`).includes(words)), [skills, words]);
  const unsaved = Boolean(selectedSkill && !creatingSkill && skillContent !== (selectedSkill.content || ""));
  const open = (s) => {
    // Kaydedilmemiş yönerge varsa üstüne yazılmaz; pencere onunla açılır, geçiş orada sorulur.
    if (!unsaved) {
      setCreatingSkill(false);
      setSelectedSkill(s);
      setSkillContent(s.content || "");
    }
    openSheet("skills");
  };
  return (
    <Module
      id="skills"
      sub={skills.length ? `${skills.length} beceri` : loading ? "Okunuyor" : "Henüz beceri yok"}
      badge={unsaved && <span className="set-tag" data-tone="warn">Kaydedilmedi</span>}
      actions={<Button data-open-sheet="skills" onClick={() => openSheet("skills")}>Düzenle</Button>}
    >
      {skills.length > 6 && <SearchInput value={q} onChange={setQ} placeholder="Becerilerde ara" className="mb-1" />}
      <More
        items={shown}
        first={7}
        noun="beceri"
        reset={words}
        render={(s) => (
          <button key={s.name} type="button" className="set-list-row cv-row" title={s.name} onClick={() => open(s)}>
            <span className="set-list-text"><span className="truncate">{s.name}</span>{s.description && <small>{s.description}</small>}</span>
            <ChevronRight className="w-4 h-4 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
          </button>
        )}
      />
      {shown.length === 0 && !loading && <Empty title={skills.length ? "Eşleşen beceri yok" : "Henüz beceri yok"} desc={skills.length ? "" : "Modelin izleyeceği adımları bir beceri olarak yazabilirsin."} />}
    </Module>
  );
}

export default function SkillsTab({
  skills,
  selectedSkill,
  setSelectedSkill,
  skillContent,
  setSkillContent,
  selectedSkills,
  setSelectedSkills,
  creatingSkill,
  setCreatingSkill,
  newSkillForm,
  setNewSkillForm,
  createSkill,
  saveSkill,
  deleteSkill,
  bulkDeleteSkills,
  confirmAction,
  isBusy,
}) {
  const [skillQ, setSkillQ] = useState("");
  const [copiedHandle, setCopiedHandle] = useState(false);
  const copyTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  useEffect(() => {
    if (!selectedSkill || creatingSkill) return;
    const onKey = (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if (!isBusy("saveSkill")) saveSkill?.();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selectedSkill, creatingSkill, isBusy, saveSkill]);

  const filteredSkills = useMemo(() => {
    const q = foldTr(skillQ.trim());
    return skills.filter((s) => foldTr(`${s.name} ${s.description || ""}`).includes(q));
  }, [skills, skillQ]);

  const words = (skillContent || "").trim() ? skillContent.trim().split(/\s+/).length : 0;
  const isDirty = Boolean(
    selectedSkill && !creatingSkill && skillContent !== (selectedSkill.content || "")
  );

  const confirmDiscardIfDirty = async () => {
    if (!isDirty) return true;
    if (typeof confirmAction === "function") {
      return await confirmAction({
        title: "Kaydedilmemiş Değişiklikler",
        description: `"${selectedSkill?.name}" becerisindeki kaydedilmemiş düzenlemeler silinecek. Devam edilsin mi?`,
        confirmText: "Kaydetmeden Geç",
        tone: "danger",
        icon: "skill",
      });
    }
    return true;
  };

  const copyMention = async (name) => {
    if (!(await copyText(`@${name}`))) return;
    setCopiedHandle(true);
    clearTimeout(copyTimerRef.current);
    copyTimerRef.current = setTimeout(() => setCopiedHandle(false), 1400);
  };

  return (
    <Page
      desc="Sohbette @beceri-adı yazınca bu yönergeler modele eklenir."
      actions={
        <Button
          variant="primary"
          onClick={async () => {
            if (!(await confirmDiscardIfDirty())) return;
            setCreatingSkill(true);
            setSelectedSkill(null);
          }}
        >
          <Plus className="w-3.5 h-3.5" /> Yeni beceri
        </Button>
      }
    >
      <BulkBar count={selectedSkills.length} total={filteredSkills.length} busy={isBusy("bulkSkills")} onSelectAll={() => setSelectedSkills(filteredSkills.map((s) => s.name))} onClear={() => setSelectedSkills([])} onDelete={bulkDeleteSkills} />
      <div className="contents" data-setting="skills">
        <Split
          listHead={<SearchInput value={skillQ} onChange={setSkillQ} placeholder="Beceri ara" className="flex-1" />}
          list={
            filteredSkills.length === 0 ? (
              <Empty title={skills.length ? "Eşleşen beceri yok" : "Henüz beceri yok"} />
            ) : (
              <More items={filteredSkills} first={60} step={100} noun="beceri" reset={skillQ} render={(s) => (
                <ListItem
                  key={s.name}
                  active={selectedSkill?.name === s.name}
                  title={s.name}
                  desc={s.description}
                  lead={<Checkbox label={`${s.name} seç`} checked={selectedSkills.includes(s.name)} onChange={(val) => setSelectedSkills((prev) => (val ? [...prev, s.name] : prev.filter((x) => x !== s.name)))} />}
                  onClick={async () => {
                    if (selectedSkill?.name === s.name && !creatingSkill) return;
                    if (!(await confirmDiscardIfDirty())) return;
                    setCreatingSkill(false);
                    setSelectedSkill(s);
                    setSkillContent(s.content || "");
                  }}
                />
              )} />
            )
          }
        >
          {creatingSkill ? (
            <>
              <div className="set-split-bar">
                <strong className="flex-1 font-medium">Yeni beceri</strong>
                <Button variant="ghost" onClick={() => setCreatingSkill(false)}>Vazgeç</Button>
                <Button variant="primary" disabled={isBusy("saveSkill") || !newSkillForm.name.trim()} onClick={createSkill}>Oluştur</Button>
              </div>
              <div className="set-split-body">
                <Field label="Adı">
                  <input autoFocus value={newSkillForm.name} onChange={(e) => setNewSkillForm({ ...newSkillForm, name: e.target.value })} placeholder="unity-yardim" className="ui-input" />
                </Field>
                <Field label="Ne zaman kullanılır">
                  <input value={newSkillForm.description} onChange={(e) => setNewSkillForm({ ...newSkillForm, description: e.target.value })} className="ui-input" />
                </Field>
                <div className="set-frame min-h-[200px]">
                  <Editor value={newSkillForm.body} onChange={(v) => setNewSkillForm({ ...newSkillForm, body: v })} label="Yönerge" placeholder="Modelin izleyeceği adımlar" />
                </div>
              </div>
            </>
          ) : selectedSkill ? (
            <>
              <div className="set-split-bar">
                <strong className="min-w-0 flex-1 truncate font-medium">{selectedSkill.name}</strong>
                <Button title="Sohbete yapıştırmak için kopyala" onClick={() => copyMention(selectedSkill.name)}>{copiedHandle ? "Kopyalandı" : `@${selectedSkill.name}`}</Button>
                <PanelButton icon={Trash2} label="Beceriyi sil" danger onClick={() => deleteSkill(selectedSkill.name)} />
                <Button variant="primary" title="Kaydet (Ctrl+S)" disabled={isBusy("saveSkill") || !isDirty} onClick={saveSkill}>Kaydet</Button>
              </div>
              <Editor value={skillContent} onChange={setSkillContent} label={`${selectedSkill.name} yönergesi`} footer={<span className="flex items-center gap-2">{isDirty && <Mark state="wait" />}{isDirty ? "Kaydedilmedi" : `${words.toLocaleString("tr-TR")} kelime`}</span>} />
            </>
          ) : (
            <Empty title="Bir beceri seç" desc="Yönergesini burada okuyup değiştirebilirsin." />
          )}
        </Split>
      </div>
    </Page>
  );
}
