import { useCallback, useEffect, useRef, useState } from "react";
import { api, apiOk } from "../../api.js";
import { confirmAction } from "../../utils/app/confirmDialog.js";

/** Karakterler ve şablonlar gibi küçük listeler: oku, kaydet, sil. `tick` değişince yeniden okunur. */
export function useStoredList({ url, field, tick, toast, failed }) {
  const [list, setList] = useState(null);
  const [busy, setBusy] = useState("");
  const mounted = useRef(true);
  const load = useCallback(async () => {
    try {
      const r = await apiOk(url);
      if (mounted.current) setList(r[field] || []);
    } catch (e) {
      if (!mounted.current) return;
      setList((old) => old || []);
      toast?.(`${failed}: ${e.message}`, "err");
    }
  }, [url, field, toast, failed]);
  useEffect(() => {
    mounted.current = true;
    load();
    return () => {
      mounted.current = false;
    };
  }, [load, tick]);

  const run = async (key, work, done) => {
    if (busy) return false;
    setBusy(key);
    try {
      await work();
      toast?.(done);
      await load();
      return true;
    } catch (e) {
      toast?.(e.message, "err");
      return false;
    } finally {
      if (mounted.current) setBusy("");
    }
  };
  const save = (item, done, replacedId) =>
    run("save", async () => {
      const r = await api(url, { method: "POST", body: JSON.stringify(item) });
      if (!r?.ok) throw new Error(r?.error || "Kaydedilemedi.");
      // Adı değişen öğe yeni kayıt olur; eskisi geride kalmasın.
      if (replacedId && r.id !== undefined && r.id !== replacedId) await apiOk(`${url}/${encodeURIComponent(replacedId)}`, { method: "DELETE" });
    }, done);
  const remove = async (id, ask, done) => {
    if (!(await confirmAction({ confirmText: "Sil", tone: "danger", ...ask }))) return false;
    return run(`del-${id}`, () => apiOk(`${url}/${encodeURIComponent(id)}`, { method: "DELETE" }), done);
  };
  return { list, busy, save, remove, load };
}
