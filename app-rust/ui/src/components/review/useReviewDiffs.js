import { useState, useEffect, useCallback } from 'react';
import { api } from '../../api.js';
import { countRows, lineDiff } from '../../utils/files/fileChanges.js';

// Açık dosyalar, farkların yüklenmesi ve toplamlar.
export function useReviewDiffs({ initialExpandedPath, files, listRef, wantedRef, setCache, shown, cache, revertedKeys }) {
  const [open, setOpen] = useState(() => {
    const first = initialExpandedPath ? [initialExpandedPath] : files.length <= 3 ? files.map((f) => f.path) : [];
    return Object.fromEntries(first.map((p) => [p, true]));
  });
  useEffect(() => {
    if (!initialExpandedPath) return;
    setOpen((o) => ({ ...o, [initialExpandedPath]: true }));
    const row = [...(listRef.current?.children || [])].find((el) => el.dataset.path === initialExpandedPath);
    row?.scrollIntoView?.({ block: "start" });
  }, [initialExpandedPath]);

  // Aynı dosya yeniden değişince (`seq`) fark da yeniden alınır; yenisi gelene kadar eskisi ekranda kalır.
  const load = useCallback(async (file) => {
    const version = `${file.key}:${file.seq}`;
    if (wantedRef.current.has(version)) return;
    wantedRef.current.add(version);
    setCache((c) => ({ ...c, [file.key]: { ...c[file.key], loading: true } }));
    let next;
    try {
      const since = file.since != null ? `&since=${file.since}` : "";
      const data = await api(`/api/file-history/diff?path=${encodeURIComponent(file.path)}${since}`);
      next = data?.ok ? { data, counts: data.has_snapshot ? countRows(lineDiff(data.before || "", data.after || "")) : null } : { error: data?.error || "Dosya farkı alınamadı." };
    } catch (e) {
      // Sürüm istenmiş sayılır kalır: silinirse etki her çizimde yeniden sorar. Dosya kapatılıp açılınca yeniden denenir.
      next = { error: `Dosya farkı alınamadı: ${e.message || "bağlantı hatası"}` };
    }
    setCache((c) => ({ ...c, [file.key]: next }));
  }, []);
  useEffect(() => {
    for (const f of shown) if (open[f.path]) load(f);
  });

  const toggle = (f) => {
    if (!open[f.path] && cache[f.key]?.error) wantedRef.current.delete(`${f.key}:${f.seq}`);
    setOpen((o) => ({ ...o, [f.path]: !o[f.path] }));
  };
  const counts = (f) => cache[f.key]?.counts || f;
  const total = shown.reduce((n, f) => ({ added: n.added + counts(f).added, removed: n.removed + counts(f).removed }), { added: 0, removed: 0 });
  const allOpen = shown.length > 0 && shown.every((f) => open[f.path]);
  const undoable = shown.filter((f) => f.undoable && !revertedKeys.has(f.key));
  return { allOpen, setOpen, undoable, total, open, toggle, counts };
}
