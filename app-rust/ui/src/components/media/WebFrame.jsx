import React, { useEffect, useMemo, useRef, useState } from "react";
import { MediaState } from "./MediaCard.jsx";
import { api } from "../../api.js";
import { injectSrcDocCsp } from "../../utils/chat/safeHtml.js";

const TELL = `<script>(()=>{const tell=()=>parent.postMessage({minusHeight:Math.ceil(Math.max(document.body?document.body.scrollHeight:0,document.documentElement.getBoundingClientRect().height))},"*");new ResizeObserver(tell).observe(document.documentElement);addEventListener("load",tell);tell()})()</script>`;

/**
 * Modelin yazdığı sayfa. Uygulamaya ve internete erişemeyen kapalı bir çerçevede çalışır; `fill` verilmezse boyunu
 * kendisi bildirir. Sayfa sunucudan ayrı adresle gelir: gömülü sayfa arayüzün betik yasağını devralır ve çalışmaz.
 */
export default function WebFrame({ html, theme, fill = false }) {
  const frame = useRef(null);
  const [height, setHeight] = useState(260);
  const [s, setS] = useState({ src: "", error: "" });
  const doc = useMemo(() => {
    const dark = theme !== "light";
    const page = /<html[\s>]|<!doctype/i.test(html) ? html : `<!doctype html><html><head><meta charset="utf-8"><style>html{color-scheme:${dark ? "dark" : "light"}}body{margin:0;padding:16px;font-family:system-ui,sans-serif;background:${dark ? "#101216" : "#ffffff"};color:${dark ? "#eceef2" : "#16161a"}}</style></head><body>${html}</body></html>`;
    return `${injectSrcDocCsp(page)}${fill ? "" : TELL}`;
  }, [html, theme, fill]);
  useEffect(() => {
    let alive = true;
    setS({ src: "", error: "" });
    api("/api/preview", { method: "POST", body: JSON.stringify({ html: doc }) })
      .then((r) => alive && setS(r.ok ? { src: `/api/preview?id=${r.id}`, error: "" } : { src: "", error: r.error || "Önizleme açılamadı." }))
      .catch((e) => alive && setS({ src: "", error: e.message }));
    return () => {
      alive = false;
    };
  }, [doc]);
  useEffect(() => {
    const on = (e) => {
      const h = e.data?.minusHeight;
      if (e.source === frame.current?.contentWindow && Number.isFinite(h)) setHeight(Math.min(640, Math.max(80, h)));
    };
    window.addEventListener("message", on);
    return () => window.removeEventListener("message", on);
  }, []);
  const style = { height: fill ? "100%" : height };
  if (!s.src) return <MediaState busy={!s.error} title={s.error || "Sayfa açılıyor"} style={style} />;
  return <iframe ref={frame} src={s.src} title="Canlı önizleme" sandbox="allow-scripts" referrerPolicy="no-referrer" className="media-frame" style={style} data-testid="inline-web-preview" />;
}
