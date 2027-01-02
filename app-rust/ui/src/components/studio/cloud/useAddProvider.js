import { api } from '../../../api.js';
import { isSafeHttpUrl } from '../system/CloudPage.jsx';

// Yeni sağlayıcı ekleme.
export function useAddProvider({ customForm, toast, busyMap, setBusyKey, setProviders, setCustomForm, setCustomOpen }) {
  const addCustom = async () => {
    const id = customForm.id.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "");
    if (!id || !customForm.base_url.trim()) {
      toast?.("Sağlayıcı kısa adı ve bağlantı adresi gerekli", "err");
      return;
    }
    if (!isSafeHttpUrl(customForm.base_url.trim())) {
      toast?.("Geçerli bir http/https bağlantı adresi girin", "err");
      return;
    }
    if (busyMap.custom) return;
    setBusyKey("custom", true);
    try {
      const d = await api("/api/cloud/providers", {
        method: "POST",
        body: JSON.stringify({
          id,
          provider: "custom",
          name: customForm.name.trim() || id,
          base_url: customForm.base_url.trim(),
          model: customForm.model.trim() || "gpt-4o-mini",
          api_key: customForm.api_key.trim(),
          enabled: true,
        }),
      });
      if (d?.ok) {
        setProviders(d.providers || []);
        setCustomForm({ id: "", name: "", base_url: "", model: "", api_key: "" });
        setCustomOpen(false);
        toast?.("Özel bulut sağlayıcısı eklendi", "ok");
      } else {
        toast?.(d?.error || "Özel sağlayıcı eklenemedi", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Özel sağlayıcı eklenirken bağlantı hatası", "err");
    } finally {
      setBusyKey("custom", false);
    }
  };
  return { addCustom };
}
