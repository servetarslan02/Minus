import { api } from "../../api.js";

/** Windows'un dosya ya da klasör penceresini açar; vazgeçilirse boş döner. */
export async function pickPath(mode, title, from, toast) {
  try {
    const r = await api("/api/dialog/pick", { method: "POST", timeoutMs: 0, body: JSON.stringify({ mode, title, initial_dir: from || "" }) });
    if (!r?.ok) toast?.(r?.error || "Seçim penceresi açılamadı.", "err");
    return r?.ok && !r.cancelled ? r.path || "" : "";
  } catch (e) {
    toast?.(e?.message || "Seçim penceresi açılamadı.", "err");
    return "";
  }
}
