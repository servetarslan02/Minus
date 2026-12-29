import { useEffect } from "react";
import { api, getAuthHeaders } from "../api.js";

const RICH_DROP_EXTS = new Set([
  "glb", "gltf", "fbx", "obj", "stl",
  "mp4", "webm", "wav", "mp3", "ogg",
  "pdf", "csv", "json",
]);

export function useAttachments({
  workDir, setWorkDir, setWsDraft, setWsPopOpen, setRecentDirs,
  sessionId, activeSessionRef, setSessionId, setSessionCtxById, loadSessions, setQueuedItems,
  setAttachUrl, attachedDocs, setAttachedDocs,
  atOpen, atQuery, setAtFiles, setAtOpen, setAtIdx, setAtQuery,
  input, setInput, inputRef, compactingRef, modelLoadingRef, onEnqueuedDuringBusy, toast,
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
    const ext = (file.name || "").split(".").pop()?.toLowerCase() || "";
    const isRichMedia = RICH_DROP_EXTS.has(ext);
    const r = new FileReader();
    r.onload = async () => {
      try {
        if (isRichMedia) {
          const res = await api("/api/upload-drop", {
            method: "POST",
            body: JSON.stringify({
              filename: file.name,
              content_base64: String(r.result || ""),
            }),
          });
          if (res.ok && res.path) {
            const docKey = res.path;
            const infoText = `[Kullanıcı yerel dosya bıraktı — tam yol: ${res.path} (${res.size} bayt, .${res.ext}). Bu dosyayı doğrudan inceleyebilir, araçlarınla işleyebilir veya sohbette ![${res.filename}](${res.path}) şeklinde gösterebilirsin.]`;
            setAttachedDocs((prev) => [
              ...prev.filter((d) => (d.key || d.filename) !== docKey),
              {
                key: docKey,
                filename: res.filename,
                label: res.filename,
                path: res.path,
                text: infoText,
                chars: infoText.length,
                mediaPreview: true,
              },
            ]);
            const viewerUrl = `${window.location.origin}/?media_viewer=${encodeURIComponent(res.path)}`;
            window.dispatchEvent(new CustomEvent("minus:open-browser", { detail: { url: viewerUrl } }));
            fetch("/api/browser/native/action", {
              method: "POST",
              headers: { "Content-Type": "application/json", ...getAuthHeaders() },
              body: JSON.stringify({ action: "navigate", url: viewerUrl }),
            }).catch(() => {});
            toast(`Dosya önizlendi ve ajana eklendi: ${res.filename}`);
          } else {
            toast(res.error || "Dosya yüklenemedi", "err");
          }
          return;
        }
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
        toast(`Dosya yükleme hatası: ${e.message}`, "err");
      }
    };
    r.onerror = () => toast(`Dosya okunamadı: ${file.name}`, "err");
    r.readAsDataURL(file);
  };

  // Çalışma klasörü değiştiğinde sembol ve dosya önbelleğini arka planda ısıt
  useEffect(() => {
    const t = setTimeout(() => {
      const rootEnc = encodeURIComponent(workDir || "");
      api(`/api/workspace/symbols?root=${rootEnc}&q=&limit=1`).catch(() => {});
      api(`/api/workspace/files?root=${rootEnc}&q=&limit=1`).catch(() => {});
    }, 250);
    return () => clearTimeout(t);
  }, [workDir]);

  useEffect(() => {
    if (!atOpen) return;
    let cancelled = false;
    const t = setTimeout(async () => {
      try {
        const [rFiles, rSyms] = await Promise.all([
          api(
            `/api/workspace/files?root=${encodeURIComponent(workDir || "")}&q=${encodeURIComponent(atQuery)}&limit=14`
          ).catch(() => ({ files: [] })),
          api(
            `/api/workspace/symbols?root=${encodeURIComponent(workDir || "")}&q=${encodeURIComponent(atQuery)}&limit=12`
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
  }, [atOpen, atQuery, workDir]);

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
          toast(`@sembol eklendi: ${symLabel} (${symText.length} krk)`);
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
    const rawClean = (txt || "").trim();
    const docsSnap = Array.isArray(attachedDocs) ? attachedDocs : [];
    if (!rawClean && docsSnap.length === 0) return;
    let clean = rawClean;
    if (docsSnap.length > 0) {
      const prefix = docsSnap
        .map((d) => `[Ekli Belge: ${d.filename}]\n${d.text}`)
        .join("\n\n");
      clean = `${prefix}\n\n${rawClean || "Bu dosyaları incele ve özetle."}`;
    }
    // Çift tıklama / hızlı Enter tekrarında çift kuyruk kaydını önlemek için girdiyi anında temizle
    setInput("");
    if (docsSnap.length > 0) setAttachedDocs([]);
    if (inputRef?.current) {
      inputRef.current.style.height = "auto";
    }
    let sid = activeSessionRef?.current || sessionId;
    if (!sid) {
      try {
        const s = await api("/api/sessions", {
          method: "POST",
          body: JSON.stringify({ working_dir: workDir }),
        });
        sid = s.id;
        if (activeSessionRef) activeSessionRef.current = sid;
        setSessionId?.(sid);
        try {
          localStorage.setItem("minus-last-session", sid);
        } catch {}
        setSessionCtxById?.((prev) => ({ ...prev, [sid]: 0 }));
        loadSessions?.();
      } catch (e) {
        setInput(rawClean);
        if (docsSnap.length > 0) setAttachedDocs(docsSnap);
        toast(`Oturum açılamadı: ${e.message}`, "err");
        return;
      }
    }
    try {
      const res = await api(`/api/queue/${encodeURIComponent(sid)}`, {
        method: "POST",
        body: JSON.stringify({ content: clean }),
      });
      if (res?.ok === false) {
        setInput(rawClean);
        if (docsSnap.length > 0) setAttachedDocs(docsSnap);
        toast(res.error || "Mesaj kuyruğa eklenemedi.", "err");
        return;
      }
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
      if (compactingRef?.current) {
        onEnqueuedDuringBusy?.();
        toast("Sıkıştırma devam ediyor — mesajın kuyruğa alındı, bitince otomatik gönderilecek.");
      } else if (modelLoadingRef?.current) {
        onEnqueuedDuringBusy?.();
        toast("Model yükleniyor — mesajın kuyruğa alındı, hazır olunca otomatik gönderilecek.");
      } else {
        toast("Mesaj kuyruğa eklendi — buradan yönlendirebilir veya yanıt bitince otomatik gönderebilirsin.");
      }
    } catch (e) {
      setInput(rawClean);
      if (docsSnap.length > 0) setAttachedDocs(docsSnap);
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
