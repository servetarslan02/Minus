import { useCallback, useEffect, useState } from "react";
import { api } from "../../api.js";
import { setOffered } from "../../utils/app/settingPlaces.js";

/** Sunucuda tutulan iki ayar. Sunucu o ucu tanımıyorsa kartı da arama sonucu da çıkmaz. */
const KINDS = {
  "web-search": { url: "/api/web-search/config", field: "backup_enabled" },
  "self-review": { url: "/api/self-review/config", field: "enabled" },
};

export function useServerSwitches({ open, toast }) {
  const [state, setState] = useState({});
  const [saving, setSaving] = useState("");
  const load = useCallback(async () => {
    const rows = await Promise.all(Object.entries(KINDS).map(async ([id, { url, field }]) => {
      // Ucun yokluğu hata değildir: eski sunucuda bu ayar yoktur.
      const r = await api(url).catch(() => null);
      const known = typeof r?.[field] === "boolean";
      setOffered(id, known);
      return [id, known ? r : null];
    }));
    setState(Object.fromEntries(rows));
  }, []);
  useEffect(() => {
    if (open) load();
  }, [open, load]);
  const change = async (id, on) => {
    const { url, field } = KINDS[id];
    setSaving(id);
    try {
      const r = await api(url, { method: "POST", body: JSON.stringify({ [field]: on }) });
      if (typeof r?.[field] !== "boolean") throw new Error(r?.error || "sunucu yanıtı anlaşılmadı");
      setState((s) => ({ ...s, [id]: { ...s[id], ...r } }));
    } catch (e) {
      toast?.(`Ayar kaydedilemedi: ${e.message}`, "err");
    } finally {
      setSaving("");
    }
  };
  return { state, saving, change };
}
