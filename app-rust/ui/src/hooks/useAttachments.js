import { useEffect } from "react";
import { api } from "../api.js";

const MAX_IMAGE_BYTES = 20 * 1024 * 1024;
// Sunucunun olduğu gibi aldığı görseller; ötekiler JPEG'e çevrilip küçültülür.
const DIRECT_IMAGE_TYPES = new Set(["image/png", "image/jpeg", "image/webp", "image/gif"]);
const MAX_DIRECT_IMAGE_BYTES = 8 * 1024 * 1024;
const MAX_IMAGE_SIDE = 3072;

async function toSendableImage(file) {
  if (DIRECT_IMAGE_TYPES.has(file.type) && file.size <= MAX_DIRECT_IMAGE_BYTES) return file;
  const bitmap = await createImageBitmap(file);
  const scale = Math.min(1, MAX_IMAGE_SIDE / Math.max(bitmap.width, bitmap.height));
  const canvas = new OffscreenCanvas(Math.max(1, Math.round(bitmap.width * scale)), Math.max(1, Math.round(bitmap.height * scale)));
  const ctx = canvas.getContext("2d");
  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  bitmap.close?.();
  return canvas.convertToBlob({ type: "image/jpeg", quality: 0.9 });
}
const MAX_DOC_BYTES = 24 * 1024 * 1024;
const MAX_MEDIA_BYTES = 100 * 1024 * 1024;

const RICH_DROP_EXTS = new Set([
  "glb", "gltf", "fbx", "obj", "stl", "ply", "3mf",
  "mp4", "webm", "m4v", "mov", "mkv", "wav", "mp3", "ogg", "m4a", "flac", "opus",
  "pdf", "csv", "tsv", "json",
]);

export function useAttachments({
  sessionId, activeSessionRef, setSessionId, setSessionCtxById, loadSessions, setQueuedItems,
  attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
  atOpen, atQuery, setAtFiles, setAtOpen, setAtIdx, setAtQuery,
  setInput, inputRef, compactingRef, modelLoadingRef, onEnqueuedDuringBusy, toast,
}) {
  const attachImageFile = async (file) => {
    if (!file || !file.type?.startsWith("image/")) return;
    if (file.type === "image/svg+xml" || /\.svg$/i.test(file.name || "")) {
      toast("SVG görselleri güvenlik nedeniyle doğrudan eklenemez.", "err");
      return;
    }
    if (typeof file.size === "number" && file.size > MAX_IMAGE_BYTES) {
      toast("Görsel boyutu 20 MB sınırını aşıyor.", "err");
      return;
    }
    let image;
    try {
      image = await toSendableImage(file);
    } catch {
      toast("Bu görsel biçimi açılamadı; PNG, JPEG, WebP ya da GIF olarak ekle.", "err");
      return;
    }
    const r = new FileReader();
    r.onload = () => setAttachUrl(String(r.result || ""));
    r.onerror = () => toast("Görsel dosyası okunamadı.", "err");
    r.readAsDataURL(image);
  };

  const attachAnyFile = (file) => {
    if (!file) return;
    if (file.type?.startsWith("image/")) {
      attachImageFile(file);
      return;
    }
    const ext = (file.name || "").split(".").pop()?.toLowerCase() || "";
    const isRichMedia = RICH_DROP_EXTS.has(ext);
    const maxBytes = isRichMedia ? MAX_MEDIA_BYTES : MAX_DOC_BYTES;
    if (typeof file.size === "number" && file.size > maxBytes) {
      toast(
        isRichMedia
          ? "Medya dosyası 100 MB sınırını aşıyor."
          : "Belge boyutu 24 MB sınırını aşıyor.",
        "err"
      );
      return;
    }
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
            api("/api/browser/native/action", {
              method: "POST",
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

  // Açılışta sembol ve dosya önbelleğini arka planda ısıt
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

  const returnToComposer = (text, docs) => {
    setInput(text);
    if (docs.length > 0) setAttachedDocs(docs);
  };

  /** Kuyruk yalnız metin taşır; görsel sessizce düşmesin ya da başka mesaja yapışmasın. */
  const refuseImage = (giveBack, own) => {
    giveBack();
    if (own) setAttachUrl(own.image);
    toast("Görselli mesaj kuyruğa alınamıyor; yanıt bitince gönder.", "err");
  };

  // `own` verilirse mesaj kutudan gelmemiştir (düzenleme, yeniden üretme); kutudaki yazı ve ekler yerinde kalır.
  const enqueuePrompt = async (txt, own = null) => {
    const rawClean = (txt || "").trim();
    const docsSnap = own ? own.docs || [] : Array.isArray(attachedDocs) ? attachedDocs : [];
    const giveBack = () => returnToComposer(rawClean, docsSnap);
    if (own ? own.image : attachUrl) return refuseImage(giveBack, own);
    if (!rawClean && docsSnap.length === 0) return;
    let clean = rawClean;
    if (docsSnap.length > 0) {
      const prefix = docsSnap
        .map((d) => `[Ekli Belge: ${d.filename}]\n${d.text}`)
        .join("\n\n");
      clean = `${prefix}\n\n${rawClean || "Bu dosyaları incele ve özetle."}`;
    }
    // Çift tıklama / hızlı Enter tekrarında çift kuyruk kaydını önlemek için girdiyi anında temizle
    if (!own) {
      setInput("");
      if (docsSnap.length > 0) setAttachedDocs([]);
      if (inputRef?.current) {
        inputRef.current.style.height = "auto";
      }
    }
    let sid = activeSessionRef?.current || sessionId;
    const initialSid = sid;
    if (!sid) {
      try {
        const s = await api("/api/sessions", {
          method: "POST",
        });
        if (activeSessionRef && activeSessionRef.current !== initialSid) {
          return;
        }
        sid = s.id;
        if (activeSessionRef) activeSessionRef.current = sid;
        setSessionId?.(sid);
        try {
          localStorage.setItem("minus-last-session", sid);
        } catch {}
        setSessionCtxById?.((prev) => ({ ...prev, [sid]: 0 }));
        loadSessions?.();
      } catch (e) {
        giveBack();
        toast(`Oturum açılamadı: ${e.message}`, "err");
        return;
      }
    }
    try {
      const res = await api(`/api/queue/${encodeURIComponent(sid)}`, {
        method: "POST",
        body: JSON.stringify({ content: clean }),
      });
      if (activeSessionRef && activeSessionRef.current !== sid) {
        return;
      }
      if (res?.ok === false) {
        giveBack();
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
      giveBack();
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

  return { attachImageFile, attachAnyFile, pickWorkspaceFile, enqueuePrompt, cancelQueuedPrompt };
}
