import { api } from '../../api.js';
import { RICH_DROP_EXTS, MAX_MEDIA_BYTES, MAX_DOC_BYTES } from '../chat/useAttachments.js';

// Belge ve dosya ekleme.
export function useFileAttach({ attachImageFile, toast, setAttachedDocs }) {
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
            toast(`Dosya eklendi: ${res.filename}`);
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
          toast(`Belge eklendi: ${res.filename} (${res.chars} karakter)`);
        } else {
          toast(res.error || "Belge okunamadı", "err");
        }
      } catch (e) {
        toast(`Dosya eklenemedi: ${e.message}`, "err");
      }
    };
    r.onerror = () => toast(`Dosya okunamadı: ${file.name}`, "err");
    r.readAsDataURL(file);
  };
  return { attachAnyFile };
}
