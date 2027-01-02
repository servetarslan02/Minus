import { readStoredJson, writeStored } from "../../utils/app/storage.js";
import { useEffect, useState } from "react";
// Sohbet başına bağlam sayacı; yeniden açılışta da durur.
export function useSessionCtxStore() {
  const [sessionCtxById, setSessionCtxById] = useState(() => {
    try {
      const raw = readStoredJson("minus_session_ctx_v1", {});
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
      const out = {};
      for (const [k, v] of Object.entries(raw)) {
        const n = Number(v);
        if (k && Number.isFinite(n) && n > 0) out[k] = Math.round(n);
      }
      return out;
    } catch {
      return {};
    }
  });
  useEffect(() => {
    try {
      const entries = Object.entries(sessionCtxById || {}).filter(
        ([k, v]) => k && Number.isFinite(Number(v)) && Number(v) > 0
      );
      const capped = Object.fromEntries(entries.slice(-150));
      writeStored("minus_session_ctx_v1", JSON.stringify(capped));
    } catch {}
  }, [sessionCtxById]);

  return [sessionCtxById, setSessionCtxById];
}
