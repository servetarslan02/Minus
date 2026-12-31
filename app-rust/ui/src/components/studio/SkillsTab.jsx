import React, { useEffect, useMemo, useRef, useState } from "react";
import { AtSign, BookOpen, Check, FileText, Plus, Save, Trash2 } from "lucide-react";
import { Badge, Button } from "../ui.jsx";
import { BulkBar, Checkbox, EmptyState, SearchInput } from "./StudioPrimitives.jsx";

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
    const q = skillQ.trim().toLowerCase();
    return skills.filter(
      (s) =>
        !q ||
        (s.name || "").toLowerCase().includes(q) ||
        (s.description || "").toLowerCase().includes(q)
    );
  }, [skills, skillQ]);

  const lines = (skillContent || "").split("\n").length;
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

  const copyMention = (name) => {
    navigator.clipboard?.writeText(`@${name}`)?.catch?.(() => {});
    setCopiedHandle(true);
    clearTimeout(copyTimerRef.current);
    copyTimerRef.current = setTimeout(() => setCopiedHandle(false), 1400);
  };

  return (
    <div className="h-full min-h-0 flex flex-col gap-3">
      <BulkBar
        count={selectedSkills.length}
        total={filteredSkills.length}
        busy={isBusy("bulkSkills")}
        onSelectAll={() => setSelectedSkills(filteredSkills.map((s) => s.name))}
        onClear={() => setSelectedSkills([])}
        onDelete={bulkDeleteSkills}
      />

      {/* Unified Framed Master-Detail Skill Studio */}
      <div className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden grid grid-cols-1 @3xl:grid-cols-12">
        {/* Left Sidebar: Skill Catalog */}
        <div className="@3xl:col-span-4 min-h-0 border-b @3xl:border-b-0 @3xl:border-r border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/40 flex flex-col">
          <div className="h-[52px] px-3.5 border-b border-[var(--border-subtle)] flex items-center gap-2 shrink-0">
            <SearchInput
              value={skillQ}
              onChange={setSkillQ}
              placeholder="Beceri ara…"
              className="flex-1 min-w-0"
            />
            <Button
              size="sm"
              variant="primary"
              className="!h-8 !rounded-xl shrink-0"
              onClick={async () => {
                if (!(await confirmDiscardIfDirty())) return;
                setCreatingSkill(true);
                setSelectedSkill(null);
              }}
            >
              <Plus className="w-3.5 h-3.5" />
              Yeni
            </Button>
          </div>

          <div className="flex-1 min-h-0 overflow-y-auto divide-y divide-[var(--border-subtle)]">
            {filteredSkills.length === 0 ? (
              <div className="p-6">
                <EmptyState icon={BookOpen} title="Beceri bulunamadı" />
              </div>
            ) : (
              filteredSkills.map((s) => {
                const active = selectedSkill?.name === s.name;
                const checked = selectedSkills.includes(s.name);
                return (
                  <div
                    key={s.name}
                    onClick={async () => {
                      if (selectedSkill?.name === s.name && !creatingSkill) return;
                      if (!(await confirmDiscardIfDirty())) return;
                      setCreatingSkill(false);
                      setSelectedSkill(s);
                      setSkillContent(s.content || "");
                    }}
                    className={`group relative flex items-start gap-2.5 px-3.5 py-2.5 transition cursor-pointer ${
                      active ? "bg-[var(--accent-soft)]/70" : "hover:bg-[var(--bg-hover)]/70"
                    }`}
                  >
                    {active && (
                      <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-[var(--accent)]" />
                    )}
                    <div
                      className={`mt-0.5 shrink-0 transition-opacity ${
                        checked || selectedSkills.length > 0
                          ? "opacity-100"
                          : "opacity-0 group-hover:opacity-100"
                      }`}
                    >
                      <Checkbox
                        checked={checked}
                        onChange={(val) =>
                          setSelectedSkills((prev) =>
                            val ? [...prev, s.name] : prev.filter((x) => x !== s.name)
                          )
                        }
                      />
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-mono text-[12.5px] font-semibold truncate">@{s.name}</span>
                      </div>
                      {s.description ? (
                        <div className="text-[11px] text-[var(--text-muted)] line-clamp-2 mt-0.5 leading-snug">
                          {s.description}
                        </div>
                      ) : null}
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </div>

        {/* Right Pane: Skill Editor / Creator */}
        <div className="@3xl:col-span-8 min-h-0 flex flex-col">
          {creatingSkill ? (
            <>
              <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between gap-3 shrink-0">
                <div className="flex items-center gap-2.5 min-w-0">
                  <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)] shrink-0">
                    <Plus className="w-4 h-4" />
                  </span>
                  <span className="text-[13.5px] font-semibold truncate">Yeni Beceri Oluştur</span>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <Button size="sm" variant="ghost" className="!h-8 !rounded-xl" onClick={() => setCreatingSkill(false)}>
                    İptal
                  </Button>
                  <Button size="sm" variant="primary" className="!h-8 !rounded-xl" disabled={isBusy("saveSkill")} onClick={createSkill}>
                    <Save className="w-3.5 h-3.5" />
                    Oluştur
                  </Button>
                </div>
              </div>
              <div className="p-4 space-y-3.5 flex-1 min-h-0 flex flex-col">
                <div className="grid grid-cols-1 @md:grid-cols-2 gap-3 shrink-0">
                  <div className="space-y-1">
                    <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                      Beceri Kimliği
                    </span>
                    <input
                      value={newSkillForm.name}
                      onChange={(e) => setNewSkillForm({ ...newSkillForm, name: e.target.value })}
                      placeholder="ör. unity-yardim"
                      className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
                    />
                  </div>
                  <div className="space-y-1">
                    <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                      Kısa Açıklama
                    </span>
                    <input
                      value={newSkillForm.description}
                      onChange={(e) =>
                        setNewSkillForm({ ...newSkillForm, description: e.target.value })
                      }
                      placeholder="Bu beceri ne zaman devreye girer?"
                      className="w-full ui-input !h-9 !rounded-xl text-xs"
                    />
                  </div>
                </div>
                <div className="space-y-1.5 flex-1 min-h-0 flex flex-col">
                  <span className="text-[11.5px] font-medium text-[var(--text-secondary)] shrink-0">
                    SKILL.md Yönergesi
                  </span>
                  <textarea
                    value={newSkillForm.body}
                    onChange={(e) => setNewSkillForm({ ...newSkillForm, body: e.target.value })}
                    placeholder="Adım adım beceri talimatlarını Markdown olarak yaz…"
                    className="flex-1 min-h-0 h-full w-full font-mono text-[12.5px] leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-4 outline-none focus:border-[var(--accent-border)] focus:shadow-[0_0_0_3px_var(--accent-soft)] transition resize-none"
                  />
                </div>
              </div>
            </>
          ) : selectedSkill ? (
            <>
              <div className="min-h-[52px] px-4 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between gap-3 shrink-0">
                <div className="flex items-center gap-2.5 min-w-0">
                  <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)] shrink-0">
                    <FileText className="w-4 h-4" />
                  </span>
                  <div className="min-w-0">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="text-[13px] font-semibold font-mono leading-tight truncate">
                        {selectedSkill.name}/SKILL.md
                      </span>
                      {isDirty && (
                        <Badge tone="warn">Kaydedilmedi</Badge>
                      )}
                    </div>
                    {selectedSkill.description && (
                      <p className="text-[11px] text-[var(--text-muted)] leading-tight truncate mt-0.5">
                        {selectedSkill.description}
                      </p>
                    )}
                  </div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <Button
                    size="sm"
                    variant="secondary"
                    className="!h-8 !rounded-xl"
                    onClick={() => copyMention(selectedSkill.name)}
                    title="Sohbette kullanmak için @etiketi kopyala"
                  >
                    {copiedHandle ? (
                      <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
                    ) : (
                      <AtSign className="w-3.5 h-3.5" />
                    )}
                    <span className="max-w-[120px] truncate">{selectedSkill.name}</span>
                  </Button>
                  <Button
                    size="sm"
                    variant="danger"
                    className="!h-8 !rounded-xl"
                    onClick={() => deleteSkill(selectedSkill.name)}
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    Sil
                  </Button>
                  <Button
                    size="sm"
                    variant="primary"
                    className="!h-8 !rounded-xl"
                    disabled={isBusy("saveSkill")}
                    onClick={saveSkill}
                  >
                    <Save className="w-3.5 h-3.5" />
                    Kaydet
                  </Button>
                </div>
              </div>
              <div className="p-4 flex-1 min-h-0 flex flex-col">
                <textarea
                  value={skillContent}
                  onChange={(e) => setSkillContent(e.target.value)}
                  spellCheck={false}
                  className="flex-1 min-h-0 h-full w-full font-mono text-[12.5px] leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-4 outline-none focus:border-[var(--accent-border)] focus:shadow-[0_0_0_3px_var(--accent-soft)] transition resize-none"
                />
              </div>
              <div className="h-9 px-4 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between gap-3 text-[11px] font-mono text-[var(--text-muted)] shrink-0">
                <span className="tabular">
                  {lines.toLocaleString("tr-TR")} satır · {words.toLocaleString("tr-TR")} kelime
                </span>
                <span className="flex items-center gap-2">
                  <Badge tone="neutral">Markdown</Badge>
                  <span className="px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
                    Ctrl+S
                  </span>
                </span>
              </div>
            </>
          ) : (
            <div className="p-8 flex-1 flex items-center justify-center">
              <EmptyState
                icon={BookOpen}
                title="Bir beceri seç veya yeni oluştur"
                desc="Beceriler sohbet sırasında @beceri-adi yazılarak modele doğrudan eklenir."
                action={
                  <Button size="sm" variant="primary" className="!h-8 !rounded-xl" onClick={() => setCreatingSkill(true)}>
                    <Plus className="w-3.5 h-3.5" />
                    Yeni Beceri Ekle
                  </Button>
                }
              />
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
