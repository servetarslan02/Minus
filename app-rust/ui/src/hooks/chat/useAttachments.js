import { api } from "../../api.js";
import { usePromptQueue } from '../attach/usePromptQueue.js';
import { useFileMentions } from '../attach/useFileMentions.js';
import { useFileAttach } from '../attach/useFileAttach.js';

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
export const MAX_DOC_BYTES = 24 * 1024 * 1024;
export const MAX_MEDIA_BYTES = 100 * 1024 * 1024;

export const RICH_DROP_EXTS = new Set([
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

  const { attachAnyFile } = useFileAttach({ attachImageFile, toast, setAttachedDocs });

  // Açılışta sembol ve dosya önbelleğini arka planda ısıt
  const { pickWorkspaceFile } = useFileMentions({
    atOpen, atQuery, setAtFiles, setAtIdx, setAtOpen, setAtQuery, setInput, setAttachedDocs, toast,
    inputRef,
  });

  const { enqueuePrompt } = usePromptQueue({
    setInput, setAttachedDocs, setAttachUrl, toast, attachedDocs, attachUrl, activeSessionRef, sessionId,
    setSessionId, setSessionCtxById, loadSessions, setQueuedItems, compactingRef, onEnqueuedDuringBusy,
    modelLoadingRef,
  });

  const cancelQueuedPrompt = async (itemId) => {
    const sid = activeSessionRef?.current || sessionId;
    if (!sid || itemId === undefined) return;
    try {
      await api(`/api/queue/${encodeURIComponent(sid)}/${encodeURIComponent(itemId)}`, {
        method: "DELETE",
      });
      setQueuedItems((prev) => prev.filter((it) => it.id !== itemId));
      toast("Mesaj sıradan çıkarıldı.");
    } catch (e) {
      toast(e.message, "err");
    }
  };

  return { attachImageFile, attachAnyFile, pickWorkspaceFile, enqueuePrompt, cancelQueuedPrompt };
}
