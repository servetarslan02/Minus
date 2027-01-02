// Kutudaki YouTube bağlantısının yazısını mesaja ek yapar.
import { api } from "../../../api.js";

export async function addYoutube({ input, focusInput, toast, setAttachedDocs }) {
  const link = String(input || "").match(/https?:\/\/(?:(?:www|m|music)\.)?(?:youtube\.com\/(?:watch\?|shorts\/|live\/|embed\/)|youtu\.be\/)[^\s]+/i);
  focusInput();
  if (!link) {
    toast?.("Önce videonun YouTube bağlantısını mesaj kutusuna yapıştır.", "info");
    return;
  }
  toast?.("Videonun yazısı alınıyor.", "info");
  try {
    const res = await api("/api/youtube/transcript", { method: "POST", body: JSON.stringify({ url: link[0] }) });
    const txt = String(res?.transcript || "").trim();
    if (!res?.ok || !txt) {
      toast?.(res?.error || "Videonun yazısı alınamadı.", "err");
      return;
    }
    const rest = txt.length > 18000 ? `\n[Yazının ilk bölümü eklendi. Tamamı için web_fetch_content: ${link[0]}]` : "";
    const text = `${res.title}\n${txt.slice(0, 18000)}${rest}`;
    setAttachedDocs((prev) => [...prev.slice(-4), { filename: `youtube-${res.video_id}.txt`, chars: text.length, text }]);
    toast?.("Videonun yazısı mesaja eklendi.");
  } catch (e) {
    toast?.(`Videonun yazısı alınamadı: ${e.message}`, "err");
  }
}
