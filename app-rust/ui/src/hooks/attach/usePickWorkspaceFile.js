import { api } from '../../api.js';

// Seçilen dosya ya da simgeyi mesaja ekler.
export function usePickWorkspaceFile({ setAtOpen, setAtQuery, setInput, setAttachedDocs, toast, inputRef }) {
  const pickWorkspaceFile = async (fileObj) => {
    if (!fileObj?.path) return;
    setAtOpen(false);
    setAtQuery("");
    setInput((prev) => prev.replace(/@[^\s@]*$/, "").trimEnd() + " ");
    try {
      if (fileObj.isSymbol) {
        const r = await api(
          `/api/workspace/symbol-body?path=${encodeURIComponent(fileObj.path)}&line=${encodeURIComponent(fileObj.line || 1)}&lines=45`
        );
        if (r?.ok) {
          const symLabel = `${fileObj.kind} ${fileObj.name} (${fileObj.rel}:${fileObj.line})`;
          const docKey = `sym:${fileObj.path}:${fileObj.line}`;
          const symText = `[Sembol Referansı: ${symLabel}]\n${r.text}`;
          setAttachedDocs((prev) => [
            ...prev.filter((d) => (d.key || d.filename) !== docKey),
            {
              key: docKey,
              filename: fileObj.name,
              label: symLabel,
              text: symText,
              chars: symText.length,
              path: r.path,
            },
          ]);
          toast(`Koddan eklendi: ${symLabel}`);
        } else {
          toast(r?.error || "Sembol okunamadı.", "err");
        }
        setTimeout(() => inputRef.current?.focus(), 20);
        return;
      }
      const r = await api(`/api/workspace/file?path=${encodeURIComponent(fileObj.path)}`);
      if (r?.ok) {
        const docKey = r.path || fileObj.rel || r.filename;
        setAttachedDocs((prev) => [
          ...prev.filter((d) => (d.key || d.filename) !== docKey),
          {
            key: docKey,
            filename: r.filename,
            label: fileObj.rel || r.filename,
            text: r.text,
            chars: r.chars,
            path: r.path,
          },
        ]);
        toast(`Dosya eklendi: ${fileObj.rel || r.filename}`);
      } else {
        toast(r?.error || "Dosya okunamadı.", "err");
      }
    } catch (e) {
      toast(`Dosya eklenemedi: ${e.message}`, "err");
    }
    setTimeout(() => inputRef.current?.focus(), 20);
  };
  return { pickWorkspaceFile };
}
