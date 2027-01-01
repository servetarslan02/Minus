import { useMemo, useRef, useState } from "react";
import { api } from "../api.js";

export function useStudioSkillsMemory({ setBusy, toast, confirmAction }) {
  const [skills, setSkills] = useState([]);
  const [selectedSkill, setSelectedSkill] = useState(null);
  const [skillContent, setSkillContent] = useState("");
  const [selectedSkills, setSelectedSkills] = useState([]);
  const [creatingSkill, setCreatingSkill] = useState(false);
  const [newSkillForm, setNewSkillForm] = useState({ name: "", description: "", body: "" });

  // MEMORY
  const [memData, setMemData] = useState(null);
  const [memQ, setMemQ] = useState("");
  const [memCat, setMemCat] = useState("");
  const [memArchived, setMemArchived] = useState(false);
  const [selectedMems, setSelectedMems] = useState([]);
  const [newMem, setNewMem] = useState({ category: "genel", content: "", keywords: "" });

  const loadSkills = async (announce = false) => {
    setBusy("skills", true);
    try {
      const d = await api("/api/skills");
      const list = d.skills || [];
      setSkills(list);
      setSelectedSkills((prev) => prev.filter((n) => list.some((s) => s.name === n)));
      setSelectedSkill((prev) => {
        if (!prev) return null;
        return list.find((s) => s.name === prev.name) || null;
      });
      if (announce) toast(`${list.length} beceri tarandı.`);
      return list;
    } catch (e) {
      toast(e.message, "err");
      return [];
    } finally {
      setBusy("skills", false);
    }
  };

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
      const res = await api(`/api/skills/${encodeURIComponent(name)}`, {
        method: "POST",
        body: JSON.stringify({ content: md }),
      });
      if (res?.index_synced === false) {
        toast(`'${name}' oluşturuldu ancak arama indeksi güncellenemedi.`, "err");
      } else {
        toast(`'${name}' becerisi oluşturuldu.`);
      }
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
      const res = await api(`/api/skills/${encodeURIComponent(selectedSkill.name)}`, {
        method: "POST",
        body: JSON.stringify({ content: skillContent }),
      });
      if (res?.index_synced === false) {
        toast(`${selectedSkill.name}/SKILL.md kaydedildi ancak arama indeksi güncellenemedi.`, "err");
      } else {
        toast(`${selectedSkill.name}/SKILL.md kaydedildi.`);
      }
      await loadSkills();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveSkill", false);
    }
  };

  const deleteSkill = async (name) => {
    const ok = await confirmAction({
      title: "Beceriyi Diskten Sil",
      description: `"${name}" becerisi ve dosyaları diskten kalıcı olarak silinecek.`,
      confirmText: "Diskten Sil",
      tone: "danger",
      icon: "skill",
    });
    if (!ok) return;
    try {
      const res = await api(`/api/skills/${encodeURIComponent(name)}`, { method: "DELETE" });
      if (res?.index_synced === false) {
        toast(`'${name}' diskten silindi ancak arama indeksinden düşülemedi.`, "err");
      } else {
        toast(`'${name}' silindi.`);
      }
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

  const memReqSeqRef = useRef(0);

  const loadMemory = async (announce = false) => {
    const seq = ++memReqSeqRef.current;
    setBusy("memory", true);
    try {
      const d = await api(
        `/api/memory?q=${encodeURIComponent(memQ)}&category=${encodeURIComponent(memCat)}&limit=200&status=${memArchived ? "archived" : "active"}`
      );
      if (seq !== memReqSeqRef.current) return;
      setMemData(d);
      const ids = new Set((d.items || d.memories || []).map((x) => x.id));
      setSelectedMems((prev) => prev.filter((id) => ids.has(id)));
      if (announce) toast(`${(d.items || d.memories || []).length} hafıza kaydı yüklendi.`);
    } catch (e) {
      if (seq === memReqSeqRef.current) toast(e.message, "err");
    } finally {
      if (seq === memReqSeqRef.current) setBusy("memory", false);
    }
  };

  const addMemory = async () => {
    if (!newMem.content.trim()) return toast("Hafıza metni boş olamaz.", "err");
    setBusy("addMem", true);
    try {
      await api("/api/memory", { method: "POST", body: JSON.stringify(newMem) });
      setNewMem((prev) => ({ ...prev, content: "", keywords: "" }));
      toast("Hafızaya eklendi.");
      await loadMemory();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("addMem", false);
    }
  };

  const delMemory = async (id) => {
    const ok = await confirmAction({ title: "Hafıza kaydını sil", description: "Kayıt kalıcı olarak silinir. Saklamak istersen arşive kaldırabilirsin.", confirmText: "Sil", tone: "danger" });
    if (!ok) return;
    try {
      await api(`/api/memory/${encodeURIComponent(id)}`, { method: "DELETE" });
      setSelectedMems((prev) => prev.filter((x) => x !== id));
      toast("Hafıza kaydı silindi.");
      await loadMemory();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const archiveMemory = async (id, archived) => {
    try {
      await api(`/api/memory/${encodeURIComponent(id)}/archive`, { method: "POST", body: JSON.stringify({ archived }) });
      setSelectedMems((prev) => prev.filter((x) => x !== id));
      toast(archived ? "Kayıt arşive kaldırıldı." : "Kayıt arşivden geri alındı.");
      await loadMemory();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const bulkDeleteMems = async () => {
    if (!selectedMems.length) return;
    const ok = await confirmAction({
      title: `${selectedMems.length} Hafıza Kaydını Sil`,
      description: "Seçili hafıza kayıtları veritabanından kalıcı olarak silinecek.",
      confirmText: "Kayıtları Sil",
      tone: "danger",
      icon: "memory",
    });
    if (!ok) return;
    setBusy("bulkMem", true);
    try {
      const results = await Promise.allSettled(
        selectedMems.map((id) => api(`/api/memory/${encodeURIComponent(id)}`, { method: "DELETE" }))
      );
      const okCount = results.filter((r) => r.status === "fulfilled").length;
      const failCount = results.length - okCount;
      if (failCount === 0) {
        toast(`${okCount} hafıza kaydı silindi.`);
      } else {
        toast(`${okCount} kayıt silindi, ${failCount} tanesi silinemedi.`, "err");
      }
      setSelectedMems([]);
      await loadMemory();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("bulkMem", false);
    }
  };

  const backupMemory = async () => {
    setBusy("backupMem", true);
    try {
      const r = await api("/api/memory/backup", { method: "POST", body: JSON.stringify({}) });
      toast(r.ok === false ? r.error || "Yedekleme başarısız" : "Hafıza yedeklendi.");
      await loadMemory();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("backupMem", false);
    }
  };

  const pruneMemory = async () => {
    const body = (dry_run) => ({ method: "POST", body: JSON.stringify({ dry_run }) });
    let count = 0;
    try {
      count = (await api("/api/memory/prune", body(true))).would_archive || 0;
    } catch (e) {
      return toast(e.message, "err");
    }
    if (!count) return toast("Arşive kaldırılacak eski kayıt yok.");
    const ok = await confirmAction({
      title: "Eskileri Arşive Kaldır",
      description: `Önemi düşük ve 30 gündür kullanılmayan ${count} kayıt arşive kaldırılacak. Hiçbiri silinmez; Arşiv'den geri alabilirsin.`,
      confirmText: "Arşive Kaldır",
      tone: "warn",
      icon: "prune",
    });
    if (!ok) return;
    setBusy("pruneMem", true);
    try {
      const r = await api("/api/memory/prune", body(false));
      toast(`${r.archived || 0} kayıt arşive kaldırıldı.`);
      await loadMemory();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("pruneMem", false);
    }
  };

  // =================== COMPUTED ===================
  const memList = useMemo(() => memData?.items || memData?.memories || [], [memData]);
  const memCategories = useMemo(() => {
    const set = new Set(["genel", "tercih", "proje", "sistem", "kod"]);
    (memData?.categories || []).forEach((c) => {
      const label = typeof c === "string" ? c : c?.category || c?.name || "";
      if (label) set.add(String(label));
    });
    memList.forEach((m) => {
      if (typeof m?.category === "string" && m.category) set.add(m.category);
    });
    return Array.from(set);
  }, [memData, memList]);
  return {
    skills, selectedSkill, setSelectedSkill, skillContent, setSkillContent,
    selectedSkills, setSelectedSkills, creatingSkill, setCreatingSkill, newSkillForm, setNewSkillForm,
    memData, memList, memCategories, memQ, setMemQ, memCat, setMemCat, memArchived, setMemArchived,
    selectedMems, setSelectedMems, newMem, setNewMem,
    loadSkills, createSkill, saveSkill, deleteSkill, bulkDeleteSkills,
    loadMemory, addMemory, delMemory, archiveMemory, bulkDeleteMems, backupMemory, pruneMemory,
  };
}
