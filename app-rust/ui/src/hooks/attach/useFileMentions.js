import { useEffect } from 'react';
import { api } from '../../api.js';
import { usePickWorkspaceFile } from './usePickWorkspaceFile.js';

// Mesaj kutusundaki @ dosya seçimi.
export function useFileMentions({
  atOpen, atQuery, setAtFiles, setAtIdx, setAtOpen, setAtQuery, setInput, setAttachedDocs, toast,
  inputRef,
}) {
  useEffect(() => {
    const t = setTimeout(() => {
      api(`/api/workspace/symbols?q=&limit=1`).catch(() => {});
      api(`/api/workspace/files?q=&limit=1`).catch(() => {});
    }, 250);
    return () => clearTimeout(t);
  }, []);

  useEffect(() => {
    if (!atOpen) return;
    let cancelled = false;
    const t = setTimeout(async () => {
      try {
        const [rFiles, rSyms] = await Promise.all([
          api(
            `/api/workspace/files?q=${encodeURIComponent(atQuery)}&limit=14`
          ).catch(() => ({ files: [] })),
          api(
            `/api/workspace/symbols?q=${encodeURIComponent(atQuery)}&limit=12`
          ).catch(() => ({ symbols: [] })),
        ]);
        if (!cancelled) {
          const files = Array.isArray(rFiles?.files) ? rFiles.files : [];
          const syms = (Array.isArray(rSyms?.symbols) ? rSyms.symbols : []).map((s) => ({
            ...s,
            isSymbol: true,
          }));
          setAtFiles([...syms, ...files]);
          setAtIdx(0);
        }
      } catch {
        if (!cancelled) setAtFiles([]);
      }
    }, 25);
    return () => {
      cancelled = true;
      clearTimeout(t);
    };
  }, [atOpen, atQuery, setAtFiles, setAtIdx]);

  const { pickWorkspaceFile } = usePickWorkspaceFile({ setAtOpen, setAtQuery, setInput, setAttachedDocs, toast, inputRef });
  return { pickWorkspaceFile };
}
