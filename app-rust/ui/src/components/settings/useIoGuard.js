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

export function speedText(bytesPerSecond) {
  const kb = Math.max(0, Number(bytesPerSecond) || 0) / 1024;
  if (kb < 1) return "0";
  if (kb < 1024) return `${Math.round(kb)} KB/sn`;
  const mb = kb / 1024;
  return mb < 1024 ? `${mb >= 100 ? mb.toFixed(0) : mb.toFixed(1)} MB/sn` : `${(mb / 1024).toFixed(2)} GB/sn`;
}
