import { api } from '../../api.js';

// Değişikliği geri alma.
export function useReviewRevert({ busy, askConfirm, setBusy, onMarkReverted, toast }) {
  const revert = async (list) => {
    if (busy || !list.length) return;
    if (list.length > 1 && askConfirm) {
      const yes = await askConfirm({ title: "Dosyaları geri al", description: `${list.length} dosya, Minus değiştirmeden önceki hâline döner.`, confirmText: `${list.length} dosyayı geri al`, cancelText: "Vazgeç", tone: "danger" });
      if (yes !== true) return;
    }
    setBusy(true);
    try {
      const since = Object.fromEntries(list.filter((f) => f.since != null).map((f) => [f.path, f.since]));
      const res = await api("/api/undo/revert-files", { method: "POST", body: JSON.stringify({ paths: list.map((f) => f.path), since }) });
      const done = res?.reverted || [];
      if (done.length) onMarkReverted?.(done);
      if (res?.ok && done.length === list.length) toast?.(done.length > 1 ? `${done.length} dosya geri alındı.` : "Dosya geri alındı.");
      else {
        const errors = (res?.errors || []).join("\n") || res?.error || "Geri alınacak kayıt bulunamadı.";
        toast?.(done.length ? `${done.length} dosya geri alındı, ${list.length - done.length} dosya alınamadı:\n${errors}` : errors, "err");
      }
    } catch (e) {
      toast?.(`Geri alınamadı: ${e.message}`, "err");
    } finally {
      setBusy(false);
    }
  };
  return { revert };
}
