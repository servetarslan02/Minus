import { readStoredJson, writeStored } from "../../utils/app/storage.js";
import { useCallback, useState } from "react";
// Arşivlenen sohbetlerin tarayıcıda saklanan listesi.
export function useArchivedSessions(toast) {
  const [archivedIds, setArchivedIds] = useState(() => {
    const parsed = readStoredJson("minus_archived_sessions_v1", []);
    return Array.isArray(parsed) ? parsed : [];
  });
  const toggleArchiveSession = useCallback((s) => {
    if (!s?.id) return;
    setArchivedIds((prev) => {
      const exists = prev.includes(s.id);
      const next = exists ? prev.filter((x) => x !== s.id) : [s.id, ...prev];
      writeStored("minus_archived_sessions_v1", JSON.stringify(next));
      toast(exists ? "Görüşme arşivden çıkarıldı." : "Görüşme arşivlendi.");
      return next;
    });
  }, [toast]);

  return { archivedIds, toggleArchiveSession };
}
