import { api } from '../../../api.js';
import { KIND_LABELS } from '../sidebar/KaggleJobsWidget.jsx';

// İndirme ve listeden kaldırma.
export function useKaggleActions({ setResumingKind, toast, fetchPending, setJobs, setClearing }) {
  const handleResume = async (kind) => {
    setResumingKind(kind);
    try {
      const res = await api("/api/kaggle/resume", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({ kind }),
      });
      if (res?.ok) {
        toast?.(`Kaggle ${KIND_LABELS[kind] || kind} çıktısı indirildi.`);
        await fetchPending(false);
      } else {
        toast?.(res?.error || "İş henüz hazır değil.", "err");
        if (res?.status) {
          setJobs((prev) =>
            prev.map((j) => (j.kind === kind ? { ...j, status: res.status } : j))
          );
        }
      }
    } catch (e) {
      toast?.(`İndirme hatası: ${e.message}`, "err");
    } finally {
      setResumingKind(null);
    }
  };

  const handleDismiss = async (kinds) => {
    const list = Array.isArray(kinds) ? kinds : [kinds];
    if (!list.length) return;
    setClearing(true);
    try {
      const res = await api("/api/kaggle/dismiss", {
        method: "POST",
        body: JSON.stringify({ kinds: list }),
      });
      if (res?.ok) {
        setJobs((prev) => prev.filter((j) => !list.includes(j.kind)));
        toast?.(
          list.length > 1
            ? `${list.length} başarısız Kaggle işi temizlendi.`
            : `${KIND_LABELS[list[0]] || list[0]} listeden kaldırıldı.`
        );
      }
    } catch (e) {
      toast?.(`Temizleme hatası: ${e.message}`, "err");
    } finally {
      setClearing(false);
    }
  };
  return { handleDismiss, handleResume };
}
