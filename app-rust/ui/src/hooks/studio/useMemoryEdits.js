import { api } from '../../api.js';

// Tek anı ekleme, silme ve arşivleme.
export function useMemoryEdits({ newMem, toast, setBusy, setNewMem, loadMemory, confirmAction, setSelectedMems }) {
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
  return { addMemory, delMemory, archiveMemory };
}
