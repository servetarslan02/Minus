import { api } from '../../../api.js';
import { confirmAction } from '../../../utils/app/confirmDialog.js';

// Sağlayıcıyı etkinleştirme ve silme.
export function useProviderSwitching({ busyMap, setBusyKey, setProviders, setActiveId, onActivated, toast }) {
  const activateProvider = async (id) => {
    const key = `act:${id}`;
    if (busyMap[key]) return;
    setBusyKey(key, true);
    try {
      const d = await api("/api/cloud/providers/activate", {
        method: "POST",
        body: JSON.stringify({ id }),
      });
      if (d?.ok) {
        setProviders(d.providers || []);
        setActiveId(d.active_id || "local");
        onActivated?.();
        toast?.(
          id === "local" ? "Yerel modele dönüldü." : `${d.providers?.find((x) => x.id === id)?.name || id} kullanılıyor.`,
          "ok"
        );
      } else {
        toast?.(d?.error || "Aktifleştirilemedi", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Aktifleştirme sırasında hata oluştu", "err");
    } finally {
      setBusyKey(key, false);
    }
  };

  const deleteProvider = async (id) => {
    const key = `del:${id}`;
    if (busyMap[key]) return;
    const ok = await confirmAction({
      title: "Sağlayıcıyı sil",
      description: `"${id}" bulut sağlayıcısı yapılandırmadan kaldırılacak.`,
      confirmText: "Sil",
      tone: "danger",
    });
    if (!ok) return;
    setBusyKey(key, true);
    try {
      const d = await api(`/api/cloud/providers/${encodeURIComponent(id)}`, {
        method: "DELETE",
      });
      if (d?.ok) {
        setProviders(d.providers || []);
        setActiveId(d.active_id || "local");
        onActivated?.();
        toast?.(`${id} silindi`, "ok");
      } else {
        toast?.(d?.error || "Silinemedi", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Silme sırasında bağlantı hatası", "err");
    } finally {
      setBusyKey(key, false);
    }
  };
  return { activateProvider, deleteProvider };
}
