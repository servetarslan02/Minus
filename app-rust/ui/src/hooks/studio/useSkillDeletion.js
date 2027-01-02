import { apiOk, api } from '../../api.js';

// Beceri silme.
export function useSkillDeletion({
  confirmAction, toast, selectedSkill, setSelectedSkill, setSelectedSkills, loadSkills, selectedSkills,
  setBusy,
}) {
  const deleteSkill = async (name) => {
    const ok = await confirmAction({
      title: "Beceriyi Sil",
      description: `"${name}" becerisi kaldırılacak. Dosyaları 90 gün data/veri/beceri-gecmisi klasöründe kalır, oradan geri alınabilir.`,
      confirmText: "Sil",
      tone: "danger",
      icon: "skill",
    });
    if (!ok) return;
    try {
      await apiOk(`/api/skills/${encodeURIComponent(name)}`, { method: "DELETE" });
      toast(`'${name}' silindi.`);
      if (selectedSkill?.name === name) setSelectedSkill(null);
      setSelectedSkills((prev) => prev.filter((x) => x !== name));
      await loadSkills();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const bulkDeleteSkills = async () => {
    if (!selectedSkills.length) return;
    const ok = await confirmAction({
      title: `${selectedSkills.length} Beceriyi Diskten Sil`,
      description: "Seçili tüm beceriler ve klasörleri diskten kalıcı olarak silinecek.",
      confirmText: "Tümünü Sil",
      tone: "danger",
      icon: "skill",
    });
    if (!ok) return;
    setBusy("bulkSkills", true);
    try {
      const results = await Promise.allSettled(
        selectedSkills.map((name) =>
          api(`/api/skills/${encodeURIComponent(name)}`, { method: "DELETE" })
        )
      );
      const okCount = results.filter((r) => r.status === "fulfilled").length;
      const failCount = results.length - okCount;
      if (failCount === 0) {
        toast(`${okCount} beceri silindi.`);
      } else {
        toast(`${okCount} beceri silindi, ${failCount} tanesi silinemedi.`, "err");
      }
      if (selectedSkill && selectedSkills.includes(selectedSkill.name)) setSelectedSkill(null);
      setSelectedSkills([]);
      await loadSkills();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("bulkSkills", false);
    }
  };
  return { deleteSkill, bulkDeleteSkills };
}
