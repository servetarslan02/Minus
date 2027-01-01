import { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import { api, getAuthHeaders } from "../../api.js";
import { localMediaUrl } from "../../utils/media.js";

/** İçeriğin ait olduğu sohbet. Kısa yazılan dosya adı önce o sohbetin klasöründe aranır. */
export const ChatSession = createContext("");

const known = new Map(); // adres -> dosya bilgisi sözü; aynı dosya sohbette kaç kez geçerse geçsin bir kez sorulur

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
    setState({ info: null, error: "" });
    if (!known.has(ask)) {
      if (known.size > 500) known.clear();
      known.set(ask, fetchLocal(ask).then((r) => r.json()));
    }
    known.get(ask).then(
      (info) => alive && setState({ info, error: "" }),
      (e) => {
        known.delete(ask);
        if (alive) setState({ info: null, error: e.message });
      }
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

export const revealFile = (path) => api("/api/reveal-file", { method: "POST", body: JSON.stringify({ path }) });

/** Dosyayı sağdaki tarayıcı panelinde tam boy açar. */
export function openInPanel(path) {
  const url = `${window.location.origin}/?media_viewer=${encodeURIComponent(path)}`;
  window.dispatchEvent(new CustomEvent("minus:open-browser", { detail: { url } }));
  api("/api/browser/native/action", { method: "POST", body: JSON.stringify({ action: "navigate", url }) }).catch(() => {});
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
