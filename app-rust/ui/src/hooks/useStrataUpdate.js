import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { api } from "../api.js";
import { endKey, offerKey, updateView } from "../utils/strataUpdate.js";

const LATER_KEY = "minus-strata-update-later";
/** Kartın küçük mü açık mı durduğu. */
const MINI_KEY = "minus-strata-update-mini";
/** Kişinin görüp kapattığı son sonuç; sayfa yenilenince yeniden gösterilmez. */
const SEEN_KEY = "minus-strata-update-seen";
const STALE_MS = 10 * 60 * 1000;
const FIRST_CHECK_MS = 2500;
const POLL_MS = 500;
/** Bu kadar yoklama üst üste yanıtsız kalırsa kart bağlantının koptuğunu söyler. */
const LOST_AFTER = 12;

function read(key) {
  try {
    return localStorage.getItem(key) || "";
  } catch {
    return "";
  }
}
function write(key, value) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Depolama kapalıysa tercih yalnız bu oturumda geçerlidir.
  }
}

/**
 * Strata güncellemesinin tek durumu; sohbetin köşesindeki kart, üst çubuk ve Ayarlar'daki motor penceresi bunu gösterir.
 * İş sunucuda yürür: sayfa yenilense de süren işe yeniden bağlanılır.
 */
export function useStrataUpdate({ toast, onChanged, streaming = false, cardVisible = true }) {
  const [info, setInfo] = useState(null);
  const [job, setJob] = useState(null);
  const [later, setLater] = useState(() => read(LATER_KEY));
  const [mini, setMiniState] = useState(() => read(MINI_KEY) === "1");
  const [lost, setLost] = useState(false);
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

  const setMini = useCallback((value) => {
    setMiniState(value);
    write(MINI_KEY, value ? "1" : "");
  }, []);

  const start = useCallback(async (now = false) => {
    write(SEEN_KEY, "");
    setLost(false);
    try {
      const res = await api("/api/strata/update", { method: "POST", body: JSON.stringify({ action: "update", now }) });
      // Reddedilse bile süren bir iş varsa onun gidişatı gösterilir.
      if (res?.ok || res?.progress?.active) setJob(res.progress);
      else throw new Error(res?.error || "");
    } catch (e) {
      // Başlamadığı, kart kapalıyken de görünür.
      setHidden(false);
      setJob({ active: false, ok: false, refused: true, message: e?.message || "Güncelleme başlatılamadı." });
    }
  }, []);

  // Süren yanıt yarıda kesilmez: güncelleme yanıt bitince kendiliğinden başlar.
  const update = useCallback(() => {
    setHidden(false);
    if (!streaming) return start();
    setJob(null);
    setWaiting(true);
  }, [streaming, start]);
  /** Yanıtı beklemez: süren yanıt durdurulur, yazılan kısmı kalır. */
  const updateNow = useCallback(() => {
    setHidden(false);
    setWaiting(false);
    return start(true);
  }, [start]);
  useEffect(() => {
    if (!waiting || streaming) return;
    setWaiting(false);
    start();
  }, [waiting, streaming, start]);

  const cancel = useCallback(async () => {
    setWaiting(false);
    if (!active) return;
    try {
      const res = await api("/api/strata/update", { method: "POST", body: JSON.stringify({ action: "cancel" }) });
      if (!res?.ok) toast(res?.error || "İndirme bitti, artık durdurulamaz.", "err");
    } catch (e) {
      toast(`Durdurulamadı: ${e?.message || "Minus'a ulaşılamadı."}`, "err");
    }
  }, [active, toast]);

  const dismiss = useCallback(() => {
    setHidden(true);
    // Kapatmak işi durdurmaz: süren de sırada bekleyen de arkada devam eder.
    if (active || waiting) {
      toast("Güncelleme arkada sürüyor. Üst çubuktaki motor düğmesinden yeniden açabilirsin.", "info");
      return;
    }
    if (job) write(SEEN_KEY, endKey(job));
    if (!job?.ok) toast("Güncellemeyi Ayarlar'da, Modeller sayfasındaki Strata'dan açabilirsin.", "info");
    // Biten iş kapatınca silinir; süren, duran ya da başarısız olan motor penceresinde durur.
    setJob((j) => (j && !j.active && (j.ok || j.refused) ? null : j));
    const key = offerKey(info);
    setLater(key);
    write(LATER_KEY, key);
  }, [info, active, waiting, job, toast]);

  const firstCheck = useEffectEvent(async () => {
    const running = await api("/api/strata/update/progress").catch(() => null);
    if (running?.active) setJob(running);
    // Sayfa kapalıyken biten iş de söylenir; görülüp kapatılmışsa yinelenmez.
    else if (typeof running?.ok === "boolean" && read(SEEN_KEY) !== endKey(running)) setJob(running);
    await check();
  });
  useEffect(() => {
    const timer = setTimeout(() => firstCheck(), FIRST_CHECK_MS);
    return () => clearTimeout(timer);
  }, []);

  const finished = useEffectEvent((last) => {
    onChanged?.();
    check();
    // Sonuç sessizce kaybolmaz: kapatılmış kart geri gelir, kartın görünmediği ekranda bildirim çıkar.
    setHidden(false);
    if (cardVisible) return;
    const view = updateView({ info, job: last });
    toast([view.title, view.model?.text].filter(Boolean).join(". "), view.mark === "bad" ? "err" : view.id === "done" ? undefined : "info");
  });
  useEffect(() => {
    if (!active) return;
    let stopped = false;
    let timer;
    let misses = 0;
    const poll = async () => {
      // Anlık bağlantı hatası işi bitmiş göstermesin; sıradaki yoklama sürer.
      let next = await api("/api/strata/update/progress").catch(() => null);
      if (stopped) return;
      misses = next ? 0 : misses + 1;
      setLost(misses >= LOST_AFTER);
      // Sunucu işi hiç bilmiyorsa bu sırada Minus kapanıp açılmıştır.
      if (next && !next.active && typeof next.ok !== "boolean") next = { ...next, ok: false, message: "Minus kapanıp açıldığı için güncelleme yarıda kaldı. Yeniden denersen inen kısımdan sürer." };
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
    lost,
    mini,
    setMini,
    /** Sohbetteki kart: gizlenen iş ve "Sonra" denen sürüm kendiliğinden geri gelmez. */
    wanted: waiting || job ? !hidden : hasUpdate && offerKey(info) !== later,
    checkIfStale: useCallback(() => {
      if (Date.now() - checkedAt.current > STALE_MS) check();
    }, [check]),
    update,
    updateNow,
    show: useCallback(() => {
      setHidden(false);
      setMini(false);
    }, [setMini]),
    cancel,
    dismiss,
  };
}
