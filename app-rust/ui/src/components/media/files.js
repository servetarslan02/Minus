import { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import { api, getAuthHeaders } from "../../api.js";
import { saveAs } from "../../utils/files/clipboard.js";
import { localMediaUrl } from "../../utils/files/media.js";

/** İçeriğin ait olduğu sohbet. Kısa yazılan dosya adı önce o sohbetin klasöründe aranır. */
export const ChatSession = createContext("");
/** İçeriğin sohbetteki kaçıncı soruya ait olduğu. */
export const ChatTurn = createContext(0);

/** Uygulama bu bilgisayarda mı açık? Uzaktan bağlananın düğmesi başka bilgisayarda pencere açmamalı. */
export const onThisPc = () => /^(127\.0\.0\.1|localhost|\[::1\])$/.test(globalThis.location?.hostname || "");

const known = new Map(); // adres -> son bilinen dosya bilgisi; yeni kart bununla hemen çizilir
const asking = new Map(); // adres -> süren soru; aynı anda açılan kartlar bir kez sorar

/** Dosya aynı adla yenilenmiş olabilir, bu yüzden her yeni kart yeniden sorar. */
function askInfo(url) {
  if (!asking.has(url)) {
    asking.set(
      url,
      fetchLocal(url)
        .then((r) => r.json())
        .then((info) => {
          const old = known.get(url);
          if (old && JSON.stringify(old) === JSON.stringify(info)) return old; // değişmediyse kart yeniden çizilmez
          if (known.size > 500) known.clear();
          known.set(url, info);
          return info;
        })
        .catch((e) => {
          known.delete(url);
          throw e;
        })
        .finally(() => asking.delete(url))
    );
  }
  return asking.get(url);
}

export async function fetchLocal(url, opts = {}) {
  const r = await fetch(url, { ...opts, headers: { ...getAuthHeaders(), ...opts.headers } });
  if (!r.ok) {
    const why = await r.json().catch(() => null);
    throw new Error(why?.error || `Sunucu ${r.status} döndürdü.`);
  }
  return r;
}

/** Yerel dosyanın adı, boyutu, ölçüleri ve adresi. `error` doluysa dosya gösterilemez; `retry` yeniden sorar. */
export function useFile(path, kind) {
  const sid = useContext(ChatSession);
  const ask = localMediaUrl(path, kind, { sid, info: true });
  const [state, setState] = useState({ info: null, error: "" });
  const [turn, setTurn] = useState(0);
  useEffect(() => {
    let alive = true;
    setState({ info: known.get(ask) || null, error: "" });
    askInfo(ask).then(
      (info) => alive && setState((was) => (was.info === info ? was : { info, error: "" })),
      (e) => alive && setState({ info: null, error: e.message })
    );
    return () => {
      alive = false;
    };
  }, [ask, turn]);
  const url = useCallback((opts) => localMediaUrl(path, kind, { sid, ...opts }), [path, kind, sid]);
  // Dosya yenilenince adres değişir; eski resim ekranda kalmaz.
  const src = state.info ? `${url()}&v=${state.info.changed_ms}` : "";
  return { ...state, url, src, retry: useCallback(() => setTurn((t) => t + 1), []) };
}

/** Dosyanın metni: `{ text, cut, error }`. `limit` harften sonrası gösterilmez. */
export function useText(file, limit) {
  const [s, setS] = useState({ text: null, cut: false, error: "" });
  const { src, info } = file;
  useEffect(() => {
    setS({ text: null, cut: false, error: "" });
    if (!src) return undefined;
    const stop = new AbortController();
    fetchLocal(`/api/file?path=${encodeURIComponent(info.path)}`, { signal: stop.signal })
      .then((r) => r.json())
      .then((r) => {
        const text = String(r.content ?? "").replace(/^\uFEFF/, "").replace(/\r\n/g, "\n");
        const cut = text.length > limit;
        setS({ text: cut ? text.slice(0, text.lastIndexOf("\n", limit) + 1 || limit) : text, cut, error: "" });
      })
      .catch((e) => e.name !== "AbortError" && setS({ text: null, cut: false, error: e.message }));
    return () => stop.abort();
  }, [src, info, limit]);
  return { ...s, error: file.error || s.error };
}

/** Öğe ekrana `margin` kadar yaklaşınca `near`, görünürken `seen` olur. */
export function useNear(margin = "600px") {
  const ref = useRef(null);
  const [near, setNear] = useState(false);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el) return undefined;
    const far = new IntersectionObserver(([e]) => setNear(e.isIntersecting), { rootMargin: margin });
    const close = new IntersectionObserver(([e]) => setSeen(e.isIntersecting));
    far.observe(el);
    close.observe(el);
    return () => {
      far.disconnect();
      close.disconnect();
    };
  }, [margin]);
  return { ref, near, seen };
}

const post = async (url, body) => {
  const r = await api(url, { method: "POST", body: JSON.stringify(body) });
  if (r?.ok === false) throw new Error(r.error || "İşlem yapılamadı.");
  return r;
};

export const revealFile = (path) => post("/api/reveal-file", { path });

/** Dosyayı Windows'ta o türe bağlı programla açar. Çalışabilen türleri sunucu geri çevirir. */
export const openOutside = (path) => post("/api/open-file", { path });

/** İndirir. Dosya bu arada silindiyse bozuk bir indirme başlatmak yerine nedenini söyler. */
export async function downloadFile(path, kind, sid, name) {
  await fetchLocal(localMediaUrl(path, kind, { sid, info: true }));
  saveAs(localMediaUrl(path, kind, { sid, download: true }), name);
}

const places = new Map(); // gösterim kapanıp açılınca kaldığı yer (saniye ya da sayfa); uygulama kapanınca unutulur
export const placeOf = (key) => places.get(key);
export const keepPlace = (key, value) => {
  if (places.size > 300) places.clear();
  places.set(key, value);
};

/** Dosyayı sağdaki tarayıcı panelinde tam boy açar. */
export const openInPanel = (path) => openPage(`${window.location.origin}/?media_viewer=${encodeURIComponent(path)}`);

/** Web sayfasını sağdaki tarayıcı panelinde açar. */
export function openPage(url) {
  window.dispatchEvent(new CustomEvent("minus:open-browser", { detail: { url } }));
  return post("/api/browser/native/action", { action: "navigate", url });
}

/** Bir süre görünüp kaybolan durum ("Kopyalandı" gibi). */
export function useFlash(ms = 1600) {
  const [on, setOn] = useState("");
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const flash = useCallback((value = "ok") => {
    setOn(value);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setOn(""), ms);
  }, [ms]);
  return [on, flash];
}
