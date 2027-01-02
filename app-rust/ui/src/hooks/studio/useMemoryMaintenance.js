import { api } from '../../api.js';

// Anıların toplu silinmesi, yedeği ve budanması.
export function useMemoryMaintenance({ selectedMems, confirmAction, setBusy, toast, setSelectedMems, loadMemory }) {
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
  return { bulkDeleteMems, backupMemory, pruneMemory };
}
