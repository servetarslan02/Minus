import { api } from '../../../api.js';
import { isSafeHttpUrl } from '../system/CloudPage.jsx';

// Sağlayıcı ayarlarını kaydetme ve sınama.
export function useProviderSaving({ edits, setEdits, busyMap, toast, setBusyKey, setProviders, setActiveId, setTestResult }) {
  const getField = (p, key, fallback = "") =>
    edits[p.id]?.[key] !== undefined ? edits[p.id][key] : fallback;

  const setField = (id, key, val) => {
    setEdits((prev) => ({ ...prev, [id]: { ...prev[id], [key]: val } }));
  };

  const saveProvider = async (p) => {
    const key = `save:${p.id}`;
    if (busyMap[key]) return;
    const baseUrl = getField(p, "base_url", p.base_url || "");
    if (baseUrl && !isSafeHttpUrl(baseUrl)) {
      toast?.("Geçerli bir http/https bağlantı adresi girin", "err");
      return;
    }
    setBusyKey(key, true);
    try {
      const body = {
        id: p.id,
        provider: p.provider,
        name: p.name,
        model: getField(p, "model", p.model || ""),
        account_id: getField(p, "account_id", ""),
        api_key: getField(p, "api_key", ""),
        enabled: true,
      };
      // Boş bırakılan sınır 0 olarak gider: o zaman sağlayıcı belirler.
      if (edits[p.id]?.max_tokens !== undefined) body.max_tokens = Math.max(0, Math.round(Number(edits[p.id].max_tokens) || 0));
      if (p.provider !== "cloudflare" || edits[p.id]?.base_url !== undefined) {
        body.base_url = baseUrl;
      }
      const d = await api("/api/cloud/providers", {
        method: "POST",
        body: JSON.stringify(body),
      });
      if (d?.ok) {
        setProviders(d.providers || []);
        setActiveId(d.active_id || "local");
        setEdits((prev) => ({ ...prev, [p.id]: {} }));
        toast?.(`${p.name} kaydedildi`, "ok");
      } else {
        toast?.(d?.error || "Kaydedilemedi", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Kaydetme sırasında bağlantı hatası", "err");
    } finally {
      setBusyKey(key, false);
    }
  };

  const testProvider = async (p) => {
    const key = `test:${p.id}`;
    if (busyMap[key]) return;
    setBusyKey(key, true);
    try {
      const d = await api("/api/cloud/providers/test", {
        method: "POST",
        body: JSON.stringify({ id: p.id }),
      });
      setTestResult((prev) => ({ ...prev, [p.id]: d }));
      if (d?.ok) toast?.(`${p.name} çalışıyor, ${d.latency_ms} ms`, "ok");
      else toast?.(d?.error || "Bağlantı testi başarısız", "err");
    } catch (e) {
      toast?.(e?.message || "Bağlantı testi sırasında hata oluştu", "err");
    } finally {
      setBusyKey(key, false);
    }
  };
  return { getField, setField, testProvider, saveProvider };
}
