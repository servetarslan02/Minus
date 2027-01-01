import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { api } from "../api.js";
import { offerKey } from "../utils/strataUpdate.js";

const LATER_KEY = "minus-strata-update-later";
const STALE_MS = 10 * 60 * 1000;
const FIRST_CHECK_MS = 2500;
const POLL_MS = 500;

function readLater() {
  try {
    return localStorage.getItem(LATER_KEY) || "";
  } catch {
    return "";
  }
}

/**
 * Strata güncellemesinin tek durumu; kart ve Ayarlar'daki düğme bunu gösterir.
 * İş sunucuda yürür: sayfa yenilense de süren işe yeniden bağlanılır.
 */
export function useStrataUpdate({ toast, onChanged }) {
  const [info, setInfo] = useState(null);
  const [job, setJob] = useState(null);
  const [later, setLater] = useState(readLater);
  const [opened, setOpened] = useState(false);
  const [checking, setChecking] = useState(false);
  const checkedAt = useRef(0);

  const check = useCallback(async (asked = false) => {
    checkedAt.current = Date.now();
    setChecking(true);
    try {
      const res = await api("/api/strata/updates", { timeoutMs: 75000 });
      if (res?.ok) setInfo(res);
      else if (asked) toast(res?.error || "Güncelleme denetlenemedi.", "err");
    } catch (e) {
      if (asked) toast(e?.message || "Güncelleme denetlenemedi.", "err");
      // Denetim kendiliğinden çalışır; ulaşılamazsa bir sonrakinde yeniden denenir.
    } finally {
      setChecking(false);
    }
  }, [toast]);

  const update = useCallback(async () => {
    try {
      const res = await api("/api/strata/update", { method: "POST", body: JSON.stringify({ action: "update" }) });
      // Reddedilse bile süren bir iş varsa onun gidişatı gösterilir.
      if (res?.ok || res?.progress?.active) setJob(res.progress);
      else setJob({ active: false, ok: false, message: res?.error || "İşlem başlatılamadı." });
    } catch (e) {
      setJob({ active: false, ok: false, message: e?.message || "İşlem başlatılamadı." });
    }
  }, []);

  const cancel = useCallback(() => {
    api("/api/strata/update", { method: "POST", body: JSON.stringify({ action: "cancel" }) }).catch(() => {});
  }, []);

  const dismiss = useCallback(() => {
    setJob(null);
    setOpened(false);
    const key = offerKey(info);
    setLater(key);
    try {
      localStorage.setItem(LATER_KEY, key);
    } catch {}
  }, [info]);

  const firstCheck = useEffectEvent(async () => {
    const running = await api("/api/strata/update/progress").catch(() => null);
    if (running?.active) setJob(running);
    await check();
  });
  useEffect(() => {
    const timer = setTimeout(() => firstCheck(), FIRST_CHECK_MS);
    return () => clearTimeout(timer);
  }, []);

  const finished = useEffectEvent((last) => {
    onChanged?.();
    check();
    if (!last.ok) return;
    setJob(null);
    setOpened(false);
    const model = last.model_restarted === true ? " Model yeniden açıldı." : last.model_restarted === false ? " Model yeniden açılamadı; Ayarlar'dan başlat." : "";
    toast(`${last.message}${model}`, last.model_restarted === false ? "err" : undefined);
  });
  const active = Boolean(job?.active);
  useEffect(() => {
    if (!active) return;
    let stopped = false;
    let timer;
    const poll = async () => {
      // Anlık bağlantı hatası işi bitmiş göstermesin; sıradaki yoklama sürer.
      const next = await api("/api/strata/update/progress").catch(() => null);
      if (stopped) return;
      if (next) setJob(next);
      if (next && !next.active) finished(next);
      else timer = setTimeout(poll, POLL_MS);
    };
    timer = setTimeout(poll, POLL_MS);
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [active]);

  const hasUpdate = Boolean(info?.has_update);
  return {
    info,
    job,
    active,
    checking,
    check,
    hasUpdate,
    /** Kart sohbette kendiliğinden, Ayarlar'da yalnızca düğmeye basılınca görünür. */
    opened: opened && (hasUpdate || Boolean(job)),
    wanted: Boolean(job) || (hasUpdate && offerKey(info) !== later),
    open: useCallback(() => setOpened(true), []),
    checkIfStale: useCallback(() => {
      if (Date.now() - checkedAt.current > STALE_MS) check();
    }, [check]),
    update,
    cancel,
    dismiss,
  };
}
