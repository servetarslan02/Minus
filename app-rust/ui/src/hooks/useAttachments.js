import { useEffect } from "react";
import { api } from "../api.js";

export function useAttachments({
  workDir, setWorkDir, setWsDraft, setWsPopOpen, setRecentDirs,
  sessionId, activeSessionRef, setSessionId, setQueuedItems,
  setAttachUrl, setAttachedDocs,
  atOpen, atQuery, setAtFiles, setAtOpen, setAtIdx, setAtQuery,
  input, setInput, inputRef, toast,
}) {
  const attachImageFile = (file) => {
    if (!file || !file.type?.startsWith("image/")) return;
    const r = new FileReader();
    r.onload = () => setAttachUrl(String(r.result || ""));
    r.onerror = () => toast("Görsel dosyası okunamadı.", "err");
    r.readAsDataURL(file);
  };

  const attachAnyFile = (file) => {
    if (!file) return;
    if (file.type?.startsWith("image/")) {
      attachImageFile(file);
      return;
    }
    const r = new FileReader();
    r.onload = async () => {
      try {
        const res = await api("/api/chat/extract-attachment", {
          method: "POST",
          body: JSON.stringify({
            filename: file.name,
            content_base64: String(r.result || ""),
          }),
        });
        if (res.ok) {
          const docKey = res.filename;
          setAttachedDocs((prev) => [
            ...prev.filter((d) => (d.key || d.filename) !== docKey),
            { key: docKey, filename: res.filename, label: res.filename, text: res.text, chars: res.chars },
          ]);
          toast(`Belge eklendi: ${res.filename} (${res.chars} krk)`);
        } else {
          toast(res.error || "Belge okunamadı", "err");
        }
      } catch (e) {
        toast(`Belge yükleme hatası: ${e.message}`, "err");
      }
    };
    r.onerror = () => toast(`Dosya okunamadı: ${file.name}`, "err");
    r.readAsDataURL(file);
  };

  useEffect(() => {
    if (!atOpen) return;
    let cancelled = false;
    const t = setTimeout(async () => {
      try {
        const r = await api(
          `/api/workspace/files?root=${encodeURIComponent(workDir || "")}&q=${encodeURIComponent(atQuery)}&limit=20`
        );
        if (!cancelled) {
          setAtFiles(Array.isArray(r?.files) ? r.files : []);
          setAtIdx(0);
        }
      } catch {
        if (!cancelled) setAtFiles([]);
      }
    }, 120);
    return () => {
      cancelled = true;
      clearTimeout(t);
    };
  }, [atOpen, atQuery, workDir]);

  const pickWorkspaceFile = async (fileObj) => {
    if (!fileObj?.path) return;
    setAtOpen(false);
    setAtQuery("");
    setInput((prev) => prev.replace(/@[^\s@]*$/, "").trimEnd() + " ");
    try {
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
        toast(`@dosya eklendi: ${fileObj.rel || r.filename} (${r.chars} krk)`);
      } else {
        toast(r?.error || "Dosya okunamadı.", "err");
      }
    } catch (e) {
      toast(`@dosya hatası: ${e.message}`, "err");
    }
    setTimeout(() => inputRef.current?.focus(), 20);
  };

  const enqueuePrompt = async (txt) => {
    const clean = (txt || "").trim();
    const sid = activeSessionRef?.current || sessionId;
    if (!clean || !sid) return;
    try {
      const res = await api(`/api/queue/${encodeURIComponent(sid)}`, {
        method: "POST",
        body: JSON.stringify({ content: clean }),
      });
      setInput("");
      if (res?.id) {
        setQueuedItems((prev) => [...prev, { id: res.id, content: clean }]);
      } else {
        api(`/api/queue/${encodeURIComponent(sid)}`)
          .then((q) => {
            if (!activeSessionRef || activeSessionRef.current === sid) {
              setQueuedItems(Array.isArray(q?.items) ? q.items : []);
            }
          })
          .catch(() => {});
      }
      toast("Mesaj kuyruğa eklendi — bu yanıt bitince otomatik gönderilecek.");
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const cancelQueuedPrompt = async (itemId) => {
    const sid = activeSessionRef?.current || sessionId;
    if (!sid || itemId === undefined) return;
    try {
      await api(`/api/queue/${encodeURIComponent(sid)}/${encodeURIComponent(itemId)}`, {
        method: "DELETE",
      });
      setQueuedItems((prev) => prev.filter((it) => it.id !== itemId));
      toast("Kuyruk mesajı iptal edildi.");
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const selectWorkspaceDir = (dir) => {
    const clean = String(dir || "").trim();
    if (!clean) return;
    setWorkDir(clean);
    setWsDraft("");
    setWsPopOpen(false);
    setRecentDirs((prev) => {
      const next = [clean, ...prev.filter((d) => d !== clean)].slice(0, 6);
      try {
        localStorage.setItem("minus_recent_dirs", JSON.stringify(next));
      } catch {}
      return next;
    });
    toast(`Çalışma klasörü: ${clean}`);
  };

  return { attachImageFile, attachAnyFile, pickWorkspaceFile, enqueuePrompt, cancelQueuedPrompt, selectWorkspaceDir };
}
