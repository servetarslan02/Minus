import { useCallback, useEffect, useState } from "react";
import { api } from "../../api.js";

/** SSD koruması motoru yeniden başlatmadan uygulanır; ölçüm sayfa açıkken saniyede bir tazelenir. */
export function useIoGuard(toast) {
  const [guard, setGuard] = useState(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let on = true;
    const read = async () => {
      if (document.hidden) return;
      const r = await api("/api/strata/io-guard").catch(() => null);
      if (on && r?.ok) setGuard(r);
    };
    read();
    const t = setInterval(read, 1000);
    return () => {
      on = false;
      clearInterval(t);
    };
  }, []);
  const change = useCallback(async (patch) => {
    setBusy(true);
    try {
      const r = await api("/api/strata/io-guard", { method: "POST", body: JSON.stringify(patch) });
      if (r?.ok) setGuard(r);
      else toast?.(r?.error || "SSD koruması değiştirilemedi.", "err");
    } catch (e) {
      toast?.(e?.message || "SSD koruması değiştirilemedi.", "err");
    } finally {
      setBusy(false);
    }
  }, [toast]);
  return { guard, change, busy };
}
