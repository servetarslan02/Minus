import { apiOk } from '../../api.js';

// Beceri oluşturma ve kaydetme.
export function useSkillEditing({
  newSkillForm, toast, skills, confirmAction, setBusy, setCreatingSkill, setNewSkillForm, loadSkills,
  setSelectedSkill, setSkillContent, selectedSkill, skillContent,
}) {
  const normalizeSkillSlug = (raw) =>
    String(raw || "")
      .trim()
      .replace(/İ/g, "i")
      .replace(/I/g, "i")
      .replace(/ı/g, "i")
      .toLowerCase()
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .replace(/ğ/g, "g")
      .replace(/ü/g, "u")
      .replace(/ş/g, "s")
      .replace(/ö/g, "o")
      .replace(/ç/g, "c")
      .replace(/[^a-z0-9_-]+/g, "-")
      .replace(/^[-_.]+|[-_]+$/g, "")
      .slice(0, 64);

  const createSkill = async () => {
    const name = normalizeSkillSlug(newSkillForm.name);
    if (!name) return toast("Geçerli bir beceri adı gerekli (a-z, 0-9, '-', '_').", "err");
    if (skills.some((s) => s.name === name) && typeof confirmAction === "function") {
      const ok = await confirmAction({
        title: "Mevcut Becerinin Üzerine Yaz",
        description: `"${name}" adında bir beceri zaten var. Devam ederseniz mevcut SKILL.md içeriği değiştirilecek.`,
        confirmText: "Üzerine Yaz",
        tone: "danger",
        icon: "skill",
      });
      if (!ok) return;
    }
    setBusy("saveSkill", true);
    try {
      const rawDesc = String(newSkillForm.description || name).replace(/[\r\n]+/g, " ").trim();
      const quotedDesc = JSON.stringify(rawDesc || name);
      const md = `---\nname: ${name}\ndescription: ${quotedDesc}\n---\n\n# ${name}\n\n${newSkillForm.body || ""}\n`;
      await apiOk(`/api/skills/${encodeURIComponent(name)}`, {
        method: "POST",
        body: JSON.stringify({ content: md }),
      });
      toast(`'${name}' becerisi oluşturuldu.`);
      setCreatingSkill(false);
      setNewSkillForm({ name: "", description: "", body: "" });
      const list = await loadSkills();
      const created = list.find((s) => s.name === name);
      if (created) {
        setSelectedSkill(created);
        setSkillContent(created.content || md);
      }
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveSkill", false);
    }
  };

  const saveSkill = async () => {
    if (!selectedSkill?.name) return;
    setBusy("saveSkill", true);
    try {
      await apiOk(`/api/skills/${encodeURIComponent(selectedSkill.name)}`, {
        method: "POST",
        body: JSON.stringify({ content: skillContent }),
      });
      toast(`${selectedSkill.name}/SKILL.md kaydedildi.`);
      await loadSkills();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveSkill", false);
    }
  };
  return { createSkill, saveSkill };
}
