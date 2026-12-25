import React, { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import { AtSign, BookOpen, Check, Copy, FileText, Plus, Save, Trash2 } from "lucide-react";
import { Badge, Button } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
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
  isBusy,
}) {
  const [skillQ, setSkillQ] = useState("");
  const [copiedHandle, setCopiedHandle] = useState(false);
  const copyTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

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
      <div className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden grid grid-cols-1 lg:grid-cols-12">
        {/* Left Sidebar: Skill Catalog */}
        <div className="lg:col-span-4 min-h-0 border-b lg:border-b-0 lg:border-r border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/40 flex flex-col">
          <div className="p-3 border-b border-[var(--border-subtle)] flex items-center gap-2 shrink-0">
            <SearchInput
              value={skillQ}
              onChange={setSkillQ}
              placeholder="Beceri ara…"
              className="flex-1"
            />
            <Button
              size="xs"
              variant="primary"
              onClick={() => {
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
                    onClick={() => {
                      setCreatingSkill(false);
                      setSelectedSkill(s);
                      setSkillContent(s.content || "");
                    }}
                    className={`relative flex items-start gap-2.5 px-3.5 py-3 transition cursor-pointer ${
                      active ? "bg-[var(--accent-soft)]/70" : "hover:bg-[var(--bg-hover)]/70"
                    }`}
                  >
                    {active && (
                      <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-[var(--accent)]" />
                    )}
                    <div className="mt-0.5">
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
                        <span className="font-mono text-xs font-semibold truncate">@{s.name}</span>
                      </div>
                      <div className="text-[11px] text-[var(--text-muted)] line-clamp-2 mt-0.5 leading-snug">
                        {s.description || "Açıklama belirtilmedi"}
                      </div>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </div>

        {/* Right Pane: Skill Editor / Creator */}
        <div className="lg:col-span-8 min-h-0 flex flex-col">
          {creatingSkill ? (
            <>
              <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <Plus className="w-4 h-4 text-[var(--accent-text)]" />
                  <span className="text-[13px] font-semibold">Yeni Beceri Oluştur</span>
                </div>
                <div className="flex items-center gap-1.5">
                  <Button size="xs" variant="ghost" onClick={() => setCreatingSkill(false)}>
                    İptal
                  </Button>
                  <Button size="xs" variant="primary" disabled={isBusy("saveSkill")} onClick={createSkill}>
                    <Save className="w-3 h-3" />
                    Oluştur
                  </Button>
                </div>
              </div>
              <div className="p-5 space-y-4 flex-1 flex flex-col">
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <div className="space-y-1">
                    <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                      Beceri Kimliği
                    </span>
                    <input
                      value={newSkillForm.name}
                      onChange={(e) => setNewSkillForm({ ...newSkillForm, name: e.target.value })}
                      placeholder="ör. unity-yardim"
                      className="w-full ui-input font-mono text-xs"
                    />
                  </div>
                  <div className="space-y-1">
                    <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                      Kısa Açıklama
                    </span>
                    <input
                      value={newSkillForm.description}
                      onChange={(e) =>
                        setNewSkillForm({ ...newSkillForm, description: e.target.value })
                      }
                      placeholder="Bu beceri ne zaman devreye girer?"
                      className="w-full ui-input text-xs"
                    />
                  </div>
                </div>
                <div className="space-y-1.5 flex-1 flex flex-col">
                  <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                    SKILL.md Yönergesi
                  </span>
                  <textarea
                    value={newSkillForm.body}
                    onChange={(e) => setNewSkillForm({ ...newSkillForm, body: e.target.value })}
                    rows={14}
                    placeholder="Adım adım beceri talimatlarını Markdown olarak yaz…"
                    className="flex-1 w-full font-mono text-xs leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-4 outline-none focus:border-[var(--accent-border)]"
                  />
                </div>
              </div>
            </>
          ) : selectedSkill ? (
            <>
              <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex flex-wrap items-center justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <FileText className="w-3.5 h-3.5 text-[var(--accent-text)] shrink-0" />
                    <span className="text-[13px] font-semibold font-mono truncate">
                      {selectedSkill.name}/SKILL.md
                    </span>
                    <Badge tone="neutral">{lines} satır · {words} kelime</Badge>
                  </div>
                  {selectedSkill.description && (
                    <p className="text-[11px] text-[var(--text-muted)] truncate mt-0.5">
                      {selectedSkill.description}
                    </p>
                  )}
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <Button
                    size="xs"
                    variant="secondary"
                    onClick={() => copyMention(selectedSkill.name)}
                    title="Sohbette kullanmak için @etiketi kopyala"
                  >
                    {copiedHandle ? (
                      <Check className="w-3 h-3 text-[var(--success-text)]" />
                    ) : (
                      <AtSign className="w-3 h-3" />
                    )}
                    @{selectedSkill.name}
                  </Button>
                  <Button size="xs" variant="danger" onClick={() => deleteSkill(selectedSkill.name)}>
                    <Trash2 className="w-3 h-3" />
                    Sil
                  </Button>
                  <Button size="xs" variant="primary" disabled={isBusy("saveSkill")} onClick={saveSkill}>
                    <Save className="w-3 h-3" />
                    Kaydet
                  </Button>
                </div>
              </div>
              <div className="p-4 flex-1 flex flex-col">
                <textarea
                  value={skillContent}
                  onChange={(e) => setSkillContent(e.target.value)}
                  rows={19}
                  spellCheck={false}
                  className="flex-1 w-full font-mono text-xs leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-4 outline-none focus:border-[var(--accent-border)]"
                />
              </div>
            </>
          ) : (
            <div className="p-8 flex-1 flex items-center justify-center">
              <EmptyState
                icon={BookOpen}
                title="Bir beceri seç veya yeni oluştur"
                desc="Beceriler sohbet sırasında @beceri-adi etiketiyle doğrudan modele enjekte edilir."
                action={
                  <Button size="xs" variant="primary" onClick={() => setCreatingSkill(true)}>
                    <Plus className="w-3 h-3" />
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
