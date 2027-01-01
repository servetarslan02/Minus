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
 * Strata güncellemesinin tek durumu; sohbetteki kart, üst çubuk ve Ayarlar'daki motor penceresi bunu gösterir.
 * İş sunucuda yürür: sayfa yenilense de süren işe yeniden bağlanılır.
 */
export function useStrataUpdate({ toast, onChanged, streaming = false }) {
  const [info, setInfo] = useState(null);
  const [job, setJob] = useState(null);
  const [later, setLater] = useState(readLater);
  const [hidden, setHidden] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const [checking, setChecking] = useState(false);
  const checkedAt = useRef(0);
  const active = Boolean(job?.active);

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

  const start = useCallback(async () => {
    setHidden(false);
    try {
      const res = await api("/api/strata/update", { method: "POST", body: JSON.stringify({ action: "update" }) });
      // Reddedilse bile süren bir iş varsa onun gidişatı gösterilir.
      if (res?.ok || res?.progress?.active) setJob(res.progress);
      else setJob({ active: false, ok: false, refused: true, message: res?.error || "Güncelleme başlatılamadı." });
    } catch (e) {
      setJob({ active: false, ok: false, refused: true, message: e?.message || "Güncelleme başlatılamadı." });
    }
  }, []);

  // Süren yanıt yarıda kesilmez: güncelleme yanıt bitince kendiliğinden başlar.
  const update = useCallback(() => {
    if (!streaming) return start();
    setJob(null);
    setHidden(false);
    setWaiting(true);
  }, [streaming, start]);
  useEffect(() => {
    if (!waiting || streaming) return;
    setWaiting(false);
    start();
  }, [waiting, streaming, start]);

  const cancel = useCallback(() => {
    setWaiting(false);
    if (!active) return;
    api("/api/strata/update", { method: "POST", body: JSON.stringify({ action: "cancel" }) }).catch(() => {});
  }, [active]);

  const dismiss = useCallback(() => {
    setHidden(true);
    if (active) return;
    setWaiting(false);
    // Biten iş kapatınca silinir; süren, duran ya da başarısız olan motor penceresinde durur.
    setJob((j) => (j && !j.active && (j.ok || j.refused) ? null : j));
    const key = offerKey(info);
    setLater(key);
    try {
      localStorage.setItem(LATER_KEY, key);
    } catch {}
  }, [info, active]);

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
    // Kart gizliyken sonuç bildirimle söylenir; açıkken kartta yazar.
    if (!hidden) return;
    if (!last.ok) {
      toast(last.message, last.cancelled ? "info" : "err");
      return;
    }
    if (last.model_restarted !== false) setJob(null);
    const model = last.model_restarted === true ? " Model yeniden açıldı." : last.model_restarted === false ? " Model yeniden açılamadı; Ayarlar'dan başlat." : "";
    toast(`${last.message}${model}`, last.model_restarted === false ? "err" : undefined);
  });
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
    waiting,
    /** Sohbetteki kart: gizlenen iş ve "Sonra" denen sürüm kendiliğinden geri gelmez. */
    wanted: waiting || (Boolean(job) ? !hidden : hasUpdate && offerKey(info) !== later),
    checkIfStale: useCallback(() => {
      if (Date.now() - checkedAt.current > STALE_MS) check();
    }, [check]),
    update,
    show: useCallback(() => setHidden(false), []),
    cancel,
    dismiss,
  };
}
